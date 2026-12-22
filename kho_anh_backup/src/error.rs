use std::{fmt::Display, io, path::PathBuf};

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
    /// The file's size or modification time moved while it was being encrypted.
    #[error("{0:?} changed while it was being read")]
    SourceChanged(PathBuf),
    /// A restore asked for a path the manifest does not list.
    #[error("not in the backup")]
    NotInBackup,
    #[error("state database: {0}")]
    State(#[from] rusqlite::Error),
    #[error("stopped")]
    Stopped,
}

pub type Result<T> = std::result::Result<T, BackupError>;

/// What went wrong, without wording: the app turns it into a message in the user's language. The codes are
/// stored in the state database, so a variant keeps its code for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ErrorKind {
    FileNotFound,
    PermissionDenied,
    DiskFull,
    Io,
    SourceChanged,
    InvalidRecoveryCode,
    KeyMissing,
    SecretStore,
    Encrypt,
    Decrypt,
    SignInRequired,
    SignIn,
    Network,
    Http,
    QuotaExceeded,
    SessionExpired,
    ChecksumMismatch,
    Protocol,
    Manifest,
    UnsupportedManifestVersion,
    NoRemoteBackup,
    UnsafePath,
    NotInBackup,
    State,
    Stopped,
}

impl ErrorKind {
    pub const ALL: [Self; 25] = [
        Self::FileNotFound,
        Self::PermissionDenied,
        Self::DiskFull,
        Self::Io,
        Self::SourceChanged,
        Self::InvalidRecoveryCode,
        Self::KeyMissing,
        Self::SecretStore,
        Self::Encrypt,
        Self::Decrypt,
        Self::SignInRequired,
        Self::SignIn,
        Self::Network,
        Self::Http,
        Self::QuotaExceeded,
        Self::SessionExpired,
        Self::ChecksumMismatch,
        Self::Protocol,
        Self::Manifest,
        Self::UnsupportedManifestVersion,
        Self::NoRemoteBackup,
        Self::UnsafePath,
        Self::NotInBackup,
        Self::State,
        Self::Stopped,
    ];

    pub const fn code(self) -> &'static str {
        match self {
            Self::FileNotFound => "file_not_found",
            Self::PermissionDenied => "permission_denied",
            Self::DiskFull => "disk_full",
            Self::Io => "io",
            Self::SourceChanged => "source_changed",
            Self::InvalidRecoveryCode => "invalid_recovery_code",
            Self::KeyMissing => "key_missing",
            Self::SecretStore => "secret_store",
            Self::Encrypt => "encrypt",
            Self::Decrypt => "decrypt",
            Self::SignInRequired => "sign_in_required",
            Self::SignIn => "sign_in",
            Self::Network => "network",
            Self::Http => "http",
            Self::QuotaExceeded => "quota_exceeded",
            Self::SessionExpired => "session_expired",
            Self::ChecksumMismatch => "checksum_mismatch",
            Self::Protocol => "protocol",
            Self::Manifest => "manifest",
            Self::UnsupportedManifestVersion => "unsupported_manifest_version",
            Self::NoRemoteBackup => "no_remote_backup",
            Self::UnsafePath => "unsafe_path",
            Self::NotInBackup => "not_in_backup",
            Self::State => "state",
            Self::Stopped => "stopped",
        }
    }

    /// The kind stored as `code`; an unknown code (written by a newer build) reads as `Io`.
    pub fn from_code(code: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|kind| kind.code() == code)
            .unwrap_or(Self::Io)
    }
}

/// One file a backup run or a restore could not handle. `message` is English, for logs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileFailure {
    /// Relative library path, as in the manifest.
    pub path: String,
    pub kind: ErrorKind,
    pub message: String,
}

impl FileFailure {
    pub fn new(path: &str, error: &BackupError) -> Self {
        Self {
            path: path.to_owned(),
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

impl BackupError {
    /// Wraps an I/O error with what was being done, typically including the path.
    pub fn io(context: impl Display) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::Io {
            context: context.to_string(),
            source,
        }
    }

    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Io { source, .. } => match source.kind() {
                io::ErrorKind::NotFound => ErrorKind::FileNotFound,
                io::ErrorKind::PermissionDenied => ErrorKind::PermissionDenied,
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => ErrorKind::DiskFull,
                _ => ErrorKind::Io,
            },
            Self::InvalidRecoveryCode => ErrorKind::InvalidRecoveryCode,
            Self::KeyMissing => ErrorKind::KeyMissing,
            Self::SecretStore(_) => ErrorKind::SecretStore,
            Self::Encrypt(_) => ErrorKind::Encrypt,
            Self::Decrypt(_) => ErrorKind::Decrypt,
            Self::SignInRequired => ErrorKind::SignInRequired,
            Self::SignIn(_) => ErrorKind::SignIn,
            Self::Network(_) => ErrorKind::Network,
            Self::Http { .. } => ErrorKind::Http,
            Self::QuotaExceeded => ErrorKind::QuotaExceeded,
            Self::SessionExpired => ErrorKind::SessionExpired,
            Self::ChecksumMismatch { .. } => ErrorKind::ChecksumMismatch,
            Self::Protocol(_) => ErrorKind::Protocol,
            Self::Manifest(_) => ErrorKind::Manifest,
            Self::UnsupportedManifestVersion { .. } => ErrorKind::UnsupportedManifestVersion,
            Self::NoRemoteBackup => ErrorKind::NoRemoteBackup,
            Self::UnsafePath(_) => ErrorKind::UnsafePath,
            Self::SourceChanged(_) => ErrorKind::SourceChanged,
            Self::NotInBackup => ErrorKind::NotInBackup,
            Self::State(_) => ErrorKind::State,
            Self::Stopped => ErrorKind::Stopped,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_have_distinct_stable_codes_and_io_errors_are_told_apart() {
        let codes: std::collections::HashSet<&str> = ErrorKind::ALL.iter().map(|kind| kind.code()).collect();
        assert_eq!(codes.len(), ErrorKind::ALL.len());
        for kind in ErrorKind::ALL {
            assert_eq!(ErrorKind::from_code(kind.code()), kind);
        }
        assert_eq!(ErrorKind::SourceChanged.code(), "source_changed");
        assert_eq!(ErrorKind::from_code("from_the_future"), ErrorKind::Io);

        let io_kind = |kind: io::ErrorKind| BackupError::io("read \"a.jpg\"")(io::Error::from(kind)).kind();
        assert_eq!(io_kind(io::ErrorKind::NotFound), ErrorKind::FileNotFound);
        assert_eq!(io_kind(io::ErrorKind::PermissionDenied), ErrorKind::PermissionDenied);
        assert_eq!(io_kind(io::ErrorKind::StorageFull), ErrorKind::DiskFull);
        assert_eq!(io_kind(io::ErrorKind::TimedOut), ErrorKind::Io);

        let failure = FileFailure::new("2024/a.jpg", &BackupError::SourceChanged("/library/2024/a.jpg".into()));
        assert_eq!(
            (failure.path.as_str(), failure.kind),
            ("2024/a.jpg", ErrorKind::SourceChanged)
        );
        assert!(failure.message.contains("changed while it was being read"));
    }
}
