use std::path::PathBuf;

/// Every failure the crate can report.
#[derive(Debug, thiserror::Error)]
pub enum MlError {
    #[error("I/O error on {path:?}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("download of {url} failed: {message}")]
    Download { url: String, message: String },
    #[error("{path:?} has {actual} bytes, expected {expected}")]
    SizeMismatch { path: PathBuf, expected: u64, actual: u64 },
    #[error("{path:?} has SHA-256 {actual}, expected {expected}")]
    HashMismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },
    #[error("download cancelled")]
    Cancelled,
    #[error("model file {0:?} is missing, download the models first")]
    MissingModel(PathBuf),
    #[error("invalid model config {path:?}: {message}")]
    Config { path: PathBuf, message: String },
    #[error("tokenizer error: {0}")]
    Tokenizer(String),
    #[error("ONNX Runtime error: {0}")]
    Runtime(String),
    #[error("invalid image: {0}")]
    InvalidImage(String),
}

impl MlError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

impl<T> From<ort::Error<T>> for MlError {
    fn from(error: ort::Error<T>) -> Self {
        Self::Runtime(error.to_string())
    }
}
