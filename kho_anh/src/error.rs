use std::path::PathBuf;

/// Errors reach the UI through their `Display` text, so user-facing ones are in Vietnamese.
#[derive(Debug, thiserror::Error)]
pub enum KhoError {
    #[error("Lỗi cơ sở dữ liệu: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("Lỗi đọc/ghi \"{}\": {source}", path.display())]
    Io { path: PathBuf, source: std::io::Error },
    #[error("Không tìm thấy {0}")]
    NotFound(String),
    #[error("{0}")]
    Message(String),
}

impl KhoError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

pub type KhoResult<T> = Result<T, KhoError>;
