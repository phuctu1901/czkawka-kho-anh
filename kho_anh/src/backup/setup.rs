//! Setting the backup up: the user's OAuth client, the Google sign-in, the encryption key and the options.

use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use kho_anh_backup::{
    ACCOUNT_BACKUP_KEY, ACCOUNT_CLIENT_SECRET, ACCOUNT_REFRESH_TOKEN, BackupKey, DEFAULT_FOLDER_NAME,
};

use super::{BackupConfig, backup_error, limit_bytes, lock, message};
use crate::{
    error::{KhoError, KhoResult},
    library::Library,
};

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

impl Library {
    pub fn backup_config(&self) -> KhoResult<BackupConfig> {
        let settings = self.db.backup_settings()?;
        Ok(BackupConfig {
            enabled: settings.enabled,
            has_key: BackupKey::exists(self.backup.secrets.as_ref()).map_err(backup_error)?,
            account: settings.account.filter(|_| settings.client_id.is_some()),
            client_id_set: settings.client_id.is_some(),
            folder_name: DEFAULT_FOLDER_NAME.to_string(),
            bandwidth_limit_kbps: settings.bandwidth_limit_kbps,
            auto_backup: settings.auto_backup,
        })
    }

    /// Stores the user's OAuth client. Another client id ends the sign-in: its refresh token belongs to the
    /// old client.
    pub fn backup_set_client(&self, client_id: &str, client_secret: &str) -> KhoResult<()> {
        self.backup.ensure_idle()?;
        let (client_id, client_secret) = (client_id.trim(), client_secret.trim());
        if client_id.is_empty() || client_secret.is_empty() {
            return Err(message("Cần cả Client ID và Client secret"));
        }
        let mut settings = self.db.backup_settings()?;
        let secrets = &self.backup.secrets;
        secrets
            .set(ACCOUNT_CLIENT_SECRET, client_secret)
            .map_err(backup_error)?;
        if settings.client_id.as_deref() != Some(client_id) {
            secrets.delete(ACCOUNT_REFRESH_TOKEN).map_err(backup_error)?;
            settings.account = None;
            self.forget_quota();
        }
        settings.client_id = Some(client_id.to_string());
        self.db.set_backup_settings(&settings)?;
        self.backup.forget_clients();
        Ok(())
    }

    /// Opens the browser for Google's consent page and waits up to five minutes for the redirect. Returns the
    /// account e-mail.
    pub fn backup_sign_in(&self) -> KhoResult<String> {
        if self.backup.signing_in.swap(true, Ordering::AcqRel) {
            return Err(message("Đang chờ bạn đăng nhập trong trình duyệt"));
        }
        let signed_in = self.sign_in();
        self.backup.signing_in.store(false, Ordering::Release);
        signed_in
    }

    fn sign_in(&self) -> KhoResult<String> {
        let drive = self.backup.drive(&self.db)?;
        let pending = drive.authenticator().begin_sign_in().map_err(backup_error)?;
        (self.backup.open_browser)(pending.authorization_url())
            .map_err(|e| KhoError::Message(format!("Không mở được trình duyệt để đăng nhập Google: {e}")))?;
        pending
            .complete(SIGN_IN_TIMEOUT, &self.backup.shutdown)
            .map_err(backup_error)?;
        let account = drive.about(&self.backup.shutdown).map_err(backup_error)?;
        let mut settings = self.db.backup_settings()?;
        settings.account = Some(account.email.clone());
        self.db.set_backup_settings(&settings)?;
        *lock(&self.backup.quota_checked) = Some(Instant::now());
        self.backup.status.update(
            |status| {
                status.drive_used_bytes = account.used_bytes;
                status.drive_limit_bytes = account.limit_bytes;
                status.last_error = None;
            },
            true,
        );
        log::info!("Signed in to Google Drive for backup");
        Ok(account.email)
    }

    pub fn backup_sign_out(&self) -> KhoResult<()> {
        self.backup.ensure_idle()?;
        match self.backup.drive(&self.db) {
            Ok(drive) => drive.authenticator().sign_out().map_err(backup_error)?,
            // Without a usable client there is nothing to revoke at Google.
            Err(_) => self
                .backup
                .secrets
                .delete(ACCOUNT_REFRESH_TOKEN)
                .map_err(backup_error)?,
        }
        self.forget_account()
    }

    pub(crate) fn forget_account(&self) -> KhoResult<()> {
        let mut settings = self.db.backup_settings()?;
        settings.account = None;
        self.db.set_backup_settings(&settings)?;
        self.forget_quota();
        Ok(())
    }

    fn forget_quota(&self) {
        *lock(&self.backup.quota_checked) = None;
        self.backup.status.update(
            |status| {
                status.drive_used_bytes = None;
                status.drive_limit_bytes = None;
            },
            true,
        );
    }

    /// Creates the encryption key and returns its recovery code, the only time it is ever shown.
    pub fn backup_create_key(&self) -> KhoResult<String> {
        let secrets = self.backup.secrets.as_ref();
        if BackupKey::exists(secrets).map_err(backup_error)? {
            return Err(message(
                "Máy này đã có khoá mã hoá. Mã khôi phục chỉ hiện một lần lúc tạo khoá.",
            ));
        }
        let key = BackupKey::generate();
        key.save(secrets).map_err(backup_error)?;
        log::info!("Backup encryption key created");
        Ok(key.recovery_code())
    }

    /// Takes the key from a recovery code, to reach an existing backup from a new Mac.
    pub fn backup_import_key(&self, recovery_code: &str) -> KhoResult<()> {
        let key = BackupKey::from_recovery_code(recovery_code).map_err(backup_error)?;
        let secrets = self.backup.secrets.as_ref();
        let stored = secrets.get(ACCOUNT_BACKUP_KEY).map_err(backup_error)?;
        if stored.is_some_and(|stored| stored != key.recovery_code()) {
            return Err(message(
                "Máy này đã có một khoá mã hoá khác; mã khôi phục vừa nhập không phải của khoá đó.",
            ));
        }
        key.save(secrets).map_err(backup_error)?;
        log::info!("Backup encryption key imported from a recovery code");
        Ok(())
    }

    /// `bandwidth_limit_kbps` is kilobytes per second and applies to a running backup at once.
    pub fn backup_set_options(
        &self,
        enabled: bool,
        auto_backup: bool,
        bandwidth_limit_kbps: Option<u64>,
    ) -> KhoResult<()> {
        let mut settings = self.db.backup_settings()?;
        settings.enabled = enabled;
        settings.auto_backup = auto_backup;
        settings.bandwidth_limit_kbps = bandwidth_limit_kbps.filter(|kbps| *kbps > 0);
        self.db.set_backup_settings(&settings)?;
        if let Some(drive) = lock(&self.backup.drive).as_ref() {
            drive.throttle().set_limit(limit_bytes(settings.bandwidth_limit_kbps));
        }
        Ok(())
    }
}
