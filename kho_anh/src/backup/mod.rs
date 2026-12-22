//! Encrypted Google Drive backup as the app sees it: the OAuth client, sign-in and key set-up, one backup job
//! and one restore job at a time, and the per-file backup state. Encryption, Drive and the state machine are
//! `kho_anh_backup`'s.
//!
//! Secrets (client secret, refresh token, encryption key) go through a [`SecretStore`], the macOS Keychain in
//! the app, and are never logged; everything else is in the app settings.

mod job;
mod moves;
mod paths;
mod restore;
mod setup;
#[cfg(test)]
pub(crate) mod tests;
mod types;

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use kho_anh_backup::{
    ACCOUNT_CLIENT_SECRET, Authenticator, BackupEngine, BackupKey, BackupOptions, DriveClient, Endpoints, FileStatus,
    MemorySecretStore, OAuthClient, SecretStore,
};

pub(crate) use self::moves::BackupMoves;
pub use self::types::{BackupConfig, BackupState, BackupStatus, RestoreStatus, Stage, backup_error};
use crate::{
    db::Db,
    error::{KhoError, KhoResult},
    library::Library,
    model::AssetDetail,
};

/// Overrides the Keychain service name, so smoke runs never touch the items of the installed app.
pub const KEYCHAIN_SERVICE_ENV: &str = "KHO_ANH_KEYCHAIN_SERVICE";
const STATUS_INTERVAL: Duration = Duration::from_millis(200);
/// The Drive quota shown while idle is asked again after this long.
const QUOTA_MAX_AGE: Duration = Duration::from_secs(300);

/// Opens the Google consent page; the app uses the default browser.
pub type BrowserOpener = Box<dyn Fn(&str) -> io::Result<()> + Send + Sync>;
type Listener<T> = Box<dyn Fn(&T) + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn message(text: &str) -> KhoError {
    KhoError::Message(text.to_string())
}

/// A status value the UI follows through events, sent at most every 200 ms unless forced.
pub struct Channel<T> {
    current: Mutex<(T, Option<Instant>)>,
    listener: Mutex<Option<Listener<T>>>,
}

impl<T: Clone + Default> Default for Channel<T> {
    fn default() -> Self {
        Self {
            current: Mutex::new((T::default(), None)),
            listener: Mutex::new(None),
        }
    }
}

impl<T: Clone> Channel<T> {
    pub fn set_listener(&self, listener: Listener<T>) {
        *lock(&self.listener) = Some(listener);
    }

    pub fn get(&self) -> T {
        lock(&self.current).0.clone()
    }

    fn update(&self, change: impl FnOnce(&mut T), force: bool) {
        let due = {
            let mut current = lock(&self.current);
            change(&mut current.0);
            let due = force || current.1.is_none_or(|at| at.elapsed() >= STATUS_INTERVAL);
            if due {
                current.1 = Some(Instant::now());
            }
            due.then(|| current.0.clone())
        };
        if let Some(value) = due
            && let Some(listener) = lock(&self.listener).as_ref()
        {
            listener(&value);
        }
    }
}

pub struct BackupService {
    secrets: Arc<dyn SecretStore>,
    endpoints: Endpoints,
    open_browser: BrowserOpener,
    /// The backup's own state database, in the app data folder.
    state_path: PathBuf,
    /// Ciphertext waiting for upload and the database snapshot, in the app cache folder.
    cache_dir: PathBuf,
    db_path: PathBuf,
    drive: Mutex<Option<Arc<DriveClient>>>,
    engine: Mutex<Option<Arc<BackupEngine>>>,
    /// Backup state per relative path, read from the state database after each run and every few seconds
    /// during one; `None` until backup is set up.
    file_states: RwLock<Option<HashMap<String, FileStatus>>>,
    pub status: Channel<BackupStatus>,
    pub restore_status: Channel<RestoreStatus>,
    running: AtomicBool,
    stop: AtomicBool,
    restoring: AtomicBool,
    restore_stop: AtomicBool,
    signing_in: AtomicBool,
    /// The app is closing: ends a pending sign-in and quota requests.
    shutdown: AtomicBool,
    checking_quota: AtomicBool,
    quota_checked: Mutex<Option<Instant>>,
    states_loaded: Mutex<Option<Instant>>,
    snapshot_taken: AtomicBool,
}

