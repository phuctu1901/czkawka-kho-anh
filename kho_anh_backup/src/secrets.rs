//! Where secrets live: the macOS Keychain in the app, memory in tests.

use std::{collections::HashMap, sync::Mutex};

use crate::error::{BackupError, Result};

/// Keychain service of the Kho Anh app.
pub const DEFAULT_KEYCHAIN_SERVICE: &str = "vn.khoanh.app";
/// Account holding the age identity (the recovery code).
pub const ACCOUNT_BACKUP_KEY: &str = "backup-identity";
/// Account holding the Google OAuth refresh token.
pub const ACCOUNT_REFRESH_TOKEN: &str = "google-refresh-token";
/// Account for the OAuth client secret; the app stores it, this crate only reserves the name.
pub const ACCOUNT_CLIENT_SECRET: &str = "google-client-secret";

/// Named secrets. Implementations must never log values.
pub trait SecretStore: Send + Sync {
    fn get(&self, account: &str) -> Result<Option<String>>;
    fn set(&self, account: &str, secret: &str) -> Result<()>;
    /// Deleting a missing secret is not an error.
    fn delete(&self, account: &str) -> Result<()>;
}

/// Volatile store for tests and examples.
#[derive(Default)]
pub struct MemorySecretStore {
    secrets: Mutex<HashMap<String, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.secrets.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, account: &str) -> Result<Option<String>> {
        Ok(self.lock().get(account).cloned())
    }

    fn set(&self, account: &str, secret: &str) -> Result<()> {
        self.lock().insert(account.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<()> {
        self.lock().remove(account);
        Ok(())
    }
}

/// Generic passwords in the login Keychain under one service name.
#[cfg(target_os = "macos")]
pub struct KeychainStore {
    service: String,
}

#[cfg(target_os = "macos")]
impl KeychainStore {
    /// Tests must pass their own service so the app's real items are never touched.
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
}

#[cfg(target_os = "macos")]
impl Default for KeychainStore {
    fn default() -> Self {
        Self::new(DEFAULT_KEYCHAIN_SERVICE)
    }
}

#[cfg(target_os = "macos")]
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

#[cfg(target_os = "macos")]
fn keychain_error(action: &str, account: &str, error: security_framework::base::Error) -> BackupError {
    BackupError::SecretStore(format!("{action} Keychain item {account:?}: {error}"))
}

#[cfg(target_os = "macos")]
impl SecretStore for KeychainStore {
    fn get(&self, account: &str) -> Result<Option<String>> {
        match security_framework::passwords::get_generic_password(&self.service, account) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| BackupError::SecretStore(format!("Keychain item {account:?} is not UTF-8"))),
            Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(keychain_error("read", account, error)),
        }
    }

    fn set(&self, account: &str, secret: &str) -> Result<()> {
        security_framework::passwords::set_generic_password(&self.service, account, secret.as_bytes())
            .map_err(|error| keychain_error("write", account, error))
    }

    fn delete(&self, account: &str) -> Result<()> {
        match security_framework::passwords::delete_generic_password(&self.service, account) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error("delete", account, error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trip() {
        let store = MemorySecretStore::new();
        assert_eq!(store.get("a").unwrap(), None);
        store.set("a", "one").unwrap();
        store.set("a", "two").unwrap();
        assert_eq!(store.get("a").unwrap().as_deref(), Some("two"));
        store.delete("a").unwrap();
        store.delete("a").unwrap();
        assert_eq!(store.get("a").unwrap(), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "writes a throwaway item to the login Keychain; run by hand"]
    fn keychain_store_round_trip_with_test_service() {
        let store = KeychainStore::new(format!("vn.khoanh.app.test-{}", std::process::id()));
        assert_eq!(store.get("probe").unwrap(), None);
        store.set("probe", "one").unwrap();
        store.set("probe", "two").unwrap();
        assert_eq!(store.get("probe").unwrap().as_deref(), Some("two"));
        store.delete("probe").unwrap();
        assert_eq!(store.get("probe").unwrap(), None);
        store.delete("probe").unwrap();
    }
}
