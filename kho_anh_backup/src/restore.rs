//! The restore engine: Drive plus the recovery code is all it needs.

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, UNIX_EPOCH},
};

use crate::{
    crypto,
    drive::DriveClient,
    error::{BackupError, FileFailure, Result},
    keys::BackupKey,
    manifest::{Manifest, ManifestFile, ManifestObject, safe_relative_path},
    progress::{FileProgress, RestoreProgress, Tracker},
    remote::{self, DB_FOLDER, DEFAULT_FOLDER_NAME, MANIFESTS_FOLDER},
};

/// Working directory inside the restore target; holds partial downloads between runs.
const WORK_DIR: &str = ".kho-anh-restore";
const HASH_BUFFER_BYTES: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreSelection {
    All,
    /// Relative library paths exactly as they appear in the manifest.
    Paths(Vec<String>),
}

#[derive(Clone, Debug)]
pub struct RestoreOptions {
    pub folder_name: String,
    /// Objects downloaded and decrypted in parallel.
    pub workers: usize,
}

impl Default for RestoreOptions {
    fn default() -> Self {
        Self {
            folder_name: DEFAULT_FOLDER_NAME.to_owned(),
            workers: 4,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestoreSummary {
    pub restored: u64,
    /// Files already in the target with identical content.
    pub already_present: u64,
    /// Paths where a different file exists; left untouched.
    pub conflicts: Vec<String>,
    /// Path and error of every file that could not be restored.
    pub failed: Vec<FileFailure>,
    pub stopped: bool,
}

/// Progress callback; called from worker threads.
pub type RestoreProgressFn<'a> = &'a (dyn Fn(&RestoreProgress) + Sync);

pub struct RestoreEngine {
    key: BackupKey,
    drive: Arc<DriveClient>,
    options: RestoreOptions,
}

enum Placed {
    Restored,
    AlreadyPresent,
    Conflict,
}

struct RestoreRun<'a> {
    engine: &'a RestoreEngine,
    target: &'a Path,
    work_dir: PathBuf,
    tracker: Tracker,
    progress: RestoreProgressFn<'a>,
    stop: &'a AtomicBool,
    next: AtomicUsize,
    summary: Mutex<RestoreSummary>,
    fatal: Mutex<Option<BackupError>>,
    halt: AtomicBool,
}

fn hash_file(path: &Path, stop: &AtomicBool) -> Result<blake3::Hash> {
    let read_error = || format!("read {path:?}");
    let mut file = File::open(path).map_err(BackupError::io(read_error()))?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0_u8; HASH_BUFFER_BYTES];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(BackupError::Stopped);
        }
        let read = file.read(&mut buffer).map_err(BackupError::io(read_error()))?;
        if read == 0 {
            return Ok(hasher.finalize());
        }
        hasher.update(buffer.get(..read).unwrap_or_default());
    }
}

fn set_mtime(path: &Path, mtime_ns: i64) {
    let Ok(nanos) = u64::try_from(mtime_ns) else {
        return;
    };
    let result = OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(UNIX_EPOCH + Duration::from_nanos(nanos)));
    if let Err(error) = result {
        log::warn!("could not set the modification time of {path:?}: {error}");
    }
}

impl RestoreEngine {
    pub fn new(key: BackupKey, drive: Arc<DriveClient>, options: RestoreOptions) -> Self {
        Self { key, drive, options }
    }

    fn remote_folder(&self, name: &str, stop: &AtomicBool) -> Result<String> {
        let root =
            remote::find_root(&self.drive, &self.options.folder_name, stop)?.ok_or(BackupError::NoRemoteBackup)?;
        Ok(remote::find_folder(&self.drive, &root.id, name, stop)?
            .ok_or(BackupError::NoRemoteBackup)?
            .id)
    }

    /// Downloads and decrypts the newest manifest. `NoRemoteBackup` when this account has none
    /// (or it was made with an OAuth client of another Google Cloud project); `Decrypt` when the
    /// recovery code is not the one the backup was made with.
    pub fn fetch_manifest(&self, stop: &AtomicBool) -> Result<Manifest> {
        let manifests = self.remote_folder(MANIFESTS_FOLDER, stop)?;
        remote::fetch_latest_manifest(&self.drive, &self.key, &manifests, stop)?.ok_or(BackupError::NoRemoteBackup)
    }