fn open_in_default_browser(url: &str) -> io::Result<()> {
    let status = std::process::Command::new("open").arg(url).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("open exited with {status}")))
    }
}

#[cfg(target_os = "macos")]
fn keychain() -> Arc<dyn SecretStore> {
    let service = std::env::var(KEYCHAIN_SERVICE_ENV)
        .ok()
        .filter(|service| !service.trim().is_empty())
        .unwrap_or_else(|| kho_anh_backup::DEFAULT_KEYCHAIN_SERVICE.to_string());
    Arc::new(kho_anh_backup::KeychainStore::new(service))
}

#[cfg(not(target_os = "macos"))]
fn keychain() -> Arc<dyn SecretStore> {
    Arc::new(MemorySecretStore::new())
}

impl BackupService {
    pub fn new(
        data_dir: &Path,
        cache_dir: &Path,
        secrets: Arc<dyn SecretStore>,
        endpoints: Endpoints,
        open_browser: BrowserOpener,
    ) -> Self {
        Self {
            secrets,
            endpoints,
            open_browser,
            state_path: data_dir.join("backup-state.db"),
            cache_dir: cache_dir.join("backup"),
            db_path: data_dir.join("library.db"),
            drive: Mutex::new(None),
            engine: Mutex::new(None),
            file_states: RwLock::new(None),
            status: Channel::default(),
            restore_status: Channel::default(),
            running: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            restoring: AtomicBool::new(false),
            restore_stop: AtomicBool::new(false),
            signing_in: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            checking_quota: AtomicBool::new(false),
            quota_checked: Mutex::new(None),
            states_loaded: Mutex::new(None),
            snapshot_taken: AtomicBool::new(false),
        }
    }

    /// The real thing: Google, the Keychain, the default browser.
    pub fn for_app(data_dir: &Path, cache_dir: &Path) -> Self {
        Self::new(
            data_dir,
            cache_dir,
            keychain(),
            Endpoints::google(),
            Box::new(open_in_default_browser),
        )
    }

    /// Secrets in memory and no browser: for libraries opened by tests, which must never reach the Keychain.
    pub fn detached(data_dir: &Path, cache_dir: &Path) -> Self {
        Self::new(
            data_dir,
            cache_dir,
            Arc::new(MemorySecretStore::new()),
            Endpoints::google(),
            Box::new(|_| Err(io::Error::other("no browser in this build"))),
        )
    }

