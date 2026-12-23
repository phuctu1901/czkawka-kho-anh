//! Where verified uploads go. The HTTP layer streams a file into the sink's staging folder, checks it, and
//! hands it over; [`LibrarySink`] then places it with the same rules as the USB import (`kho_anh_iphone`).

mod fsutil;
mod journal;
mod library;
mod names;

use std::{
    io,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
pub use fsutil::available_bytes;
pub(crate) use fsutil::volume_bytes;
pub use journal::WORK_FOLDER;
pub use library::{KnownContent, LibrarySink, STAGING_FOLDER, UNDATED_FOLDER};
pub(crate) use names::dotted_extension;
pub use names::sanitize_file_name;

use crate::DeviceInfo;

/// A complete upload in the staging folder, size and checksums already verified.
#[derive(Clone, Debug)]
pub struct StagedUpload {
    pub staged_path: PathBuf,
    /// Client file name after [`sanitize_file_name`]: one path component, safe on exFAT.
    pub file_name: String,
    pub size: u64,
    pub sha1: [u8; 20],
    /// Lowercase hex, the hash the library and the import journals use.
    pub blake3: String,
    pub file_created_at: Option<DateTime<Utc>>,
    pub file_modified_at: Option<DateTime<Utc>>,
    pub device: DeviceInfo,
    /// Set for the photo of a Live Photo whose video is already placed.
    pub companion: Option<Companion>,
}

/// The already placed other half of a Live Photo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Companion {
    /// Where it is now, relative to the sink's root, `/` separated.
    pub relative_path: String,
    /// The name the client gave it.
    pub original_name: String,
}

/// Result of [`UploadSink::place`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// Relative to [`UploadSink::root`], `/` separated.
    pub relative_path: String,
    /// The folder already held this exact file under that name; nothing was written.
    pub already_present: bool,
    /// New relative path of the companion when it had to be renamed to keep the stems equal.
    pub companion_moved_to: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SinkError {
    #[error("cannot use {path:?}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("no free name for {0:?}")]
    NoFreeName(String),
    #[error("cannot write the import journal {path:?}: {source}")]
    Journal { path: PathBuf, source: io::Error },
}

impl SinkError {
    pub(crate) fn io(path: &Path, source: io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// Destination of uploads. Calls are serialized by the server: one `place` at a time.
pub trait UploadSink: Send + Sync + 'static {
    /// Root that [`Placed::relative_path`] is relative to.
    fn root(&self) -> &Path;

    /// Folder for uploads in flight, on the destination volume so placing is a rename. The server creates
    /// nothing else there and deletes leftover `*.part` files when it starts.
    fn staging_dir(&self) -> io::Result<PathBuf>;

    /// Bytes still free on the destination volume.
    fn free_bytes(&self) -> io::Result<u64>;

    /// Whether the library already holds this content somewhere (for example from a USB import); such an
    /// upload is acknowledged as stored without writing a file.
    fn has_content(&self, _blake3_hex: &str) -> bool {
        false
    }

    /// [`UploadSink::has_content`] with the byte size of the upload; this is what the server asks.
    fn has_file(&self, blake3_hex: &str, _size: u64) -> bool {
        self.has_content(blake3_hex)
    }

    /// Moves the staged file into place, never replacing anything. On error the staged file is left alone.
    fn place(&self, upload: &StagedUpload) -> Result<Placed, SinkError>;
}
