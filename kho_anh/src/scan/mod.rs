//! Incremental library scan: walk the roots, read metadata of new and changed files in parallel, keep rows of
//! an unplugged drive as offline, pair Live Photos.

mod dates;
pub mod metadata;
mod store;
#[cfg(test)]
pub mod tests;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use czkawka_core::common::{consts::VIDEO_FILES_EXTENSIONS, image_extensions::IMAGE_EXTENSIONS};
use rayon::prelude::*;
use walkdir::WalkDir;

use crate::{
    db::Db,
    error::KhoResult,
    model::{AssetKind, IndexStage},
};

/// Files read and written per transaction.
const BATCH: usize = 256;
/// Icons, cursors and bare codec streams are not photos or videos anyone browses.
const SKIPPED_EXTENSIONS: &[&str] = &[
    "ico", "cur", "m4p", "f4a", "f4b", "yuv", "y4m", "h264", "h265", "hevc", "av1", "vp8", "vp9",
];

/// A media file found on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub path: String,
    pub folder: String,
    pub relative_folder: String,
    pub file_name: String,
    pub stem_key: String,
    pub ext: String,
    pub size: i64,
    pub mtime: i64,
    pub kind: AssetKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanSummary {
    pub added_or_changed: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub offline: usize,
}

pub fn kind_of(path: &Path) -> Option<AssetKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if SKIPPED_EXTENSIONS.contains(&ext.as_str()) {
        None
    } else if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        Some(AssetKind::Image)
    } else if VIDEO_FILES_EXTENSIONS.contains(&ext.as_str()) {
        Some(AssetKind::Video)
    } else {
        None
    }
}

fn is_hidden(entry: &walkdir::DirEntry) -> bool {
    entry.depth() > 0 && entry.file_name().to_str().is_some_and(|name| name.starts_with('.'))
}

fn mtime_nanos(metadata: &std::fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX))
}

fn found_file(root: &Path, entry: &walkdir::DirEntry) -> Option<Found> {
    if !entry.file_type().is_file() {
        return None;
    }
    let path = entry.path();
    let kind = kind_of(path)?;
    let metadata = entry.metadata().ok()?;
    let parent = path.parent()?;
    Some(Found {
        path: path.to_str()?.to_string(),
        folder: parent.to_str()?.to_string(),
        relative_folder: parent.strip_prefix(root).ok()?.to_str()?.to_string(),
        file_name: path.file_name()?.to_str()?.to_string(),
        stem_key: path.file_stem()?.to_str()?.to_lowercase(),
        ext: path.extension()?.to_str()?.to_ascii_lowercase(),
        size: i64::try_from(metadata.len()).ok()?,
        mtime: mtime_nanos(&metadata),
        kind,
    })
}

/// Media files under `root` and the folders that could not be read (their old rows must not be dropped).
fn walk(root: &Path, progress: &dyn Fn(IndexStage, u64, u64)) -> (Vec<Found>, Vec<PathBuf>) {
    let mut found = Vec::new();
    let mut unreadable = Vec::new();
    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| !is_hidden(e))
    {
        match entry {
            Ok(entry) => {
                if let Some(file) = found_file(root, &entry) {
                    found.push(file);
                    if found.len() % 500 == 0 {
                        progress(IndexStage::Scanning, found.len() as u64, 0);
                    }
                }
            }
            Err(error) => {
                log::warn!("Cannot read {:?}: {error}", error.path());
                if let Some(path) = error.path() {
                    unreadable.push(path.to_path_buf());
                }
            }
        }
    }
    (found, unreadable)
}

/// Scans every root; a root that cannot be reached keeps its rows, marked offline.
pub fn scan(db: &Db, roots: &[String], progress: &dyn Fn(IndexStage, u64, u64)) -> KhoResult<ScanSummary> {
    let mut summary = ScanSummary {
        removed: store::prune_outside_roots(db, roots)?,
        ..ScanSummary::default()
    };
    for root in roots {
        scan_root(db, root, progress, &mut summary)?;
    }
    store::pair_live_photos(db)?;
    Ok(summary)
}

fn scan_root(db: &Db, root: &str, progress: &dyn Fn(IndexStage, u64, u64), summary: &mut ScanSummary) -> KhoResult<()> {
    let root_path = Path::new(root);
    if !root_path.is_dir() {
        log::warn!("Library folder {root} is not reachable, keeping its photos as offline");
        summary.offline += store::mark_root_offline(db, root)?;
        return Ok(());
    }
    progress(IndexStage::Scanning, 0, 0);
    let (found, unreadable) = walk(root_path, progress);
    if !root_path.is_dir() {
        log::warn!("Library folder {root} disappeared during the scan");
        summary.offline += store::mark_root_offline(db, root)?;
        return Ok(());
    }
    let existing = store::root_index(db, root)?;
    let seen: HashSet<&str> = found.iter().map(|f| f.path.as_str()).collect();
    let mut vanished_offline = Vec::new();
    let mut vanished_gone = Vec::new();
    for (path, old) in &existing {
        if seen.contains(path.as_str()) {
            continue;
        }
        if unreadable.iter().any(|dir| Path::new(path).starts_with(dir)) {
            vanished_offline.push(old.id);
        } else {
            vanished_gone.push(old.id);
        }
    }
    store::set_offline(db, &vanished_offline, true)?;
    store::delete(db, &vanished_gone)?;
    summary.offline += vanished_offline.len();
    summary.removed += vanished_gone.len();

    let (unchanged, to_read): (Vec<&Found>, Vec<&Found>) = found.iter().partition(|file| {
        existing
            .get(&file.path)
            .is_some_and(|old| old.size == file.size && old.mtime == file.mtime)
    });
    let back_online: Vec<i64> = unchanged
        .iter()
        .filter_map(|file| existing.get(&file.path).filter(|old| old.offline).map(|old| old.id))
        .collect();
    store::set_offline(db, &back_online, false)?;
    summary.unchanged += unchanged.len();
    read_and_store(db, root_path, &to_read, &existing, progress)?;
    summary.added_or_changed += to_read.len();
    Ok(())
}

fn read_and_store(
    db: &Db,
    root: &Path,
    files: &[&Found],
    existing: &HashMap<String, store::Existing>,
    progress: &dyn Fn(IndexStage, u64, u64),
) -> KhoResult<()> {
    let total = files.len() as u64;
    progress(IndexStage::Reading, 0, total);
    let mut done = 0;
    for chunk in files.chunks(BATCH) {
        let batch: Vec<(Found, metadata::FileMeta)> = chunk
            .par_iter()
            .map(|file| {
                let relative = Path::new(&file.path)
                    .parent()
                    .and_then(|parent| parent.strip_prefix(root).ok())
                    .unwrap_or_else(|| Path::new(""));
                let meta = metadata::read(Path::new(&file.path), file.kind, file.size as u64, relative, file.mtime);
                ((*file).clone(), meta)
            })
            .collect();
        store::upsert(db, &batch, existing)?;
        done += chunk.len() as u64;
        progress(IndexStage::Reading, done, total);
    }
    Ok(())
}
