//! Exact duplicates: files of equal size are hashed with BLAKE3 (kept in `assets.blake3`, so a later run only
//! reads new files) and grouped by content.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use czkawka_core::{
    common::model::HashType,
    tools::duplicate::{DuplicateEntry, hash_calculation},
};

use super::{Reachable, types::CleanupTool};
use crate::{
    db::{HashCandidate, NewGroup},
    error::KhoResult,
    library::Library,
};

const READ_BUFFER: usize = 1024 * 1024;
/// Hashes written per transaction, so a stopped run keeps what it read.
const STORE_BATCH: usize = 100;

thread_local! {
    static BUFFER: RefCell<Vec<u8>> = RefCell::new(vec![0; READ_BUFFER]);
}

/// Files that share their size with at least one other file.
fn size_collisions<'a>(files: &[&'a HashCandidate]) -> Vec<&'a HashCandidate> {
    let mut by_size: HashMap<u64, Vec<&HashCandidate>> = HashMap::new();
    for file in files {
        by_size.entry(file.size).or_default().push(file);
    }
    let mut colliding: Vec<&HashCandidate> = by_size
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect();
    colliding.sort_unstable_by_key(|file| file.id);
    colliding
}

fn group_by_content(files: &[&HashCandidate], hashes: &HashMap<i64, String>) -> Vec<NewGroup> {
    let mut by_content: HashMap<(u64, &str), Vec<i64>> = HashMap::new();
    for file in files {
        if let Some(hash) = file
            .blake3
            .as_deref()
            .or_else(|| hashes.get(&file.id).map(String::as_str))
        {
            by_content.entry((file.size, hash)).or_default().push(file.id);
        }
    }
    let mut groups: Vec<NewGroup> = by_content
        .into_iter()
        .filter(|(_, ids)| ids.len() > 1)
        .map(|((size, _), ids)| NewGroup {
            size: i64::try_from(size).unwrap_or(i64::MAX),
            members: ids.into_iter().map(|id| (id, 0)).collect(),
        })
        .collect();
    groups.sort_unstable_by_key(|group| group.members.first().map(|(id, _)| *id));
    groups
}

impl Library {
    pub(super) fn run_duplicates(&self) -> KhoResult<()> {
        let reachable = Reachable::new(&self.db)?;
        let candidates = self.db.hash_candidates()?;
        let (online, offline): (Vec<&HashCandidate>, Vec<&HashCandidate>) = candidates
            .iter()
            .partition(|file| reachable.online(&file.path, file.offline));
        self.cleanup
            .update(|status| status.skipped_offline = offline.len() as u64, false);
        let colliding = size_collisions(&online);
        let to_hash: Vec<&HashCandidate> = colliding.iter().filter(|file| file.blake3.is_none()).copied().collect();
        log::info!(
            "Duplicates: {} files share a size, {} of them to hash, {} offline",
            colliding.len(),
            to_hash.len(),
            offline.len()
        );
        let hashes = self.hash_files(&to_hash);
        if self.cleanup.stopping() {
            return Ok(());
        }
        self.cleanup.stage("grouping", 0, 0);
        let groups = group_by_content(&colliding, &hashes);
        log::info!("Duplicates: {} groups", groups.len());
        self.db.replace_cleanup_groups(CleanupTool::Duplicates, &groups)
    }

    /// BLAKE3 of every file, stored as it goes. A file that cannot be read is left out.
    fn hash_files(&self, files: &[&HashCandidate]) -> HashMap<i64, String> {
        let total_bytes = files.iter().map(|file| file.size).sum();
        self.cleanup.stage("hashing", files.len() as u64, total_bytes);
        let done = AtomicU64::new(0);
        let read_bytes = Arc::new(AtomicU64::new(0));
        let unstored: Mutex<Vec<(i64, String)>> = Mutex::new(Vec::new());
        let all: Mutex<HashMap<i64, String>> = Mutex::new(HashMap::with_capacity(files.len()));
        let store = |force: bool| {
            let batch = {
                let mut unstored = unstored.lock().unwrap_or_else(PoisonError::into_inner);
                if unstored.len() < STORE_BATCH && !force {
                    return;
                }
                std::mem::take(&mut *unstored)
            };
            if let Err(e) = self.db.set_blake3_of_ids(&batch) {
                self.cleanup.add_error(format!("Không lưu được mã băm: {e}"));
            }
        };
        self.cleanup_for_each(files, |file| {
            let entry = DuplicateEntry {
                path: PathBuf::from(&file.path),
                size: file.size,
                ..DuplicateEntry::default()
            };
            let hashed = BUFFER.with_borrow_mut(|buffer| {
                hash_calculation(buffer, &entry, HashType::Blake3, &read_bytes, &self.cleanup.stop)
            });
            match hashed {
                Ok(Some(hash)) => {
                    unstored
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((file.id, hash.clone()));
                    all.lock().unwrap_or_else(PoisonError::into_inner).insert(file.id, hash);
                    store(false);
                }
                Ok(None) => {}
                // The drive went away after the scan: the same as an offline file.
                Err(_) if !Path::new(&file.path).exists() => {
                    self.cleanup.update(|status| status.skipped_offline += 1, false);
                }
                Err(e) => self.cleanup.add_error(e),
            }
            let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
            self.cleanup.progress(finished, read_bytes.load(Ordering::Relaxed));
        });
        store(true);
        all.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}
