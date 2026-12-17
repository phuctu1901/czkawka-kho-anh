use kho_anh_iphone::LibraryIndex;

use crate::{db::Db, error::KhoResult};

/// The importer's "is this already in the library" questions, answered from the app database.
///
/// Name + size and capture time + size cover every indexed file. The content hash is known only for files the
/// app imported itself (hashing a whole library on an external drive would take hours), so `has_hash` catches a
/// phone file that an earlier import placed under another name, date or library root.
pub struct DbLibraryIndex<'a> {
    db: &'a Db,
}

impl<'a> DbLibraryIndex<'a> {
    pub const fn new(db: &'a Db) -> Self {
        Self { db }
    }
}

/// A failed lookup counts as "not in the library": the file is downloaded and decided by the later checks.
fn found(lookup: KhoResult<bool>) -> bool {
    lookup.unwrap_or_else(|e| {
        log::warn!("Library lookup for the import failed: {e}");
        false
    })
}

impl LibraryIndex for DbLibraryIndex<'_> {
    fn has_name_size(&self, lowercase_name: &str, size: u64) -> bool {
        found(self.db.has_name_size(lowercase_name, size))
    }

    fn has_date_size(&self, taken_at: &str, size: u64) -> bool {
        found(self.db.has_date_size(taken_at, size))
    }

    fn has_hash(&self, blake3_hex: &str) -> bool {
        found(self.db.has_blake3(blake3_hex))
    }
}
