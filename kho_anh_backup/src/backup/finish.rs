//! End of a run: database snapshot, manifest, bookkeeping.

use std::{
    fs::File,
    path::Path,
    sync::{
        PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use rusqlite::{Connection, DatabaseName, OpenFlags};

use super::{
    BackupEngine, Folders, META_DB_SNAPSHOT, META_DIRTY, META_GENERATION, META_LAST_BACKUP, Run, TEMP_SUFFIX,
    remove_temp, unix_now,
};
use crate::{
    crypto,
    drive::{UploadRequest, verify_md5},
    error::{BackupError, Result},
    manifest::{DbSnapshot, Manifest, ManifestObject},
    progress::BackupStage,
    remote::{self, ROLE_KEY},
};

/// Copies a live SQLite database (WAL included) into a consistent single file with SQLite's
/// online backup API. Use it to produce `BackupOptions::db_snapshot`; the source is opened
/// read-only.
pub fn snapshot_sqlite(source: &Path, destination: &Path) -> Result<()> {
    let connection = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.backup(DatabaseName::Main, destination, None)?;
    Ok(())
}

impl BackupEngine {
    fn stored_db_snapshot(&self) -> Result<Option<DbSnapshot>> {
        Ok(self
            .state
            .meta(META_DB_SNAPSHOT)?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    /// Uploads the manifest now, outside a run (for example after a stopped run).
    /// Returns the new generation.
    pub fn upload_manifest(&self, stop: &AtomicBool) -> Result<u64> {
        let folders = self.prepare_remote(stop)?;
        self.publish_manifest(&folders, stop)
    }

    /// Writes the next manifest generation from the state store.
    pub(crate) fn publish_manifest(&self, folders: &Folders, stop: &AtomicBool) -> Result<u64> {
        let _publishing = self.publishing.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = self.state.meta_u64(META_GENERATION)? + 1;
        // Cleared first: an object finishing during the upload marks the manifest dirty again.
        self.state.set_meta(META_DIRTY, "0")?;
        let mut manifest = Manifest::new(generation, unix_now());
        manifest.files = self.state.manifest_files()?;
        manifest.unreferenced = self.state.unreferenced_objects()?;
        manifest.db_snapshot = self.stored_db_snapshot()?;
        if let Err(error) = remote::upload_manifest(&self.drive, &self.key, &folders.manifests, &manifest, stop) {
            self.state.set_meta(META_DIRTY, "1")?;
            return Err(error);
        }
        self.state.set_meta(META_GENERATION, &generation.to_string())?;
        Ok(generation)
    }

    fn manifest_is_due(&self) -> Result<bool> {
        Ok(self.state.meta(META_DIRTY)?.as_deref() == Some("1") || self.state.meta_u64(META_GENERATION)? == 0)
    }

    /// Encrypts and uploads the database snapshot unless the same content is already on Drive.
    fn upload_db_snapshot(&self, snapshot_path: &Path, folders: &Folders, stop: &AtomicBool) -> Result<()> {
        let temp_path = self.options.cache_dir.join(format!("db-snapshot{TEMP_SUFFIX}"));
        let result = self.upload_db_snapshot_via(snapshot_path, &temp_path, folders, stop);
        remove_temp(&temp_path);
        result
    }

    fn upload_db_snapshot_via(
        &self,
        snapshot_path: &Path,
        temp_path: &Path,
        folders: &Folders,
        stop: &AtomicBool,
    ) -> Result<()> {
        let source = File::open(snapshot_path).map_err(BackupError::io(format!("read {snapshot_path:?}")))?;
        let temp = File::create(temp_path).map_err(BackupError::io(format!("create {temp_path:?}")))?;
        let outcome = crypto::encrypt_stream(&self.key, source, temp, stop)?;
        let object_id = self.key.object_id(&outcome.plain_blake3);
        if self
            .stored_db_snapshot()?
            .is_some_and(|previous| previous.object.object_id == object_id)
        {
            return Ok(());
        }
        let remote_name = object_id.remote_name();
        let request = UploadRequest {
            name: &remote_name,
            parent: &folders.db,
            total: outcome.cipher_size,
            properties: &[(ROLE_KEY, "db")],
        };
        let session_uri = self.drive.start_upload(&request, stop)?;
        let mut ciphertext = File::open(temp_path).map_err(BackupError::io(format!("open {temp_path:?}")))?;
        let uploaded =
            self.drive
                .resume_upload(&session_uri, &mut ciphertext, outcome.cipher_size, &mut |_| {}, stop)?;
        if let Err(error) = verify_md5(&uploaded, &outcome.cipher_md5, "database snapshot") {
            if let Err(trash_error) = self.drive.trash(&uploaded.id, stop) {
                log::warn!(
                    "could not trash the mismatching snapshot {}: {trash_error}",
                    uploaded.id
                );
            }
            return Err(error);
        }
        let snapshot = DbSnapshot {
            taken_at: unix_now(),
            object: ManifestObject {
                object_id,
                blake3: outcome.plain_blake3.to_hex().to_string(),
                size: outcome.plain_size,
                drive_file_id: uploaded.id,
                cipher_size: outcome.cipher_size,
                cipher_md5: outcome.cipher_md5,
            },
        };
        let json = serde_json::to_string(&snapshot).map_err(|error| BackupError::Manifest(error.to_string()))?;
        self.state.set_meta(META_DB_SNAPSHOT, &json)?;
        self.state.set_meta(META_DIRTY, "1")
    }

    /// Only the snapshot the manifest points to is kept; it replaces its predecessor, it is not
    /// part of the append-only photo set.
    fn remove_superseded_db_snapshots(&self, folders: &Folders, stop: &AtomicBool) {
        let cleanup = || -> Result<()> {
            let Some(current) = self.stored_db_snapshot()? else {
                return Ok(());
            };
            let old = self.drive.list_children(&folders.db, stop)?;
            old.iter()
                .filter(|file| file.id != current.object.drive_file_id)
                .try_for_each(|file| self.drive.delete(&file.id, stop))
        };
        if let Err(error) = cleanup() {
            log::warn!("could not remove superseded database snapshots: {error}");
        }
    }
}

impl Run<'_> {
    /// Called by workers between files: keeps the remote manifest fresh during a long run.
    pub(crate) fn publish_manifest_if_due(&self) {
        let Ok(mut last) = self.last_manifest.try_lock() else {
            return;
        };
        if last.elapsed() < self.engine.options.manifest_interval || self.stop.load(Ordering::Relaxed) {
            return;
        }
        *last = Instant::now();
        match self.engine.manifest_is_due() {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                log::warn!("could not check whether the manifest is due: {error}");
                return;
            }
        }
        self.emit(BackupStage::Index, None, true);
        match self.engine.publish_manifest(&self.folders, self.stop) {
            Ok(generation) => self.manifest_generation.store(generation, Ordering::Relaxed),
            Err(error) => log::warn!("periodic manifest upload failed: {error}"),
        }
    }

    /// Database snapshot, then the manifest that points to it, then housekeeping.
    pub(crate) fn finish(&self) -> Result<()> {
        let engine = self.engine;
        self.emit(BackupStage::Index, None, true);
        if let Some(snapshot_path) = &engine.options.db_snapshot {
            engine.upload_db_snapshot(snapshot_path, &self.folders, self.stop)?;
        }
        if engine.manifest_is_due()? {
            let generation = engine.publish_manifest(&self.folders, self.stop)?;
            self.manifest_generation.store(generation, Ordering::Relaxed);
        }
        if engine.options.db_snapshot.is_some() {
            engine.remove_superseded_db_snapshots(&self.folders, self.stop);
        }
        engine.state.set_meta(META_LAST_BACKUP, &unix_now().to_string())?;
        self.emit(BackupStage::Index, None, true);
        Ok(())
    }
}
