use std::path::PathBuf;

/// Every failure the crate can report.
#[derive(Debug, thiserror::Error)]
pub enum PhoneError {
    #[error("importing from an iPhone is only supported on macOS")]
    Unsupported,
    #[error("the device browser is already running in this process")]
    AlreadyRunning,
    #[error("this call waits for the main thread and must not be made on it")]
    CalledOnMainThread,
    #[error("device {0:?} is not connected")]
    DeviceNotFound(String),
    #[error("the device is locked or has not trusted this computer")]
    Locked,
    #[error("device session failed: {0}")]
    Session(String),
    #[error("the device did not answer within {0} s")]
    Timeout(u64),
    #[error("{0:?} is no longer on the device")]
    ItemNotFound(String),
    #[error("download of {name:?} failed: {message}")]
    Download { name: String, message: String },
    #[error("download of {name:?} is incomplete: the device reports {expected} bytes, {received} were received")]
    SizeMismatch { name: String, expected: u64, received: u64 },
    #[error("the copy of {name:?} on the destination differs from the download")]
    CopyMismatch { name: String },
    #[error("cancelled")]
    Cancelled,
    #[error("not enough free space in {destination:?}: {needed} bytes needed, {free} free")]
    InsufficientSpace {
        destination: PathBuf,
        needed: u64,
        free: u64,
    },
    #[error("I/O error on {path:?}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid import journal {path:?}: {message}")]
    Journal { path: PathBuf, message: String },
    #[error("import {0} has no journal, or it was already undone")]
    ImportNotFound(u64),
    #[error("cannot create folder {path:?}: {source}")]
    CreateFolder {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("no free name left in {0:?}")]
    NoFreeName(PathBuf),
    #[error("cannot move the file to {target:?}: {source}")]
    Place {
        target: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{0:?} was changed after the import, left in place")]
    ChangedAfterImport(PathBuf),
    #[error("cannot remove {path:?}: {source}")]
    Remove {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// What went wrong, without wording: the app turns it into a message in the user's language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FailureKind {
    Unsupported,
    AlreadyRunning,
    CalledOnMainThread,
    DeviceNotFound,
    Locked,
    Session,
    Timeout,
    ItemNotFound,
    Download,
    SizeMismatch,
    CopyMismatch,
    Cancelled,
    InsufficientSpace,
    /// A file or folder that should be there is not.
    FileNotFound,
    PermissionDenied,
    DiskFull,
    /// Any other I/O error.
    Io,
    Journal,
    ImportNotFound,
    CreateFolder,
    NoFreeName,
    Place,
    ChangedAfterImport,
    Remove,
}

impl FailureKind {
    pub const ALL: [Self; 24] = [
        Self::Unsupported,
        Self::AlreadyRunning,
        Self::CalledOnMainThread,
        Self::DeviceNotFound,
        Self::Locked,
        Self::Session,
        Self::Timeout,
        Self::ItemNotFound,
        Self::Download,
        Self::SizeMismatch,
        Self::CopyMismatch,
        Self::Cancelled,
        Self::InsufficientSpace,
        Self::FileNotFound,
        Self::PermissionDenied,
        Self::DiskFull,
        Self::Io,
        Self::Journal,
        Self::ImportNotFound,
        Self::CreateFolder,
        Self::NoFreeName,
        Self::Place,
        Self::ChangedAfterImport,
        Self::Remove,
    ];

    fn of_io(error: &std::io::Error, otherwise: Self) -> Self {
        match error.kind() {
            std::io::ErrorKind::NotFound => Self::FileNotFound,
            std::io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => Self::DiskFull,
            _ => otherwise,
        }
    }
}

/// One file, or the run when `file` is `None`, that failed. `Display` and the serialized form are the English
/// text for logs; `kind` and `file` are for the app to word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    /// Name of the file concerned, without folders.
    pub file: Option<String>,
    message: String,
}

impl Failure {
    pub fn new(file: Option<&str>, error: &PhoneError) -> Self {
        Self {
            kind: error.kind(),
            file: file.map(str::to_string),
            message: match file {
                Some(file) => format!("{file}: {error}"),
                None => error.to_string(),
            },
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl serde::Serialize for Failure {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.message)
    }
}

impl PhoneError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    pub fn kind(&self) -> FailureKind {
        match self {
            Self::Unsupported => FailureKind::Unsupported,
            Self::AlreadyRunning => FailureKind::AlreadyRunning,
            Self::CalledOnMainThread => FailureKind::CalledOnMainThread,
            Self::DeviceNotFound(_) => FailureKind::DeviceNotFound,
            Self::Locked => FailureKind::Locked,
            Self::Session(_) => FailureKind::Session,
            Self::Timeout(_) => FailureKind::Timeout,
            Self::ItemNotFound(_) => FailureKind::ItemNotFound,
            Self::Download { .. } => FailureKind::Download,
            Self::SizeMismatch { .. } => FailureKind::SizeMismatch,
            Self::CopyMismatch { .. } => FailureKind::CopyMismatch,
            Self::Cancelled => FailureKind::Cancelled,
            Self::InsufficientSpace { .. } => FailureKind::InsufficientSpace,
            Self::Io { source, .. } => FailureKind::of_io(source, FailureKind::Io),
            Self::Journal { .. } => FailureKind::Journal,
            Self::ImportNotFound(_) => FailureKind::ImportNotFound,
            Self::CreateFolder { source, .. } => FailureKind::of_io(source, FailureKind::CreateFolder),
            Self::NoFreeName(_) => FailureKind::NoFreeName,
            Self::Place { source, .. } => FailureKind::of_io(source, FailureKind::Place),
            Self::ChangedAfterImport(_) => FailureKind::ChangedAfterImport,
            Self::Remove { source, .. } => FailureKind::of_io(source, FailureKind::Remove),
        }
    }

    /// The device is gone or unusable, so trying the remaining items is pointless.
    pub(crate) fn ends_run(&self) -> bool {
        matches!(
            self,
            Self::DeviceNotFound(_) | Self::Locked | Self::Session(_) | Self::ItemNotFound(_)
        )
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn failures_keep_the_english_text_and_carry_kind_and_file() {
        let denied = PhoneError::Place {
            target: PathBuf::from("/library/2024/05/IMG_1.HEIC"),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        };
        let failure = Failure::new(Some("IMG_1.HEIC"), &denied);
        assert_eq!(failure.kind, FailureKind::PermissionDenied);
        assert_eq!(failure.file.as_deref(), Some("IMG_1.HEIC"));
        assert!(failure.to_string().starts_with("IMG_1.HEIC: cannot move the file to"));
        assert_eq!(
            serde_json::to_value(&failure).unwrap(),
            serde_json::Value::String(failure.to_string())
        );

        let run = Failure::new(None, &PhoneError::Locked);
        assert_eq!((run.kind, run.file.clone()), (FailureKind::Locked, None));
        assert_eq!(run.to_string(), PhoneError::Locked.to_string());

        let other = io::Error::other("odd");
        assert_eq!(PhoneError::io("/x", other).kind(), FailureKind::Io);
        let full = io::Error::from(io::ErrorKind::StorageFull);
        assert_eq!(PhoneError::io("/x", full).kind(), FailureKind::DiskFull);
        let missing = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(
            PhoneError::Remove {
                path: "/x".into(),
                source: missing
            }
            .kind(),
            FailureKind::FileNotFound
        );
    }
}
