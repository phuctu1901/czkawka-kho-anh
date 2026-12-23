//! Brings the index in line with the disk, for a whole root or for just the paths a watcher reported. Files are
//! compared by size and modification time, never by content; a file that only moved keeps its row.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::AtomicU64,
};

use super::{Found, Progress, found_file, is_hidden, read_and_store, store, store::Existing, walk_dir};
use crate::{db::Db, error::KhoResult};

/// What a reconciliation did to the index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Ids of rows made for new files.
    pub added: Vec<i64>,
    /// Ids of rows whose file has new content or a new path.
    pub changed: Vec<i64>,
    pub removed: Vec<i64>,
    /// `(old path, new path)` of files that only moved.
    pub moves: Vec<(String, String)>,
    /// Paths whose metadata was read again; their thumbnails are stale.
    pub stored: Vec<String>,
    pub unchanged: usize,
    pub offline: usize,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// What was found on disk for the rows being reconciled.
#[derive(Default)]
pub(super) struct Disk {
    pub found: Vec<Found>,
    /// Folders and files that could not be read; rows inside go offline instead of being dropped.
    pub unreadable: Vec<PathBuf>,
}

/// True when `path` is inside `root` and no folder or file name on the way is hidden (which covers the app's
/// own work folders: `.kho-anh-import`, `.photo-organizer`, `.kho-anh-restore`).
pub fn is_visible(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root)
        .is_ok_and(|inside| inside.components().all(|part| !is_hidden(part.as_os_str())))
}

/// Pairs rows whose file is gone with new files of the same size and modification time: the same file under
/// another name or folder. The file name decides between several candidates; without a matching name the pair
/// must be the only possible one. Returns `(index in gone, index in fresh)`.
pub fn match_moves(gone: &[(&str, Existing)], fresh: &[&Found]) -> Vec<(usize, usize)> {
    let mut by_stat: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (index, file) in fresh.iter().enumerate() {
        if file.size > 0 {
            by_stat.entry((file.size, file.mtime)).or_default().push(index);
        }
    }
    let mut gone_per_stat: HashMap<(i64, i64), usize> = HashMap::new();
    for (_, old) in gone {
        *gone_per_stat.entry((old.size, old.mtime)).or_default() += 1;
    }
    let mut used = HashSet::new();
    let mut moves = Vec::new();
    for (index, (path, old)) in gone.iter().enumerate() {
        let key = (old.size, old.mtime);
        let Some(candidates) = by_stat.get(&key) else { continue };
        let free: Vec<usize> = candidates.iter().copied().filter(|c| !used.contains(c)).collect();
        let name = Path::new(path).file_name().and_then(|name| name.to_str());
        let same_name = free
            .iter()
            .copied()
            .find(|c| fresh.get(*c).is_some_and(|file| Some(file.file_name.as_str()) == name));
        let only = (candidates.len() == 1 && gone_per_stat.get(&key) == Some(&1))
            .then(|| free.first().copied())
            .flatten();
        if let Some(target) = same_name.or(only) {
            used.insert(target);
            moves.push((index, target));
        }
    }
    moves
}

