//! The server's view of the library: where uploads go, what the library already holds, and when it must not
//! be written to.

use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::Weak,
};

use kho_anh_server::{KnownContent, LibrarySink, Placed, SinkError, StagedUpload, UploadSink};

use crate::library::Library;

/// Files of the upload's exact size that are hashed to answer "is this already here"; more than a couple
/// only happens with generated files.
const MAX_HASHED_CANDIDATES: usize = 8;

/// "Is this content in the library", answered from the app database.
///
/// The index knows the content hash of files the app placed itself. For the rest it hashes the files of the
/// upload's exact byte size (for photos that is the same file or nothing) and remembers the result.
pub(super) struct DbKnownContent {
    pub(super) library: Weak<Library>,
}

fn hash_file(path: &str) -> io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    io::copy(&mut File::open(path)?, &mut hasher)?;
    Ok(hasher.finalize().to_hex().to_string())
}

impl KnownContent for DbKnownContent {
    fn has_blake3(&self, blake3_hex: &str) -> bool {
        let Some(library) = self.library.upgrade() else {
            return false;
        };
        library.db.has_blake3(blake3_hex).unwrap_or_else(|e| {
            log::warn!("Library lookup for an upload failed: {e}");
            false
        })
    }

    fn has_file(&self, blake3_hex: &str, size: u64) -> bool {
        if self.has_blake3(blake3_hex) {
            return true;
        }
        let Some(library) = self.library.upgrade() else {
            return false;
        };
        let candidates = library
            .db
            .unhashed_paths_of_size(size, MAX_HASHED_CANDIDATES)
            .unwrap_or_default();
        let hashes: Vec<(String, String)> = candidates
            .into_iter()
            .filter_map(|path| {
                let hash = hash_file(&path).ok()?;
                Some((path, hash))
            })
            .collect();
        if let Err(e) = library.db.set_blake3(&hashes) {
            log::warn!("Cannot remember content hashes: {e}");
        }
        hashes.iter().any(|(_, hash)| hash == blake3_hex)
    }
}

/// [`LibrarySink`] that refuses uploads while the organizer moves library files; the phone gets "not
/// available" and tries again at its next run.
pub(super) struct AppSink {
    pub(super) inner: LibrarySink,
    pub(super) library: Weak<Library>,
}

impl AppSink {
    fn gate(&self) -> io::Result<()> {
        if self
            .library
            .upgrade()
            .is_some_and(|library| library.cleanup.organizing())
        {
            return Err(io::Error::new(
                io::ErrorKind::ResourceBusy,
                "the library folders are being organized",
            ));
        }
        Ok(())
    }
}

impl UploadSink for AppSink {
    fn root(&self) -> &Path {
        self.inner.root()
    }

    fn staging_dir(&self) -> io::Result<PathBuf> {
        self.gate()?;
        self.inner.staging_dir()
    }

    fn free_bytes(&self) -> io::Result<u64> {
        self.gate()?;
        self.inner.free_bytes()
    }

    fn has_content(&self, blake3_hex: &str) -> bool {
        self.inner.has_content(blake3_hex)
    }

    fn has_file(&self, blake3_hex: &str, size: u64) -> bool {
        self.inner.has_file(blake3_hex, size)
    }

    fn place(&self, upload: &StagedUpload) -> Result<Placed, SinkError> {
        self.gate().map_err(|source| SinkError::Io {
            path: self.inner.root().to_path_buf(),
            source,
        })?;
        self.inner.place(upload)
    }
}
