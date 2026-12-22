//! What one worker thread does with one file.

use std::{
    fs::{self, File},
    path::PathBuf,
    sync::{PoisonError, atomic::Ordering},
    time::SystemTime,
};

use super::{META_DIRTY, Run, TEMP_SUFFIX, remove_temp, sync::Reservation};
use crate::{
    crypto,
    drive::{DriveFile, UploadEvent, UploadRequest},
    error::{BackupError, Result},
    keys::ObjectId,
    progress::{BackupStage, FileProgress},
    remote::{self, ROLE_KEY},
    state::{ObjectRecord, SourceFile, UploadSession},
};

/// age adds a header and 16 bytes per 64 KiB chunk; this reservation is a safe upper bound.
fn ciphertext_estimate(plain_size: u64) -> u64 {
    plain_size + plain_size / 4096 + 1024
}

enum Outcome {
    Uploaded { cipher_size: u64 },
    Deduplicated,
}

/// Ciphertext in the cache, ready to upload or to continue uploading.
struct Prepared<'a> {
    object: ObjectRecord,
    temp_path: PathBuf,
    _reservation: Reservation<'a>,
}

fn modified(metadata: &fs::Metadata) -> Option<SystemTime> {
    metadata.modified().ok()
}

impl Run<'_> {
    pub(crate) fn emit(&self, stage: BackupStage, current_file: Option<&str>, force: bool) {
        if let Some(snapshot) = self.tracker.backup(stage, current_file, force) {
            self.hooks.progress(&snapshot);
        }
    }

    fn halted(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.halt.load(Ordering::Relaxed)
    }

    /// Worker loop: takes files off the shared list until it is empty or the run ends.
    pub(crate) fn work_through(&self, work: &[(&SourceFile, Option<ObjectId>)]) {
        while !self.halted() {
            let Some((file, resume)) = work.get(self.next.fetch_add(1, Ordering::Relaxed)) else {
                return;
            };
            let mut file_progress = FileProgress::new(&self.tracker, file.size);
            match self.process(file, resume.as_ref(), &mut file_progress) {
                Ok(outcome) => {
                    file_progress.complete();
                    self.tracker.file_done();
                    match outcome {
                        Outcome::Uploaded { cipher_size } => {
                            self.uploaded.fetch_add(1, Ordering::Relaxed);
                            self.uploaded_bytes.fetch_add(cipher_size, Ordering::Relaxed);
                        }
                        Outcome::Deduplicated => {
                            self.deduplicated.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                Err(error) => {
                    file_progress.discard();
                    if self.stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if error.is_fatal_for_run() {
                        self.halt.store(true, Ordering::Relaxed);
                        self.fatal
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .get_or_insert(error);
                        return;
                    }
                    self.record_failure(file, &error);
                }
            }
            self.emit(BackupStage::Uploading, None, true);
            self.publish_manifest_if_due();
        }
    }

    fn record_failure(&self, file: &SourceFile, error: &BackupError) {
        log::warn!("backup of {:?} failed: {error}", file.relative_path);
        self.tracker.file_failed();
        if let Err(state_error) = self
            .engine
            .state
            .mark_file_failed(&file.relative_path, &error.to_string())
        {
            self.halt.store(true, Ordering::Relaxed);
            self.fatal
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert(state_error);
        }
    }

    fn process(
        &self,
        file: &SourceFile,
        resume: Option<&ObjectId>,
        progress: &mut FileProgress<'_>,
    ) -> Result<Outcome> {
        let state = &self.engine.state;
        let name = file.relative_path.as_str();
        let resumed = if let Some(object_id) = resume {
            self.intact_upload(object_id)?
        } else {
            None
        };
        let mut prepared = if let Some((object, temp_path)) = resumed {
            Prepared {
                _reservation: self
                    .budget
                    .reserve(object.cipher_size, self.stop)
                    .ok_or(BackupError::Stopped)?,
                object,
                temp_path,
            }
        } else {
            self.emit(BackupStage::Encrypting, Some(name), true);
            self.encrypt_to_cache(file)?
        };
        let object_id = prepared.object.object_id.clone();
        let _claim = self.claims.claim(&object_id, self.stop).ok_or(BackupError::Stopped)?;

        // Another path with the same content may have got there first, in this run or before.
        match state.object(&object_id)? {
            Some(known) if known.drive_file_id.is_some() => {
                remove_temp(&prepared.temp_path);
                state.mark_file_uploaded(name, &object_id)?;
                return Ok(Outcome::Deduplicated);
            }
            Some(known) if known.upload != prepared.object.upload => {
                if let Some((object, temp_path)) = self.intact_upload(&object_id)? {
                    remove_temp(&prepared.temp_path);
                    prepared.object = object;
                    prepared.temp_path = temp_path;
                }
            }
            _ => {}
        }

        let cipher_size = prepared.object.cipher_size;
        let uploaded = self.upload_object(file, &prepared, progress)?;
        self.emit(BackupStage::Verifying, Some(name), true);
        if let Err(error) = Self::verify_upload(&prepared.object, &uploaded) {
            // Never recorded as a backup, so removing the broken copy is not a prune. Trash keeps
            // it recoverable should the comparison itself be wrong.
            if let Err(trash_error) = self.engine.drive.trash(&uploaded.id, self.stop) {
                log::warn!("could not trash the mismatching upload {}: {trash_error}", uploaded.id);
            }
            state.abandon_upload(&object_id)?;
            remove_temp(&prepared.temp_path);
            return Err(error);
        }
        state.finish_upload(&object_id, &uploaded.id)?;
        state.mark_file_uploaded(name, &object_id)?;
        state.set_meta(META_DIRTY, "1")?;
        remove_temp(&prepared.temp_path);
        Ok(Outcome::Uploaded { cipher_size })
    }

    fn verify_upload(object: &ObjectRecord, uploaded: &DriveFile) -> Result<()> {
        crate::drive::verify_md5(uploaded, &object.cipher_md5, object.object_id.as_str())?;
        match uploaded.size {
            Some(size) if size != object.cipher_size => Err(BackupError::ChecksumMismatch {
                what: format!("size of {}", object.object_id),
                expected: object.cipher_size.to_string(),
                actual: size.to_string(),
            }),
            _ => Ok(()),
        }
    }

    /// The record and cache file of an interrupted upload, when the ciphertext is still intact.
    /// Otherwise the stale session is dropped; an unfinished session leaves nothing on Drive.
    fn intact_upload(&self, object_id: &ObjectId) -> Result<Option<(ObjectRecord, PathBuf)>> {
        let state = &self.engine.state;
        let Some(object) = state.object(object_id)? else {
            return Ok(None);
        };
        let Some(session) = &object.upload else {
            return Ok(None);
        };
        let temp_path = self.engine.options.cache_dir.join(&session.temp_name);
        let intact = fs::metadata(&temp_path).is_ok_and(|metadata| metadata.len() == object.cipher_size);
        if !intact {
            state.abandon_upload(object_id)?;
            remove_temp(&temp_path);
            return Ok(None);
        }
        Ok(Some((object, temp_path)))
    }

    /// Encrypts the file into the cache in one pass that also yields the plaintext BLAKE3 (the
    /// object id) and the ciphertext MD5 (to check against Drive).
    fn encrypt_to_cache(&self, file: &SourceFile) -> Result<Prepared<'_>> {
        self.hooks.before_read(file);
        if self.stop.load(Ordering::Relaxed) {
            return Err(BackupError::Stopped);
        }
        let reservation = self
            .budget
            .reserve(ciphertext_estimate(file.size), self.stop)
            .ok_or(BackupError::Stopped)?;
        let source_error = || format!("read {:?}", file.absolute_path);
        let source = File::open(&file.absolute_path).map_err(BackupError::io(source_error()))?;
        let before = source.metadata().map_err(BackupError::io(source_error()))?;
        let temp_name = format!("{:032x}{TEMP_SUFFIX}", rand::random::<u128>());
        let temp_path = self.engine.options.cache_dir.join(&temp_name);
        let encrypted = File::create(&temp_path)
            .map_err(BackupError::io(format!("create {temp_path:?}")))
            .and_then(|temp| crypto::encrypt_stream(&self.engine.key, &source, temp, self.stop))
            .and_then(|outcome| {
                let after = fs::metadata(&file.absolute_path).map_err(BackupError::io(source_error()))?;
                let read_everything = outcome.plain_size == file.size;
                let untouched = after.len() == before.len() && modified(&after) == modified(&before);
                if read_everything && untouched {
                    Ok(outcome)
                } else {
                    Err(BackupError::Io {
                        context: format!("{:?} changed while it was being read", file.absolute_path),
                        source: std::io::Error::other("size or modification time differs"),
                    })
                }
            });
        let outcome = match encrypted {
            Ok(outcome) => outcome,
            Err(error) => {
                remove_temp(&temp_path);
                return Err(error);
            }
        };
        Ok(Prepared {
            object: ObjectRecord {
                object_id: self.engine.key.object_id(&outcome.plain_blake3),
                blake3: outcome.plain_blake3.to_hex().to_string(),
                plain_size: outcome.plain_size,
                cipher_size: outcome.cipher_size,
                cipher_md5: outcome.cipher_md5,
                drive_file_id: None,
                upload: None,
            },
            temp_path,
            _reservation: reservation,
        })
    }

    /// Uploads the ciphertext, continuing an open session when there is one. A session Drive no
    /// longer accepts is replaced once; the ciphertext stays the same, so nothing is re-encrypted.
    fn upload_object(
        &self,
        file: &SourceFile,
        prepared: &Prepared<'_>,
        progress: &mut FileProgress<'_>,
    ) -> Result<DriveFile> {
        let engine = self.engine;
        let object_id = &prepared.object.object_id;
        let name = file.relative_path.as_str();
        let mut session = prepared.object.upload.clone();
        let mut source =
            File::open(&prepared.temp_path).map_err(BackupError::io(format!("open {:?}", prepared.temp_path)))?;
        for attempt in 0..2 {
            let session_uri = match &session {
                Some(session) => session.session_uri.clone(),
                None => self.open_session(prepared)?,
            };
            let temp_name = prepared
                .temp_path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let record = ObjectRecord {
                upload: Some(UploadSession {
                    session_uri: session_uri.clone(),
                    offset: session.as_ref().map_or(0, |session| session.offset),
                    temp_name,
                }),
                ..prepared.object.clone()
            };
            engine.state.begin_upload(name, &record)?;
            self.emit(BackupStage::Uploading, Some(name), true);

            let mut on_event = |event: UploadEvent| {
                match event {
                    UploadEvent::Sent(bytes) => progress.transferred(bytes),
                    UploadEvent::Committed(offset) => {
                        progress.rewind_to(offset);
                        if let Err(error) = engine.state.set_upload_offset(object_id, offset) {
                            log::warn!("could not record the upload offset of {object_id}: {error}");
                        }
                    }
                }
                self.emit(BackupStage::Uploading, Some(name), false);
            };
            let result = engine.drive.resume_upload(
                &session_uri,
                &mut source,
                prepared.object.cipher_size,
                &mut on_event,
                self.stop,
            );
            match result {
                Err(BackupError::SessionExpired | BackupError::Http { status: 400..=499, .. }) if attempt == 0 => {
                    log::info!("upload session of {object_id} is no longer valid, opening a new one");
                    engine.state.abandon_upload(object_id)?;
                    progress.rewind_to(0);
                    session = None;
                }
                other => return other,
            }
        }
        Err(BackupError::SessionExpired)
    }

    fn open_session(&self, prepared: &Prepared<'_>) -> Result<String> {
        let object_id = &prepared.object.object_id;
        let remote_name = object_id.remote_name();
        for attempt in 0..2 {
            let parent = self.shard_folder(object_id.shard())?;
            let request = UploadRequest {
                name: &remote_name,
                parent: &parent,
                total: prepared.object.cipher_size,
                properties: &[(ROLE_KEY, "object")],
            };
            match self.engine.drive.start_upload(&request, self.stop) {
                // The cached shard folder was deleted on Drive: look it up or create it again.
                Err(BackupError::Http { status: 404, .. }) if attempt == 0 => {
                    self.forget_shard_folder(object_id.shard())?;
                }
                other => return other,
            }
        }
        Err(BackupError::Protocol("shard folder keeps disappearing".to_owned()))
    }

    fn forget_shard_folder(&self, shard: &str) -> Result<()> {
        self.shards.lock().unwrap_or_else(PoisonError::into_inner).remove(shard);
        self.engine.state.delete_meta(&format!("folder.shard.{shard}"))
    }

    /// Drive id of the shard folder, created on first use. The lock keeps two workers from
    /// creating the same folder twice.
    fn shard_folder(&self, shard: &str) -> Result<String> {
        let mut shards = self.shards.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(id) = shards.get(shard) {
            return Ok(id.clone());
        }
        let meta_key = format!("folder.shard.{shard}");
        let id = if let Some(id) = self.engine.state.meta(&meta_key)? {
            id
        } else {
            let id = remote::ensure_folder(&self.engine.drive, &self.folders.objects, shard, self.stop)?;
            self.engine.state.set_meta(&meta_key, &id)?;
            id
        };
        shards.insert(shard.to_owned(), id.clone());
        Ok(id)
    }
}
