//! The restore job: download and decrypt the backup into a folder outside the library.

use std::{
    path::Path,
    sync::{Arc, atomic::Ordering},
    thread,
};

use kho_anh_backup::{
    BackupError, BackupKey, DriveClient, RestoreEngine, RestoreOptions, RestoreProgress, RestoreSelection,
};

use super::{RemoteSummary, RestoreStatus, backup_error, job::local_time, message, paths};
use crate::{
    error::{KhoError, KhoResult},
    library::Library,
};

impl Library {
    /// Starts restoring into `target`: the assets `ids`, or everything in the remote index. Works without the
    /// library (a new Mac); needs the OAuth client, the sign-in and the key.
    pub fn start_restore(self: &Arc<Self>, target: &str, ids: Option<&[i64]>) -> KhoResult<()> {
        let roots = self.db.roots()?;
        let target = paths::check_restore_target(target, &roots)?;
        let selection = match ids {
            None => RestoreSelection::All,
            Some(ids) => {
                let labels = paths::RootLabels::new(&roots);
                let paths = self.db.paths_of_ids(ids)?;
                RestoreSelection::Paths(paths.iter().filter_map(|path| labels.relative(path)).collect())
            }
        };
        if self.db.backup_settings()?.account.is_none() {
            return Err(backup_error(BackupError::SignInRequired));
        }
        let key = BackupKey::load(self.backup.secrets.as_ref()).map_err(backup_error)?;
        let drive = self.backup.drive(&self.db)?;
        if self.backup.restoring.swap(true, Ordering::AcqRel) {
            return Err(message("Đang khôi phục, hãy đợi xong hoặc dừng lần khôi phục hiện tại"));
        }
        self.backup.restore_stop.store(false, Ordering::Release);
        let starting = RestoreStatus {
            running: true,
            ..RestoreStatus::default()
        };
        self.backup.restore_status.update(|status| *status = starting, true);
        let library = Arc::clone(self);
        let spawned = thread::Builder::new().name("kho-restore".to_string()).spawn(move || {
            let _activity = crate::activity::Activity::begin("Restoring photos from Google Drive");
            library.run_restore(key, drive, &selection, &target);
        });
        if let Err(e) = spawned {
            self.backup.restoring.store(false, Ordering::Release);
            self.backup
                .restore_status
                .update(|status| *status = RestoreStatus::default(), true);
            return Err(KhoError::Message(format!("Không khởi động được việc khôi phục: {e}")));
        }
        Ok(())
    }

    /// The restore engine for the stored OAuth client, sign-in and key.
    fn restore_engine(&self) -> KhoResult<RestoreEngine> {
        if self.db.backup_settings()?.account.is_none() {
            return Err(backup_error(BackupError::SignInRequired));
        }
        let key = BackupKey::load(self.backup.secrets.as_ref()).map_err(backup_error)?;
        Ok(RestoreEngine::new(
            key,
            self.backup.drive(&self.db)?,
            RestoreOptions::default(),
        ))
    }

    /// What is on Drive now, read from the remote index: asks Google, so it can take a few seconds. An
    /// account without a backup reads as all zeros.
    pub fn backup_remote_summary(&self) -> KhoResult<RemoteSummary> {
        let manifest = match self.restore_engine()?.fetch_manifest(&self.backup.shutdown) {
            Ok(manifest) => manifest,
            Err(BackupError::NoRemoteBackup) => return Ok(RemoteSummary::default()),
            Err(e) => return Err(backup_error(e)),
        };
        Ok(RemoteSummary {
            files: manifest.files.len() as u64,
            bytes: manifest.files.iter().map(|file| file.object.size).sum(),
            manifest_generation: manifest.generation,
            snapshot_at: manifest
                .db_snapshot
                .as_ref()
                .and_then(|snapshot| local_time(snapshot.taken_at)),
        })
    }

    /// Downloads and decrypts the newest database snapshot of the backup into the folder `target`, as a new
    /// file named after the time the snapshot was taken. Never touches the live database: the app data folder
    /// and the library are refused, and an existing different file is left alone. Returns the file's path.
    pub fn restore_library_snapshot(&self, target: &str) -> KhoResult<String> {
        let data_dir = self.backup.db_path.parent().unwrap_or_else(|| Path::new("/"));
        let folder = paths::check_snapshot_target(target, data_dir, &self.db.roots()?)?;
        let engine = self.restore_engine()?;
        let stop = &self.backup.shutdown;
        let manifest = engine.fetch_manifest(stop).map_err(backup_error)?;
        let Some(snapshot) = &manifest.db_snapshot else {
            return Err(message(
                "Bản sao lưu trên Google Drive chưa có bản chụp cơ sở dữ liệu. Hãy chạy sao lưu một lần cho tới khi xong.",
            ));
        };
        let taken = chrono::DateTime::from_timestamp(snapshot.taken_at, 0).map_or_else(
            || snapshot.taken_at.to_string(),
            |time| time.with_timezone(&chrono::Local).format("%Y%m%d-%H%M%S").to_string(),
        );
        let destination = folder.join(format!("library-restored-{taken}.db"));
        match engine.restore_db_snapshot(&manifest, &destination, stop) {
            Ok(_) => {
                log::info!("Database snapshot restored to {}", destination.display());
                Ok(destination.to_string_lossy().into_owned())
            }
            Err(BackupError::Io { source, .. }) if source.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(KhoError::Message(format!(
                    "Đã có một tệp khác tên {} trong thư mục đích, giữ nguyên tệp đó",
                    destination.display()
                )))
            }
            Err(e) => Err(backup_error(e)),
        }
    }

    pub fn stop_restore(&self) {
        if self.backup.restoring.load(Ordering::Acquire) {
            self.backup.restore_stop.store(true, Ordering::Release);
        }
    }

    /// The whole restore on the calling thread. Expects `backup.restoring` to be set and clears it.
    fn run_restore(&self, key: BackupKey, drive: Arc<DriveClient>, selection: &RestoreSelection, target: &Path) {
        let stop = &self.backup.restore_stop;
        let engine = RestoreEngine::new(key, drive, RestoreOptions::default());
        let progress = |progress: &RestoreProgress| {
            self.backup.restore_status.update(
                |status| {
                    status.done = progress.done;
                    status.total = progress.total;
                    status.done_bytes = progress.done_bytes;
                    status.total_bytes = progress.total_bytes;
                },
                false,
            );
        };
        let restored = engine
            .fetch_manifest(stop)
            .and_then(|manifest| engine.restore(&manifest, selection, target, &progress, stop));
        let errors = match restored {
            Ok(summary) => {
                log::info!(
                    "Restore into {}: {} restored, {} already there, {} conflicts, {} failed, stopped: {}",
                    target.display(),
                    summary.restored,
                    summary.already_present,
                    summary.conflicts.len(),
                    summary.failed.len(),
                    summary.stopped
                );
                let conflicts = summary
                    .conflicts
                    .into_iter()
                    .map(|path| format!("{path}: đã có một tệp khác ở thư mục đích, giữ nguyên tệp đó"));
                let failed = summary
                    .failed
                    .into_iter()
                    .map(|(path, reason)| format!("{path}: {reason}"));
                conflicts.chain(failed).collect()
            }
            Err(BackupError::Stopped) => Vec::new(),
            Err(e) => {
                log::error!("Restore failed: {e}");
                vec![backup_error(e).to_string()]
            }
        };
        self.backup.restoring.store(false, Ordering::Release);
        self.backup.restore_status.update(
            |status| {
                status.running = false;
                status.errors = errors;
            },
            true,
        );
    }
}
