//! What the library already holds, as far as the importer needs to know.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use crate::PhoneError;

/// Lookups the caller answers from its own index. A hit on either of the first two means the item is not
/// downloaded at all; `has_hash` is asked after the download, with certainty.
pub trait LibraryIndex: Sync {
    /// `lowercase_name` is the file name with extension, lowercased.
    fn has_name_size(&self, lowercase_name: &str, size: u64) -> bool;
    /// `taken_at` is local wall-clock time formatted as [`TAKEN_AT_FORMAT`](crate::TAKEN_AT_FORMAT).
    fn has_date_size(&self, taken_at: &str, size: u64) -> bool;
    /// `blake3_hex` is the lowercase hex BLAKE3 of the whole file.
    fn has_hash(&self, blake3_hex: &str) -> bool;
}

/// A [`LibraryIndex`] held in memory, filled by the caller from its database or from a folder.
#[derive(Clone, Debug, Default)]
pub struct MemoryLibraryIndex {
    names: HashSet<(String, u64)>,
    dates: HashSet<(String, u64)>,
    hashes: HashSet<String>,
}

impl MemoryLibraryIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: &str, size: u64, taken_at: Option<&str>, blake3_hex: Option<&str>) {
        self.names.insert((name.to_lowercase(), size));
        if let Some(taken_at) = taken_at {
            self.dates.insert((taken_at.to_string(), size));
        }
        if let Some(hash) = blake3_hex {
            self.hashes.insert(hash.to_ascii_lowercase());
        }
    }

    /// Names and sizes of every file below `root`, hidden entries skipped. Slow on big exFAT libraries; the app
    /// should answer from its database instead.
    pub fn from_folder(root: &Path) -> Result<Self, PhoneError> {
        let mut index = Self::new();
        let mut pending: Vec<PathBuf> = vec![root.to_path_buf()];
        while let Some(folder) = pending.pop() {
            for entry in fs::read_dir(&folder).map_err(|e| PhoneError::io(&folder, e))? {
                let entry = entry.map_err(|e| PhoneError::io(&folder, e))?;
                let name = entry.file_name();
                let Some(name) = name.to_str().filter(|name| !name.starts_with('.')) else {
                    continue;
                };
                let metadata = entry.metadata().map_err(|e| PhoneError::io(entry.path(), e))?;
                if metadata.is_dir() {
                    pending.push(entry.path());
                } else if metadata.is_file() {
                    index.add(name, metadata.len(), None, None);
                }
            }
        }
        Ok(index)
    }
}

impl LibraryIndex for MemoryLibraryIndex {
    fn has_name_size(&self, lowercase_name: &str, size: u64) -> bool {
        self.names.contains(&(lowercase_name.to_string(), size))
    }

    fn has_date_size(&self, taken_at: &str, size: u64) -> bool {
        self.dates.contains(&(taken_at.to_string(), size))
    }

    fn has_hash(&self, blake3_hex: &str) -> bool {
        self.hashes.contains(blake3_hex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_index_answers_all_three_lookups() {
        let mut index = MemoryLibraryIndex::new();
        index.add("IMG_0001.HEIC", 10, Some("2024-03-05T10:00:00"), Some("ABCD"));
        assert!(index.has_name_size("img_0001.heic", 10));
        assert!(!index.has_name_size("img_0001.heic", 11));
        assert!(index.has_date_size("2024-03-05T10:00:00", 10));
        assert!(!index.has_date_size("2024-03-05T10:00:01", 10));
        assert!(index.has_hash("abcd"));
    }

    #[test]
    fn folder_index_skips_hidden_entries() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("2024/03")).unwrap();
        fs::create_dir_all(root.path().join(".kho-anh-import")).unwrap();
        fs::write(root.path().join("2024/03/IMG_0001.HEIC"), b"12345").unwrap();
        fs::write(root.path().join(".kho-anh-import/IMG_0002.HEIC"), b"12345").unwrap();
        let index = MemoryLibraryIndex::from_folder(root.path()).unwrap();
        assert!(index.has_name_size("img_0001.heic", 5));
        assert!(!index.has_name_size("img_0002.heic", 5));
    }
}