    /// Stops the jobs and anything waiting on the network; uploads resume from where they were on the next run.
    pub fn request_stop(&self) {
        self.shutdown.store(true, Ordering::Release);
        self.stop.store(true, Ordering::Release);
        self.restore_stop.store(true, Ordering::Release);
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    fn ensure_idle(&self) -> KhoResult<()> {
        if self.running.load(Ordering::Acquire) || self.restoring.load(Ordering::Acquire) {
            return Err(message("Hãy dừng việc sao lưu hoặc khôi phục đang chạy trước"));
        }
        Ok(())
    }

    fn forget_clients(&self) {
        *lock(&self.engine) = None;
        *lock(&self.drive) = None;
    }

    /// The Drive client for the stored OAuth client; built once, until the client changes.
    fn drive(&self, db: &Db) -> KhoResult<Arc<DriveClient>> {
        let mut cached = lock(&self.drive);
        if let Some(drive) = cached.as_ref() {
            return Ok(Arc::clone(drive));
        }
        let missing = || message("Chưa nhập OAuth client của Google (Client ID và Client secret)");
        let settings = db.backup_settings()?;
        let client = OAuthClient {
            client_id: settings.client_id.ok_or_else(missing)?,
            client_secret: self
                .secrets
                .get(ACCOUNT_CLIENT_SECRET)
                .map_err(backup_error)?
                .ok_or_else(missing)?,
        };
        let auth = Authenticator::new(client, self.endpoints.clone(), Arc::clone(&self.secrets));
        let drive = Arc::new(DriveClient::new(Arc::new(auth)));
        drive.throttle().set_limit(limit_bytes(settings.bandwidth_limit_kbps));
        *cached = Some(Arc::clone(&drive));
        Ok(drive)
    }

    /// The backup engine with its state database open; needs the OAuth client and the key, not the network.
    fn engine(&self, db: &Db) -> KhoResult<Arc<BackupEngine>> {
        let mut cached = lock(&self.engine);
        if let Some(engine) = cached.as_ref() {
            return Ok(Arc::clone(engine));
        }
        let key = BackupKey::load(self.secrets.as_ref()).map_err(backup_error)?;
        let drive = self.drive(db)?;
        let mut options = BackupOptions::new(&self.cache_dir);
        options.db_snapshot = Some(self.snapshot_path());
        let engine = Arc::new(BackupEngine::new(key, drive, &self.state_path, options).map_err(backup_error)?);
        *cached = Some(Arc::clone(&engine));
        Ok(engine)
    }

    fn snapshot_path(&self) -> PathBuf {
        self.cache_dir.join("library-snapshot.db")
    }
}

/// Kilobytes per second of the settings as the throttle's bytes per second; 0 means no limit.
fn limit_bytes(kbps: Option<u64>) -> Option<u64> {
    kbps.filter(|kbps| *kbps > 0).map(|kbps| kbps.saturating_mul(1000))
}

impl Library {
    /// The current status at once. While signed in, a Drive quota older than five minutes is asked again in the
    /// background and arrives as a `backup-status` event.
    pub fn backup_status(self: &Arc<Self>) -> KhoResult<BackupStatus> {
        let signed_in = self.db.backup_settings()?.account.is_some();
        let stale = lock(&self.backup.quota_checked).is_none_or(|at| at.elapsed() >= QUOTA_MAX_AGE);
        if signed_in && stale && !self.backup.checking_quota.swap(true, Ordering::AcqRel) {
            let library = Arc::clone(self);
            let spawned = std::thread::Builder::new()
                .name("kho-backup-quota".to_string())
                .spawn(move || {
                    library.refresh_quota();
                    library.backup.checking_quota.store(false, Ordering::Release);
                });
            if let Err(e) = spawned {
                log::warn!("Cannot start the Drive quota thread: {e}");
                self.backup.checking_quota.store(false, Ordering::Release);
            }
        }
        Ok(self.backup.status.get())
    }

    pub(crate) fn refresh_quota(&self) {
        *lock(&self.backup.quota_checked) = Some(Instant::now());
        let account = self
            .backup
            .drive(&self.db)
            .and_then(|drive| drive.about(&self.backup.shutdown).map_err(backup_error));
        match account {
            Ok(account) => self.backup.status.update(
                |status| {
                    status.drive_used_bytes = account.used_bytes;
                    status.drive_limit_bytes = account.limit_bytes;
                },
                true,
            ),
            Err(e) => log::warn!("Cannot read the Drive quota: {e}"),
        }
    }

    /// [`Db::asset_detail`] with the backup state of the file.
    pub fn asset_detail(&self, id: i64) -> KhoResult<AssetDetail> {
        let mut detail = self.db.asset_detail(id)?;
        let states = self.backup.file_states.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(states) = states.as_ref()
            && let Some(relative) = paths::RootLabels::new(&self.db.roots()?).relative(&detail.path)
        {
            let in_backup_set = detail.trashed_at.is_none() && !detail.summary.offline;
            detail.backup_state = match states.get(&relative) {
                Some(status) => BackupState::from(*status),
                None if in_backup_set => BackupState::Pending,
                None => BackupState::None,
            };
        }
        Ok(detail)
    }

    /// Loads the per-file backup state at start, when backup was set up before. Reads the Keychain only then.
    pub fn init_backup(&self) {
        match self.db.backup_settings() {
            Ok(settings) if settings.client_id.is_some() => {}
            Ok(_) => {
                log::info!("Backup is not set up");
                return;
            }
            Err(e) => {
                log::warn!("Cannot read the backup settings: {e}");
                return;
            }
        }
        match self
            .backup
            .engine(&self.db)
            .and_then(|engine| self.load_backup_state(&engine))
        {
            Ok(()) => log::info!("Backup state loaded"),
            Err(e) => log::info!("Backup is not ready: {e}"),
        }
    }
}
