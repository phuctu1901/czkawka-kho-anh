//! The backup engine: encrypt each file to a temporary ciphertext, upload it resumably, verify
//! Drive's MD5, record it, and publish the manifest. Append-only on the remote side.

mod finish;
pub use finish::snapshot_sqlite;
mod sync;
mod worker;

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sync::{Claims, TempBudget};

use crate::{
    drive::DriveClient,
    error::{BackupError, Result},
    keys::{BackupKey, ObjectId},
    progress::{BackupProgress, BackupStage, Tracker},
    remote::{self, DB_FOLDER, DEFAULT_FOLDER_NAME, MANIFESTS_FOLDER, OBJECTS_FOLDER, ROLE_KEY, ROLE_ROOT},
    state::{META_DIRTY, Plan, SourceFile, StateStore},
};

/// Suffix of ciphertext files in the cache directory; only files with it are ever cleaned up.
pub(crate) const TEMP_SUFFIX: &str = ".khoanh-part";
pub(crate) const META_ROOT: &str = "folder.root";
pub(crate) const META_GENERATION: &str = "manifest_generation";
pub(crate) const META_DB_SNAPSHOT: &str = "db_snapshot";
pub(crate) const META_LAST_BACKUP: &str = "last_backup_at";

#[derive(Clone, Debug)]
pub struct BackupOptions {
    /// Name of the app folder in My Drive.
    pub folder_name: String,
    /// Where ciphertext waits for upload. Never inside the library.
    pub cache_dir: PathBuf,
    /// Files encrypted and uploaded in parallel.
    pub workers: usize,
    /// Upper bound for ciphertext in `cache_dir`; a single larger file is still processed, alone.
    pub max_temp_bytes: u64,
    /// The manifest is also uploaded this often during a long run.
    pub manifest_interval: Duration,
}

impl BackupOptions {
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            folder_name: DEFAULT_FOLDER_NAME.to_owned(),
            cache_dir: cache_dir.into(),
            workers: 4,
            max_temp_bytes: 4 << 30,
            manifest_interval: Duration::from_secs(600),
        }
    }
}

/// Result of one run. Per-file errors are in the state store (`StateStore::failures`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackupSummary {
    /// Objects uploaded by this run.
    pub uploaded: u64,
    /// Files whose content was already on Drive under another path.
    pub deduplicated: u64,
    /// Files already uploaded with the same size and mtime.
    pub skipped: u64,
    pub failed: u64,
    /// Ciphertext bytes of the objects uploaded by this run.
    pub uploaded_bytes: u64,
    /// The run ended early because the stop flag was raised.
    pub stopped: bool,
    /// Generation of the manifest on Drive after the run, when one was written.
    pub manifest_generation: Option<u64>,
}

/// Drive folder ids of the backup layout.
#[derive(Clone, Debug)]
pub(crate) struct Folders {
    pub objects: String,
    pub manifests: String,
    pub db: String,
}

/// Progress callback; called from worker threads.
pub type BackupProgressFn<'a> = &'a (dyn Fn(&BackupProgress) + Sync);

/// What the caller plugs into a run. Every method may be called from any thread of the run.
pub trait BackupHooks: Sync {
    /// Progress snapshots, throttled by the engine. Informational only: nothing depends on when it returns.
    fn progress(&self, _progress: &BackupProgress) {}

    /// Called right before the engine opens `file` in the library to read it, once per read (not for an
    /// upload resumed from the cache). Block here to pause the run, for example while the user needs the
    /// library drive; return when the stop flag is raised.
    fn before_read(&self, _file: &SourceFile) {}

    /// Called once by a run that was not stopped, after the last file and before the final manifest: the
    /// path of a consistent copy of the app database to store with the backup (see `snapshot_sqlite`), made
    /// now so it is as fresh as the manifest. `None` leaves the snapshot already on Drive in place.
    fn db_snapshot(&self) -> Option<PathBuf> {
        None
    }
}

/// Hooks of a caller that only wants progress.
struct ProgressOnly<'a>(BackupProgressFn<'a>);

impl BackupHooks for ProgressOnly<'_> {
    fn progress(&self, progress: &BackupProgress) {
        (self.0)(progress);
    }
}

pub struct BackupEngine {
    pub(crate) key: BackupKey,
    pub(crate) drive: Arc<DriveClient>,
    pub(crate) state: StateStore,
    pub(crate) options: BackupOptions,
    running: Mutex<()>,
    publishing: Mutex<()>,
}

