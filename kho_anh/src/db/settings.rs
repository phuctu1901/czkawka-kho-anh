use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::Db;
use crate::error::{KhoError, KhoResult};

const ROOTS_KEY: &str = "roots";
const LAST_INDEXED_KEY: &str = "last_indexed_at";
const IMPORT_DESTINATIONS_KEY: &str = "import_destinations";
const BACKUP_KEY: &str = "backup";
const WIFI_KEY: &str = "phone_wifi";
const WIFI_LAST_UPLOAD_KEY: &str = "phone_wifi_last_upload";

/// Settings of the Wi-Fi backup server for the Immich phone app. The account lives in the server's own
/// database, never here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WifiSettings {
    pub enabled: bool,
    pub port: u16,
    /// Folder the uploads go to; `None` = where the iPhone import goes (the first library root).
    pub destination: Option<String>,
    /// Listen on every interface (home network, Tailscale) instead of this Mac only.
    pub all_interfaces: bool,
}

impl Default for WifiSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: kho_anh_server::DEFAULT_PORT,
            destination: None,
            all_interfaces: true,
        }
    }
}

/// What the app remembers about the Google Drive backup. Secrets (client secret, refresh token, encryption key)
/// are not here; they live in the Keychain.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSettings {
    pub client_id: Option<String>,
    /// E-mail of the signed-in Google account.
    pub account: Option<String>,
    /// Gates automatic backup only; a backup started by hand turns it on.
    pub enabled: bool,
    pub auto_backup: bool,
    /// Kilobytes per second, 1 = 1000 bytes/s.
    pub bandwidth_limit_kbps: Option<u64>,
}

impl Db {
    pub(super) fn setting(&self, key: &str) -> KhoResult<Option<String>> {
        self.with(|conn| {
            Ok(conn
                .query_row("SELECT value FROM settings WHERE key = ?", [key], |row| row.get(0))
                .optional()?)
        })
    }

    pub(super) fn set_setting(&self, key: &str, value: &str) -> KhoResult<()> {
        self.with(|conn| {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                params![key, value],
            )?;
            Ok(())
        })
    }

    pub fn roots(&self) -> KhoResult<Vec<String>> {
        match self.setting(ROOTS_KEY)? {
            Some(json) => {
                serde_json::from_str(&json).map_err(|e| KhoError::Message(format!("Cài đặt thư mục hỏng: {e}")))
            }
            None => Ok(Vec::new()),
        }
    }

    pub fn set_roots(&self, roots: &[String]) -> KhoResult<()> {
        let json = serde_json::to_string(roots).map_err(|e| KhoError::Message(e.to_string()))?;
        self.set_setting(ROOTS_KEY, &json)
    }

    pub fn last_indexed_at(&self) -> KhoResult<Option<String>> {
        self.setting(LAST_INDEXED_KEY)
    }

    pub fn set_last_indexed_at(&self, at: &str) -> KhoResult<()> {
        self.set_setting(LAST_INDEXED_KEY, at)
    }

    /// Folders below a library root that an iPhone import was placed in; their import journals are not found
    /// by looking at the roots alone.
    pub fn import_destinations(&self) -> KhoResult<Vec<String>> {
        match self.setting(IMPORT_DESTINATIONS_KEY)? {
            Some(json) => serde_json::from_str(&json)
                .map_err(|e| KhoError::Message(format!("Cài đặt thư mục nhập ảnh hỏng: {e}"))),
            None => Ok(Vec::new()),
        }
    }

    pub fn remember_import_destination(&self, destination: &str) -> KhoResult<()> {
        let mut destinations = self.import_destinations()?;
        if destinations.iter().any(|known| known == destination) {
            return Ok(());
        }
        destinations.push(destination.to_string());
        let json = serde_json::to_string(&destinations).map_err(|e| KhoError::Message(e.to_string()))?;
        self.set_setting(IMPORT_DESTINATIONS_KEY, &json)
    }

    pub fn backup_settings(&self) -> KhoResult<BackupSettings> {
        match self.setting(BACKUP_KEY)? {
            Some(json) => {
                serde_json::from_str(&json).map_err(|e| KhoError::Message(format!("Cài đặt sao lưu hỏng: {e}")))
            }
            None => Ok(BackupSettings::default()),
        }
    }

    pub fn set_backup_settings(&self, settings: &BackupSettings) -> KhoResult<()> {
        let json = serde_json::to_string(settings).map_err(|e| KhoError::Message(e.to_string()))?;
        self.set_setting(BACKUP_KEY, &json)
    }

    pub fn wifi_settings(&self) -> KhoResult<WifiSettings> {
        match self.setting(WIFI_KEY)? {
            Some(json) => serde_json::from_str(&json)
                .map_err(|e| KhoError::Message(format!("Cài đặt sao lưu qua Wi-Fi hỏng: {e}"))),
            None => Ok(WifiSettings::default()),
        }
    }

    pub fn set_wifi_settings(&self, settings: &WifiSettings) -> KhoResult<()> {
        let json = serde_json::to_string(settings).map_err(|e| KhoError::Message(e.to_string()))?;
        self.set_setting(WIFI_KEY, &json)
    }

    /// JSON of the last file a phone uploaded, kept so the page can show it after a restart.
    pub fn wifi_last_upload(&self) -> KhoResult<Option<String>> {
        self.setting(WIFI_LAST_UPLOAD_KEY)
    }

    pub fn set_wifi_last_upload(&self, json: &str) -> KhoResult<()> {
        self.set_setting(WIFI_LAST_UPLOAD_KEY, json)
    }
}
