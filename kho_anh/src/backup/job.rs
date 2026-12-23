//! The backup job: list the library files, run the engine, keep status and per-file state current.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, PoisonError, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

use kho_anh_backup::{BackupEngine, BackupError, BackupHooks, BackupProgress, FileStatus, SourceFile, snapshot_sqlite};

use super::{BackupStatus, Stage, backup_error, lock, message, messages::file_error, paths::RootLabels};
use crate::{
    error::{KhoError, KhoResult},
    library::Library,
};

/// How often the per-file state is read again during a run.
const STATE_REFRESH: Duration = Duration::from_secs(5);
const QUIET_STEP: Duration = Duration::from_millis(100);

pub(super) fn local_time(unix_seconds: i64) -> Option<String> {
    Some(
        chrono::DateTime::from_timestamp(unix_seconds, 0)?
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string(),
    )
}

/// What a backup run asks of the app.
struct RunHooks<'a> {
    library: &'a Library,
    engine: &'a BackupEngine,
}

impl BackupHooks for RunHooks<'_> {
    fn progress(&self, progress: &BackupProgress) {
        self.library.on_backup_progress(self.engine, progress);
    }

    fn before_read(&self, _file: &SourceFile) {
        self.library.backup_wait_for_quiet();
    }

    fn db_snapshot(&self) -> Option<PathBuf> {
        self.library.snapshot_database()
    }
}

impl Library {
    /// The engine when everything a backup needs is there: OAuth client, sign-in and key.
    fn backup_ready(&self) -> KhoResult<Arc<BackupEngine>> {
        let settings = self.db.backup_settings()?;
        if settings.client_id.is_none() {
            return Err(message(
                "Chưa nhập OAuth client của Google (Client ID và Client secret)",
            ));
        }
        if settings.account.is_none() {
            return Err(backup_error(BackupError::SignInRequired));
        }
        self.backup.engine(&self.db)
    }

    /// Starts a backup run in the background and turns backup on; does nothing when one is running.
    pub fn start_backup(self: &Arc<Self>) -> KhoResult<()> {
        let engine = self.backup_ready()?;
        if self.backup.running.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        // A backup reads files by the paths the index had when it started.
        if self.cleanup.organizing() {
            self.backup.running.store(false, Ordering::Release);
            return Err(message("Đang sắp xếp thư mục ảnh, hãy đợi xong rồi sao lưu"));
        }
        let mut settings = self.db.backup_settings()?;
        if !settings.enabled {
            settings.enabled = true;
            if let Err(e) = self.db.set_backup_settings(&settings) {
                self.backup.running.store(false, Ordering::Release);
                return Err(e);
            }
        }
        self.backup.stop.store(false, Ordering::Release);
        self.backup.status.update(
            |status| {
                status.running = true;
                status.stage = Stage::Encrypting;
                status.last_error = None;
            },
            true,
        );
        let library = Arc::clone(self);
        let spawned = thread::Builder::new().name("kho-backup".to_string()).spawn(move || {
            let _activity = crate::activity::Activity::begin("Backing up photos to Google Drive");
            library.run_backup(&engine);
        });
        if let Err(e) = spawned {
            self.backup.running.store(false, Ordering::Release);
            self.backup.status.update(|status| *status = idle(status, None), true);
            return Err(KhoError::Message(format!("Không khởi động được việc sao lưu: {e}")));
        }
        Ok(())
    }

    pub fn stop_backup(&self) {
        if self.backup.running.load(Ordering::Acquire) {
            self.backup.stop.store(true, Ordering::Release);
        }
    }

    /// Starts a run when the user asked for automatic backup and everything is set up.
    pub fn maybe_auto_backup(self: &Arc<Self>) {
        match self.db.backup_settings() {
            Ok(settings) if settings.enabled && settings.auto_backup && settings.account.is_some() => {
                if let Err(e) = self.start_backup() {
                    log::info!("Automatic backup not started: {e}");
                }
            }
            Ok(_) => {}
            Err(e) => log::warn!("Cannot read the backup settings: {e}"),
        }
    }

    /// Files to back up: every asset that is not trashed or offline, below a library root that is reachable
    /// now. An unplugged drive must not turn its files into thousands of errors.
    fn backup_sources(&self) -> KhoResult<Vec<SourceFile>> {
        let roots = self.db.roots()?;
        let labels = RootLabels::new(&roots);
        let reachable: Vec<String> = roots
            .iter()
            .filter(|root| Path::new(root).is_dir())
            .map(|root| format!("{}/", root.trim_end_matches('/')))
            .collect();
        if reachable.is_empty() && !roots.is_empty() {
            return Err(message("Không truy cập được thư mục thư viện (ổ đĩa chưa được cắm?)"));
        }
        Ok(self
            .db
            .backup_sources()?
            .into_iter()
            .filter(|(path, _, _)| reachable.iter().any(|root| path.starts_with(root.as_str())))
            .filter_map(|(path, size, mtime_ns)| {
                Some(SourceFile {
                    relative_path: labels.relative(&path)?,
                    absolute_path: path.into(),
                    size,
                    mtime_ns,
                })
            })
            .collect())
    }