    /// Restores the selected files below `target`, recreating their relative paths.
    ///
    /// Every file is verified against its BLAKE3 before it appears under its final name. Existing
    /// files are never overwritten: identical ones are skipped, different ones reported as
    /// conflicts. Running it again continues where it stopped, including partial downloads.
    pub fn restore(
        &self,
        manifest: &Manifest,
        selection: &RestoreSelection,
        target: &Path,
        progress: RestoreProgressFn<'_>,
        stop: &AtomicBool,
    ) -> Result<RestoreSummary> {
        let mut summary = RestoreSummary::default();
        let selected = select(manifest, selection, &mut summary);
        // One download per object, however many paths share its content.
        let mut by_object: HashMap<&str, Vec<&ManifestFile>> = HashMap::new();
        for file in &selected {
            by_object.entry(file.object.object_id.as_str()).or_default().push(file);
        }
        let mut work: Vec<Vec<&ManifestFile>> = by_object.into_values().collect();
        work.sort_by(|a, b| a.first().map(|file| &file.path).cmp(&b.first().map(|file| &file.path)));

        let work_dir = target.join(WORK_DIR);
        fs::create_dir_all(&work_dir).map_err(BackupError::io(format!("create {work_dir:?}")))?;
        let run = RestoreRun {
            engine: self,
            target,
            work_dir,
            tracker: Tracker::new(
                selected.len() as u64,
                selected.iter().map(|file| file.object.size).sum(),
            ),
            progress,
            stop,
            next: AtomicUsize::new(0),
            summary: Mutex::new(summary),
            fatal: Mutex::new(None),
            halt: AtomicBool::new(false),
        };
        run.emit(None, true);
        let workers = self.options.workers.clamp(1, work.len().max(1));
        thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| run.work_through(&work));
            }
        });
        run.emit(None, true);

        let stopped = stop.load(Ordering::Relaxed);
        if !stopped && let Some(error) = run.fatal.lock().unwrap_or_else(PoisonError::into_inner).take() {
            return Err(error);
        }
        if !stopped {
            // Removed only when empty: partial downloads of failed files stay for the next run.
            let _ = fs::remove_dir(&run.work_dir);
        }
        let mut summary = run.summary.into_inner().unwrap_or_else(PoisonError::into_inner);
        summary.stopped = stopped;
        summary.conflicts.sort();
        summary.failed.sort();
        Ok(summary)
    }

    /// Restores the app database snapshot to `destination`. Returns false when the manifest has
    /// none. An existing different file at `destination` is an error, never overwritten.
    pub fn restore_db_snapshot(&self, manifest: &Manifest, destination: &Path, stop: &AtomicBool) -> Result<bool> {
        let Some(snapshot) = &manifest.db_snapshot else {
            return Ok(false);
        };
        // Proves the snapshot folder is reachable before any local work.
        self.remote_folder(DB_FOLDER, stop)?;
        let parent = destination.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(BackupError::io(format!("create {parent:?}")))?;
        let work_dir = parent.join(WORK_DIR);
        fs::create_dir_all(&work_dir).map_err(BackupError::io(format!("create {work_dir:?}")))?;
        let plain = self.fetch_object(&snapshot.object, &work_dir, &mut |_| {}, stop)?;
        let placed = place(&plain, destination, &snapshot.object, None, stop);
        let _ = fs::remove_dir(&work_dir);
        match placed? {
            Placed::Restored | Placed::AlreadyPresent => Ok(true),
            Placed::Conflict => Err(BackupError::Io {
                context: format!("restore the database snapshot to {destination:?}"),
                source: std::io::Error::new(std::io::ErrorKind::AlreadyExists, "a different file already exists"),
            }),
        }
    }

    /// Downloads an object (continuing a partial download), decrypts it and verifies the
    /// plaintext. Returns the path of the verified plaintext inside `work_dir`.
    fn fetch_object(
        &self,
        object: &ManifestObject,
        work_dir: &Path,
        on_bytes: &mut dyn FnMut(u64),
        stop: &AtomicBool,
    ) -> Result<PathBuf> {
        let part = work_dir.join(format!("{}.part", object.object_id));
        let plain = work_dir.join(format!("{}.plain", object.object_id));
        let mut have = fs::metadata(&part).map_or(0, |metadata| metadata.len());
        if have > object.cipher_size {
            fs::remove_file(&part).map_err(BackupError::io(format!("remove {part:?}")))?;
            have = 0;
        }
        if have < object.cipher_size {
            let mut output = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part)
                .map_err(BackupError::io(format!("open {part:?}")))?;
            on_bytes(have);
            self.drive.download(
                &object.drive_file_id,
                have,
                object.cipher_size,
                &mut output,
                on_bytes,
                stop,
            )?;
        }
        let decrypted = File::open(&part)
            .map_err(BackupError::io(format!("open {part:?}")))
            .and_then(|cipher| {
                let output = File::create(&plain).map_err(BackupError::io(format!("create {plain:?}")))?;
                crypto::decrypt_stream(&self.key, cipher, output, stop)
            })
            .and_then(|outcome| {
                let actual = outcome.plain_blake3.to_hex();
                if actual.as_str() == object.blake3 && outcome.plain_size == object.size {
                    Ok(())
                } else {
                    Err(BackupError::ChecksumMismatch {
                        what: format!("plaintext of {}", object.object_id),
                        expected: object.blake3.clone(),
                        actual: actual.to_string(),
                    })
                }
            });
        match decrypted {
            Ok(()) => {
                remove_quietly(&part);
                Ok(plain)
            }
            Err(BackupError::Stopped) => Err(BackupError::Stopped),
            Err(error) => {
                // A corrupt download must not be resumed.
                remove_quietly(&part);
                remove_quietly(&plain);
                Err(error)
            }
        }
    }
}