/// Applies what is on disk to `existing`, the rows that `disk.found` should account for.
pub(super) fn apply(
    db: &Db,
    root: &Path,
    disk: &Disk,
    existing: &HashMap<String, Existing>,
    progress: &Progress<'_>,
) -> KhoResult<Changes> {
    let mut changes = Changes::default();
    let seen: HashSet<&str> = disk.found.iter().map(|file| file.path.as_str()).collect();
    let mut gone: Vec<(&str, Existing)> = Vec::new();
    let mut went_offline = Vec::new();
    for (path, old) in existing {
        if seen.contains(path.as_str()) {
            continue;
        }
        if disk.unreadable.iter().any(|dir| Path::new(path).starts_with(dir)) {
            went_offline.push(old.id);
        } else {
            gone.push((path.as_str(), *old));
        }
    }
    gone.sort_unstable_by(|a, b| a.0.cmp(b.0));
    let fresh: Vec<&Found> = disk
        .found
        .iter()
        .filter(|file| !existing.contains_key(&file.path))
        .collect();
    let moves = match_moves(&gone, &fresh);
    let root_text = root.to_string_lossy();
    let mut moved_from = HashSet::new();
    let mut moved_to = HashSet::new();
    for (from, to) in &moves {
        let (Some((old_path, old)), Some(new)) = (gone.get(*from).copied(), fresh.get(*to)) else {
            continue;
        };
        let new_path = new.path.as_str();
        if db.move_asset(old_path, new_path, &root_text)?.is_some() {
            moved_from.insert(*from);
            moved_to.insert(*to);
            changes.changed.push(old.id);
            changes.moves.push((old_path.to_string(), new_path.to_string()));
            if old.offline {
                store::set_offline(db, &[old.id], false)?;
            }
        }
    }
    changes.removed = gone
        .iter()
        .enumerate()
        .filter(|(index, _)| !moved_from.contains(index))
        .map(|(_, (_, old))| old.id)
        .collect();
    store::set_offline(db, &went_offline, true)?;
    store::delete(db, &changes.removed)?;
    changes.offline = went_offline.len();

    let mut back_online = Vec::new();
    let mut to_read: Vec<&Found> = Vec::new();
    for file in &disk.found {
        match existing.get(&file.path) {
            Some(old) if old.size == file.size && old.mtime == file.mtime => {
                changes.unchanged += 1;
                if old.offline {
                    back_online.push(old.id);
                }
            }
            Some(old) => {
                changes.changed.push(old.id);
                to_read.push(file);
            }
            None => {}
        }
    }
    let added: Vec<&Found> = fresh
        .iter()
        .enumerate()
        .filter(|(index, _)| !moved_to.contains(index))
        .map(|(_, file)| *file)
        .collect();
    to_read.extend(&added);
    store::set_offline(db, &back_online, false)?;
    read_and_store(db, root, &to_read, existing, progress)?;
    let added_paths: Vec<&str> = added.iter().map(|file| file.path.as_str()).collect();
    changes.added = store::existing_for(db, &added_paths)?
        .values()
        .map(|row| row.id)
        .collect();
    changes.added.sort_unstable();
    changes.stored = to_read.iter().map(|file| file.path.clone()).collect();
    Ok(changes)
}

/// Compares exactly `files` and everything under `dirs` (all inside `root`) with the index and stores the
/// difference. Nothing is dropped when `root` cannot be reached: an unplugged drive loses no rows.
pub fn reconcile(
    db: &Db,
    root: &Path,
    files: &[PathBuf],
    dirs: &[PathBuf],
    progress: &Progress<'_>,
) -> KhoResult<Changes> {
    if !root.is_dir() {
        return Ok(Changes::default());
    }
    let mut dirs: Vec<&PathBuf> = dirs
        .iter()
        .filter(|dir| *dir == root || is_visible(root, dir))
        .collect();
    dirs.sort_unstable();
    dirs.dedup();
    let mut top_dirs: Vec<&PathBuf> = Vec::new();
    for dir in dirs {
        if !top_dirs.iter().any(|top| dir.starts_with(top)) {
            top_dirs.push(dir);
        }
    }
    let mut disk = Disk::default();
    let mut existing = HashMap::new();
    let counter = AtomicU64::new(0);
    for dir in &top_dirs {
        let Some(dir_text) = dir.to_str() else { continue };
        existing.extend(store::root_index(db, dir_text)?);
        match fs::symlink_metadata(dir) {
            Ok(metadata) if metadata.is_dir() => {
                let (found, unreadable) = walk_dir(root, dir, &counter, progress);
                disk.found.extend(found);
                disk.unreadable.extend(unreadable);
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => disk.unreadable.push((*dir).clone()),
        }
    }
    let mut files: Vec<&PathBuf> = files
        .iter()
        .filter(|file| is_visible(root, file) && !top_dirs.iter().any(|dir| file.starts_with(dir)))
        .collect();
    files.sort_unstable();
    files.dedup();
    let file_texts: Vec<&str> = files.iter().filter_map(|file| file.to_str()).collect();
    existing.extend(store::existing_for(db, &file_texts)?);
    for file in files {
        match fs::symlink_metadata(file) {
            Ok(metadata) if metadata.is_file() => disk.found.extend(found_file(root, file, &metadata)),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => disk.unreadable.push(file.clone()),
        }
    }
    // A drive unplugged meanwhile answers "not found" for everything; that is not a deletion.
    if !root.is_dir() {
        return Ok(Changes::default());
    }
    let changes = apply(db, root, &disk, &existing, progress)?;
    store::pair_live_photos(db)?;
    Ok(changes)
}
