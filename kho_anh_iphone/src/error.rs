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
}

impl PhoneError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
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
