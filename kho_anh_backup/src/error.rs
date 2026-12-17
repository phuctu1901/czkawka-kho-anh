use std::{fmt::Display, io};

/// Everything that can go wrong in this crate.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: io::Error,
    },
    #[error("the recovery code is not a valid age secret key")]
    InvalidRecoveryCode,
    #[error("no backup key is stored yet")]
    KeyMissing,
    #[error("secret store: {0}")]
    SecretStore(String),
    #[error("encryption failed: {0}")]
    Encrypt(String),
    #[error("decryption failed: {0}")]
    Decrypt(String),
    /// No refresh token, or Google rejected it (revoked, expired, 7-day testing limit).
    #[error("not signed in to Google")]
    SignInRequired,
    #[error("Google sign-in failed: {0}")]
    SignIn(String),
    /// Transport failure that survived every retry.
    #[error("network error: {0}")]
    Network(String),
    #[error("Google Drive returned HTTP {status}: {message}")]
    Http {
        status: u16,
        /// `error.errors[0].reason` of the Drive error body, e.g. `rateLimitExceeded`.
        reason: Option<String>,
        message: String,
    },
    #[error("Google Drive storage quota exceeded")]
    QuotaExceeded,
    /// The resumable session URI is gone (older than a week or rejected); start a new session.
    #[error("the upload session expired")]
    SessionExpired,
    #[error("checksum mismatch for {what}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        what: String,
        expected: String,
        actual: String,
    },
    #[error("unexpected response from Google Drive: {0}")]
    Protocol(String),
    #[error("invalid manifest: {0}")]
    Manifest(String),
    #[error("manifest version {found} is newer than this build supports ({supported})")]
    UnsupportedManifestVersion { found: u32, supported: u32 },
    #[error("no backup found on this Google Drive account")]
    NoRemoteBackup,
    #[error("unsafe relative path: {0}")]
    UnsafePath(String),
    #[error("state database: {0}")]
    State(#[from] rusqlite::Error),
    #[error("stopped")]
    Stopped,
}

pub type Result<T> = std::result::Result<T, BackupError>;

impl BackupError {
    /// Wraps an I/O error with what was being done, typically including the path.
    pub fn io(context: impl Display) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::Io {
            context: context.to_string(),
            source,
        }
    }

    /// True when retrying the whole run later cannot help a single file but the condition is global:
    /// the run must end instead of marking every remaining file as failed.
    pub fn is_fatal_for_run(&self) -> bool {
        match self {
            Self::Stopped | Self::SignInRequired | Self::SignIn(_) | Self::QuotaExceeded | Self::Network(_) => true,
            Self::Http { status, reason, .. } => is_retryable_status(*status, reason.as_deref()) || *status == 401,
            _ => false,
        }
    }
}

/// Statuses Google asks clients to retry with exponential backoff.
pub(crate) fn is_retryable_status(status: u16, reason: Option<&str>) -> bool {
    match status {
        408 | 429 | 500 | 502 | 503 | 504 => true,
        403 => matches!(reason, Some("rateLimitExceeded" | "userRateLimitExceeded")),
        _ => false,
    }
}
