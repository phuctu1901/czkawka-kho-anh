//! Client-side encrypted backup of the Kho Anh library to Google Drive, and restore.
//!
//! Every file becomes one standard age v1 file encrypted to an X25519 key that never leaves the
//! Mac (Keychain) except as the recovery code the owner writes down. Drive sees opaque names and
//! ciphertext only. See `docs/ARCHITECTURE.md` for the design and `docs/GOOGLE_SETUP.md` for the
//! Google Cloud steps.
//!
//! Typical wiring:
//!
//! ```no_run
//! use std::sync::{Arc, atomic::AtomicBool};
//!
//! use kho_anh_backup::{
//!     Authenticator, BackupEngine, BackupKey, BackupOptions, DriveClient, Endpoints, KeychainStore, OAuthClient,
//! };
//!
//! # fn main() -> kho_anh_backup::Result<()> {
//! let secrets = Arc::new(KeychainStore::default());
//! let key = BackupKey::load(secrets.as_ref())?;
//! let client = OAuthClient { client_id: "...".into(), client_secret: "...".into() };
//! let auth = Arc::new(Authenticator::new(client, Endpoints::google(), secrets));
//! let drive = Arc::new(DriveClient::new(auth));
//! let engine = BackupEngine::new(key, drive, "state.sqlite".as_ref(), BackupOptions::new("cache"))?;
//! let summary = engine.run(&[], &|progress| log::info!("{progress:?}"), &AtomicBool::new(false))?;
//! # let _ = summary;
//! # Ok(())
//! # }
//! ```

mod backup;
mod crypto;
mod drive;
mod error;
mod keys;
mod manifest;
mod progress;
mod remote;
mod restore;
mod secrets;
mod state;
mod throttle;

pub use backup::{BackupEngine, BackupHooks, BackupOptions, BackupProgressFn, BackupSummary, snapshot_sqlite};
pub use crypto::{DecryptOutcome, EncryptOutcome, decrypt_stream, encrypt_stream};
pub use drive::{
    Account, Authenticator, DriveClient, DriveFile, Endpoints, OAuthClient, PendingSignIn, RetryPolicy,
    SCOPE_DRIVE_FILE, UploadEvent, UploadRequest, UploadStatus,
};
pub use error::{BackupError, ErrorKind, FileFailure, Result};
pub use keys::{BackupKey, ObjectId};
pub use manifest::{DbSnapshot, MANIFEST_VERSION, Manifest, ManifestFile, ManifestObject};
pub use progress::{BackupProgress, BackupStage, RestoreProgress};
pub use remote::DEFAULT_FOLDER_NAME;
pub use restore::{RestoreEngine, RestoreOptions, RestoreProgressFn, RestoreSelection, RestoreSummary};
#[cfg(target_os = "macos")]
pub use secrets::KeychainStore;
pub use secrets::{
    ACCOUNT_BACKUP_KEY, ACCOUNT_CLIENT_SECRET, ACCOUNT_REFRESH_TOKEN, DEFAULT_KEYCHAIN_SERVICE, MemorySecretStore,
    SecretStore,
};
pub use state::{
    FileRecord, FileState, FileStatus, ObjectRecord, Plan, SourceFile, StateCounts, StateStore, UploadSession,
};
pub use throttle::Throttle;