fn remove_quietly(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("could not remove {path:?}: {error}");
    }
}

/// Resolves the selection against the manifest; unknown paths are recorded as failures.
fn select<'a>(
    manifest: &'a Manifest,
    selection: &RestoreSelection,
    summary: &mut RestoreSummary,
) -> Vec<&'a ManifestFile> {
    match selection {
        RestoreSelection::All => manifest.files.iter().collect(),
        RestoreSelection::Paths(paths) => {
            let by_path: HashMap<&str, &ManifestFile> =
                manifest.files.iter().map(|file| (file.path.as_str(), file)).collect();
            let mut selected = Vec::with_capacity(paths.len());
            for path in paths {
                match by_path.get(path.as_str()) {
                    Some(file) => selected.push(*file),
                    None => summary.failed.push(FileFailure::new(path, &BackupError::NotInBackup)),
                }
            }
            selected.sort_by(|a, b| a.path.cmp(&b.path));
            selected.dedup_by(|a, b| a.path == b.path);
            selected
        }
    }
}

/// What is already at `destination`, if anything.
fn existing(destination: &Path, object: &ManifestObject, stop: &AtomicBool) -> Result<Option<Placed>> {
    let Ok(metadata) = fs::symlink_metadata(destination) else {
        return Ok(None);
    };
    let identical = metadata.is_file()
        && metadata.len() == object.size
        && hash_file(destination, stop)?.to_hex().as_str() == object.blake3;
    Ok(Some(if identical {
        Placed::AlreadyPresent
    } else {
        Placed::Conflict
    }))
}

/// Moves (or, with `keep_source`, copies) verified plaintext to its final name without ever
/// replacing an existing file.
fn place(
    plain: &Path,
    destination: &Path,
    object: &ManifestObject,
    mtime_ns: Option<i64>,
    stop: &AtomicBool,
) -> Result<Placed> {
    if let Some(found) = existing(destination, object, stop)? {
        return Ok(found);
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(BackupError::io(format!("create {parent:?}")))?;
    }
    fs::rename(plain, destination).map_err(BackupError::io(format!("move the restored file to {destination:?}")))?;
    if let Some(mtime_ns) = mtime_ns {
        set_mtime(destination, mtime_ns);
    }
    Ok(Placed::Restored)
}