    /// The whole backup run on the calling thread. Expects `backup.running` to be set and clears it.
    pub(crate) fn run_backup(&self, engine: &BackupEngine) {
        let started = Instant::now();
        let finished = self.backup_sources().and_then(|sources| {
            log::info!("Backup: {} files in the library", sources.len());
            let run = engine.run_with(&sources, &RunHooks { library: self, engine }, &self.backup.stop);
            if matches!(run, Err(BackupError::SignInRequired))
                && let Err(e) = self.forget_account()
            {
                log::warn!("Cannot record that the Google sign-in ended: {e}");
            }
            run.map_err(backup_error)
        });
        let mut error = match finished {
            Ok(summary) => {
                log::info!("Backup finished in {:?}: {summary:?}", started.elapsed());
                None
            }
            Err(e) => {
                log::error!("Backup failed: {e}");
                Some(e.to_string())
            }
        };
        match engine.state().failures() {
            Ok(failures) if error.is_none() => {
                if let Some(first) = failures.first() {
                    error = Some(format!(
                        "{} tệp chưa sao lưu được, ví dụ {}",
                        failures.len(),
                        file_error(first)
                    ));
                }
            }
            Ok(_) => {}
            Err(e) => log::warn!("Cannot read the failed files of the backup: {e}"),
        }
        self.backup.status.update(|status| status.last_error = error, false);
        if let Err(e) = self.load_backup_state(engine) {
            log::warn!("Cannot read the backup state: {e}");
        }
        self.backup.running.store(false, Ordering::Release);
        self.backup.status.update(|status| status.running = false, true);
        self.refresh_quota();
    }

    /// Lets pictures the user is waiting for go first: holds a backup worker back from the library drive
    /// while interactive work is busy, until the run is stopped.
    fn backup_wait_for_quiet(&self) {
        // Uploads from the phone write to the library drive; they go first as well.
        while (self.priority.busy() || self.wifi.uploading()) && !self.backup.stop.load(Ordering::Relaxed) {
            thread::sleep(QUIET_STEP);
        }
    }

    /// Called by the engine on its worker threads, and on the run thread at the start and the end.
    fn on_backup_progress(&self, engine: &BackupEngine, progress: &BackupProgress) {
        self.backup.status.update(
            |status| {
                status.running = true;
                status.stage = Stage::from(progress.stage);
                status.uploaded = progress.uploaded;
                status.pending = progress.pending;
                status.failed = progress.failed;
                status.total = progress.total;
                status.uploaded_bytes = progress.uploaded_bytes;
                status.total_bytes = progress.total_bytes;
                status.current_file.clone_from(&progress.current_file);
                status.speed_bytes_per_sec = progress.speed_bytes_per_sec;
            },
            false,
        );
        let states_due = {
            let mut loaded = lock(&self.backup.states_loaded);
            let due = loaded.is_none_or(|at| at.elapsed() >= STATE_REFRESH);
            if due {
                *loaded = Some(Instant::now());
            }
            due
        };
        if states_due && let Err(e) = self.load_file_states(engine) {
            log::warn!("Cannot read the backup state: {e}");
        }
    }

    /// Writes a consistent copy of the app database for the engine to store with the backup. On failure the
    /// snapshot already on Drive stays.
    fn snapshot_database(&self) -> Option<PathBuf> {
        let target = self.backup.snapshot_path();
        let fresh = target.with_extension("db.new");
        let copied = fs::remove_file(&fresh)
            .or_else(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(e)
                }
            })
            .map_err(|e| e.to_string())
            .and_then(|()| snapshot_sqlite(&self.backup.db_path, &fresh).map_err(|e| e.to_string()))
            .and_then(|()| fs::rename(&fresh, &target).map_err(|e| e.to_string()));
        match copied {
            Ok(()) => Some(target),
            Err(e) => {
                log::warn!("Cannot snapshot the library database for the backup: {e}");
                None
            }
        }
    }

    fn load_file_states(&self, engine: &BackupEngine) -> KhoResult<HashMap<String, FileStatus>> {
        let states: HashMap<String, FileStatus> = engine
            .state()
            .file_statuses()
            .map_err(backup_error)?
            .into_iter()
            .collect();
        *self.backup.file_states.write().unwrap_or_else(PoisonError::into_inner) = Some(states.clone());
        *lock(&self.backup.states_loaded) = Some(Instant::now());
        Ok(states)
    }

    /// Reads the per-file state and counts the library against it, for the status shown while idle.
    pub(crate) fn load_backup_state(&self, engine: &BackupEngine) -> KhoResult<()> {
        let states = self.load_file_states(engine)?;
        let labels = RootLabels::new(&self.db.roots()?);
        let mut counted = BackupStatus::default();
        for (path, size, _) in self.db.backup_sources()? {
            counted.total += 1;
            counted.total_bytes += size;
            match labels.relative(&path).and_then(|relative| states.get(&relative)) {
                Some(FileStatus::Uploaded) => {
                    counted.uploaded += 1;
                    counted.uploaded_bytes += size;
                }
                Some(FileStatus::Failed) => counted.failed += 1,
                _ => counted.pending += 1,
            }
        }
        let last_backup_at = engine.last_backup_at().map_err(backup_error)?.and_then(local_time);
        self.backup.status.update(
            |status| {
                *status = BackupStatus {
                    running: status.running,
                    last_backup_at,
                    ..idle(status, Some(&counted))
                };
            },
            false,
        );
        Ok(())
    }
}

/// `status` as it reads when nothing runs, with new counts when given.
fn idle(status: &BackupStatus, counted: Option<&BackupStatus>) -> BackupStatus {
    let counts = counted.unwrap_or(status);
    BackupStatus {
        running: false,
        stage: Stage::Idle,
        uploaded: counts.uploaded,
        pending: counts.pending,
        failed: counts.failed,
        total: counts.total,
        uploaded_bytes: counts.uploaded_bytes,
        total_bytes: counts.total_bytes,
        current_file: None,
        speed_bytes_per_sec: 0,
        last_error: status.last_error.clone(),
        last_backup_at: status.last_backup_at.clone(),
        drive_used_bytes: status.drive_used_bytes,
        drive_limit_bytes: status.drive_limit_bytes,
    }
}