/// Everything the worker threads of one run share.
pub(crate) struct Run<'a> {
    pub engine: &'a BackupEngine,
    pub folders: Folders,
    pub shards: Mutex<HashMap<String, String>>,
    pub tracker: Tracker,
    pub hooks: &'a dyn BackupHooks,
    pub stop: &'a AtomicBool,
    pub budget: TempBudget,
    pub claims: Claims,
    pub next: AtomicUsize,
    /// Raised when a worker hit a condition that dooms the whole run (network, sign-in, quota).
    pub halt: AtomicBool,
    pub fatal: Mutex<Option<BackupError>>,
    pub last_manifest: Mutex<Instant>,
    pub uploaded: AtomicU64,
    pub deduplicated: AtomicU64,
    pub uploaded_bytes: AtomicU64,
    pub manifest_generation: AtomicU64,
}

pub(crate) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

impl BackupEngine {
    /// Opens (or creates) the state database at `state_path`.
    pub fn new(key: BackupKey, drive: Arc<DriveClient>, state_path: &Path, options: BackupOptions) -> Result<Self> {
        Ok(Self::with_state(key, drive, StateStore::open(state_path)?, options))
    }

    pub fn with_state(key: BackupKey, drive: Arc<DriveClient>, state: StateStore, options: BackupOptions) -> Self {
        Self {
            key,
            drive,
            state,
            options,
            running: Mutex::new(()),
            publishing: Mutex::new(()),
        }
    }

    /// The state store, for status queries (`counts`, `file_statuses`, `failures`).
    pub fn state(&self) -> &StateStore {
        &self.state
    }

    pub fn drive(&self) -> &Arc<DriveClient> {
        &self.drive
    }

    /// Seconds since the Unix epoch of the last run that finished without being stopped.
    pub fn last_backup_at(&self) -> Result<Option<i64>> {
        Ok(self.state.meta(META_LAST_BACKUP)?.and_then(|value| value.parse().ok()))
    }

    /// Backs up `files`. Files already uploaded with the same size and mtime are skipped, files
    /// with content already on Drive are only recorded. Remote objects are never deleted.
    ///
    /// Returns `Ok` with `stopped` set when `stop` was raised; `Err` when the run could not go on
    /// (no network after all retries, sign-in required, Drive full). A later run resumes
    /// interrupted uploads from where they stopped.
    pub fn run(
        &self,
        files: &[SourceFile],
        progress: BackupProgressFn<'_>,
        stop: &AtomicBool,
    ) -> Result<BackupSummary> {
        self.run_with(files, &ProgressOnly(progress), stop)
    }

    /// [`Self::run`] with every hook: progress, a pause point before each library read, and the database
    /// snapshot to store with the backup.
    pub fn run_with(&self, files: &[SourceFile], hooks: &dyn BackupHooks, stop: &AtomicBool) -> Result<BackupSummary> {
        let Ok(_running) = self.running.try_lock() else {
            return Err(BackupError::Protocol("a backup run is already in progress".to_owned()));
        };
        match self.run_exclusive(files, hooks, stop) {
            Err(BackupError::Stopped) => Ok(BackupSummary {
                stopped: true,
                ..BackupSummary::default()
            }),
            other => other,
        }
    }