impl RestoreRun<'_> {
    fn emit(&self, current_file: Option<&str>, force: bool) {
        if let Some(snapshot) = self.tracker.restore(current_file, force) {
            (self.progress)(&snapshot);
        }
    }

    fn work_through(&self, work: &[Vec<&ManifestFile>]) {
        while !self.stop.load(Ordering::Relaxed) && !self.halt.load(Ordering::Relaxed) {
            let Some(files) = work.get(self.next.fetch_add(1, Ordering::Relaxed)) else {
                return;
            };
            if let Err(error) = self.restore_object(files) {
                if self.stop.load(Ordering::Relaxed) {
                    return;
                }
                self.halt.store(true, Ordering::Relaxed);
                self.fatal
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_or_insert(error);
                return;
            }
        }
    }

    fn record(&self, file: &ManifestFile, result: Result<Placed>, progress: &mut FileProgress<'_>) -> Result<()> {
        let mut summary = self.summary.lock().unwrap_or_else(PoisonError::into_inner);
        match result {
            Ok(Placed::Restored) => summary.restored += 1,
            Ok(Placed::AlreadyPresent) => summary.already_present += 1,
            Ok(Placed::Conflict) => summary.conflicts.push(file.path.clone()),
            Err(error) if error.is_fatal_for_run() => return Err(error),
            Err(error) => {
                log::warn!("restore of {:?} failed: {error}", file.path);
                summary.failed.push(FileFailure::new(&file.path, &error));
                drop(summary);
                progress.discard();
                self.tracker.file_failed();
                self.emit(Some(&file.path), true);
                return Ok(());
            }
        }
        drop(summary);
        progress.complete();
        self.tracker.file_done();
        self.emit(Some(&file.path), true);
        Ok(())
    }

    /// Restores every path that shares one object. Only run-ending errors are returned.
    fn restore_object(&self, files: &[&ManifestFile]) -> Result<()> {
        let mut missing: Vec<(&ManifestFile, PathBuf)> = Vec::new();
        for file in files {
            let mut progress = FileProgress::new(&self.tracker, file.object.size);
            let checked = safe_relative_path(&file.path)
                .map(|relative| self.target.join(relative))
                .and_then(|destination| Ok((existing(&destination, &file.object, self.stop)?, destination)));
            match checked {
                Ok((None, destination)) => missing.push((file, destination)),
                Ok((Some(found), _)) => self.record(file, Ok(found), &mut progress)?,
                Err(error) => self.record(file, Err(error), &mut progress)?,
            }
        }
        let Some(((first, first_destination), others)) = missing.split_first() else {
            return Ok(());
        };

        let mut progress = FileProgress::new(&self.tracker, first.object.size);
        self.emit(Some(&first.path), true);
        let mut on_bytes = |bytes: u64| {
            progress.transferred(bytes);
            self.emit(Some(&first.path), false);
        };
        let fetched = self
            .engine
            .fetch_object(&first.object, &self.work_dir, &mut on_bytes, self.stop);
        let plain = match fetched {
            Ok(plain) => plain,
            Err(error) => {
                let message = error.to_string();
                self.record(first, Err(error), &mut progress)?;
                for (file, _) in others {
                    let failure = BackupError::Protocol(message.clone());
                    self.record(
                        file,
                        Err(failure),
                        &mut FileProgress::new(&self.tracker, file.object.size),
                    )?;
                }
                return Ok(());
            }
        };
        // Copies are made from the verified plaintext before it is moved to the first path.
        for (file, destination) in others {
            let copy = self.work_dir.join(format!("{}.copy", file.object.object_id));
            let placed = fs::copy(&plain, &copy)
                .map_err(BackupError::io(format!("copy the restored file for {destination:?}")))
                .and_then(|_| place(&copy, destination, &file.object, Some(file.mtime_ns), self.stop));
            remove_quietly(&copy);
            self.record(file, placed, &mut FileProgress::new(&self.tracker, file.object.size))?;
        }
        let placed = place(
            &plain,
            first_destination,
            &first.object,
            Some(first.mtime_ns),
            self.stop,
        );
        remove_quietly(&plain);
        self.record(first, placed, &mut progress)
    }
}