    fn run_exclusive(&self, files: &[SourceFile], hooks: &dyn BackupHooks, stop: &AtomicBool) -> Result<BackupSummary> {
        fs::create_dir_all(&self.options.cache_dir).map_err(BackupError::io(format!(
            "create cache directory {:?}",
            self.options.cache_dir
        )))?;
        let folders = self.prepare_remote(stop)?;
        let run_number = self.state.begin_run()?;
        let plans = self.state.plan_run(files, run_number)?;
        self.state.drop_unfinished_not_seen_in(run_number)?;
        self.clean_cache()?;
        let work: Vec<(&SourceFile, Option<ObjectId>)> = files
            .iter()
            .zip(plans)
            .filter_map(|(file, plan)| match plan {
                Plan::Skip => None,
                Plan::Work { resume } => Some((file, resume)),
            })
            .collect();
        let skipped = (files.len() - work.len()) as u64;
        let skipped_bytes: u64 =
            files.iter().map(|file| file.size).sum::<u64>() - work.iter().map(|(file, _)| file.size).sum::<u64>();

        let run = Run {
            engine: self,
            folders,
            shards: Mutex::new(HashMap::new()),
            tracker: Tracker::new(files.len() as u64, files.iter().map(|file| file.size).sum()),
            hooks,
            stop,
            budget: TempBudget::new(self.options.max_temp_bytes),
            claims: Claims::default(),
            next: AtomicUsize::new(0),
            halt: AtomicBool::new(false),
            fatal: Mutex::new(None),
            last_manifest: Mutex::new(Instant::now()),
            uploaded: AtomicU64::new(0),
            deduplicated: AtomicU64::new(0),
            uploaded_bytes: AtomicU64::new(0),
            manifest_generation: AtomicU64::new(0),
        };
        for _ in 0..skipped {
            run.tracker.file_done();
        }
        run.tracker.add_bytes(skipped_bytes);
        run.emit(BackupStage::Encrypting, None, true);

        let workers = self.options.workers.clamp(1, work.len().max(1));
        thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| run.work_through(&work));
            }
        });

        let fatal = run.fatal.lock().unwrap_or_else(PoisonError::into_inner).take();
        let stopped = stop.load(Ordering::Relaxed);
        if !stopped && let Some(error) = fatal {
            return Err(error);
        }
        if !stopped {
            run.finish()?;
        }
        let generation = run.manifest_generation.load(Ordering::Relaxed);
        Ok(BackupSummary {
            uploaded: run.uploaded.load(Ordering::Relaxed),
            deduplicated: run.deduplicated.load(Ordering::Relaxed),
            skipped,
            failed: run.tracker.failed(),
            uploaded_bytes: run.uploaded_bytes.load(Ordering::Relaxed),
            stopped,
            manifest_generation: (generation > 0).then_some(generation),
        })
    }

    /// Finds or creates the folders on Drive. When the state database does not belong to the
    /// folder found (new Mac, lost cache, another account), it is rebuilt from the remote manifest
    /// so nothing already on Drive is uploaded again.
    pub(crate) fn prepare_remote(&self, stop: &AtomicBool) -> Result<Folders> {
        let drive = self.drive.as_ref();
        let known_root = self.state.meta(META_ROOT)?;
        let cached = match &known_root {
            Some(id) => drive.metadata(id, stop)?.filter(|folder| !folder.trashed),
            None => None,
        };
        let root = match cached {
            Some(folder) => folder.id,
            None => match remote::find_root(drive, &self.options.folder_name, stop)? {
                Some(folder) => folder.id,
                None => {
                    drive
                        .create_folder(&self.options.folder_name, None, &[(ROLE_KEY, ROLE_ROOT)], stop)?
                        .id
                }
            },
        };
        let folders = Folders {
            objects: remote::ensure_folder(drive, &root, OBJECTS_FOLDER, stop)?,
            manifests: remote::ensure_folder(drive, &root, MANIFESTS_FOLDER, stop)?,
            db: remote::ensure_folder(drive, &root, DB_FOLDER, stop)?,
        };
        if known_root.as_deref() != Some(root.as_str()) {
            log::info!("state database is new for this Drive folder, adopting the remote manifest");
            self.state.reset()?;
            if let Some(manifest) = remote::fetch_latest_manifest(drive, &self.key, &folders.manifests, stop)? {
                self.state.import_manifest(&manifest)?;
                if let Some(snapshot) = &manifest.db_snapshot {
                    let json =
                        serde_json::to_string(snapshot).map_err(|error| BackupError::Manifest(error.to_string()))?;
                    self.state.set_meta(META_DB_SNAPSHOT, &json)?;
                }
            }
            self.state.set_meta(META_ROOT, &root)?;
        }
        Ok(folders)
    }

    /// Removes ciphertext left behind by earlier runs, except files an open upload still needs.
    fn clean_cache(&self) -> Result<()> {
        let live = self.state.live_temp_names()?;
        let read_error = || format!("read cache directory {:?}", self.options.cache_dir);
        for entry in fs::read_dir(&self.options.cache_dir).map_err(BackupError::io(read_error()))? {
            let entry = entry.map_err(BackupError::io(read_error()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(TEMP_SUFFIX) && !live.contains(&name) {
                remove_temp(&entry.path());
            }
        }
        Ok(())
    }

    /// Deletes the given objects from Drive and from the manifest: the only way anything leaves
    /// the backup. `permanently` skips the Drive trash (frees quota at once); otherwise the files
    /// stay recoverable in the trash for 30 days. Returns how many objects were removed.
    pub fn prune(&self, object_ids: &[ObjectId], permanently: bool, stop: &AtomicBool) -> Result<u64> {
        let Ok(_running) = self.running.try_lock() else {
            return Err(BackupError::Protocol(
                "cannot prune while a backup run is in progress".to_owned(),
            ));
        };
        let folders = self.prepare_remote(stop)?;
        let mut removed = 0;
        for object_id in object_ids {
            let Some(drive_file_id) = self.state.object(object_id)?.and_then(|object| object.drive_file_id) else {
                continue;
            };
            if permanently {
                self.drive.delete(&drive_file_id, stop)?;
            } else {
                self.drive.trash(&drive_file_id, stop)?;
            }
            self.state.remove_objects(std::slice::from_ref(object_id))?;
            self.state.set_meta(META_DIRTY, "1")?;
            removed += 1;
        }
        if removed > 0 {
            self.publish_manifest(&folders, stop)?;
        }
        Ok(removed)
    }
}

/// Best-effort removal of a cache file; a leftover is cleaned by the next run.
pub(crate) fn remove_temp(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("could not remove temporary file {path:?}: {error}");
    }
}
