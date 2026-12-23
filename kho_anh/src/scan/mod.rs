//! Incremental library scan: walk the roots, read metadata of new and changed files in parallel, keep rows of
//! an unplugged drive as offline, pair Live Photos.

mod dates;
pub mod metadata;
mod reconcile;
#[cfg(test)]
mod reconcile_tests;
mod store;
#[cfg(test)]
pub mod tests;

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::UNIX_EPOCH,
};

use czkawka_core::common::{consts::VIDEO_FILES_EXTENSIONS, image_extensions::IMAGE_EXTENSIONS};
use rayon::prelude::*;
pub use reconcile::{Changes, is_visible, match_moves, reconcile};
pub use store::Existing;

use crate::{
    db::Db,
    error::KhoResult,
    model::{AssetKind, IndexStage},
};

/// Progress callback shared by the parallel walk and metadata reading.
pub type Progress<'a> = dyn Fn(IndexStage, u64, u64) + Sync + 'a;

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

fn is_hidden(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|name| name.starts_with('.'))
}

fn mtime_nanos(metadata: &std::fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX))
}

fn found_file(root: &Path, path: &Path, metadata: &std::fs::Metadata) -> Option<Found> {
    let kind = kind_of(path)?;
    let parent = path.parent()?;
    Some(Found {
        path: path.to_str()?.to_string(),
        folder: parent.to_str()?.to_string(),
        relative_folder: parent.strip_prefix(root).ok()?.to_str()?.to_string(),
        file_name: path.file_name()?.to_str()?.to_string(),
        stem_key: path.file_stem()?.to_str()?.to_lowercase(),
        ext: path.extension()?.to_str()?.to_ascii_lowercase(),
        size: i64::try_from(metadata.len()).ok()?,
        mtime: mtime_nanos(metadata),
        kind,
    })
}

/// Media files under `root` and the folders that could not be read (their old rows must not be dropped).
fn walk(root: &Path, progress: &Progress<'_>) -> (Vec<Found>, Vec<PathBuf>) {
    let counter = AtomicU64::new(0);
    let (mut found, unreadable) = walk_dir(root, root, &counter, progress);
    found.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    (found, unreadable)
}

/// Folders are read in parallel: an external drive answers each folder slowly, and libraries such as Immich's
/// upload folder split files into tens of thousands of small folders.
fn walk_dir(root: &Path, dir: &Path, counter: &AtomicU64, progress: &Progress<'_>) -> (Vec<Found>, Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            log::warn!("Cannot read {}: {error}", dir.display());
            return (Vec::new(), vec![dir.to_path_buf()]);
        }
    };
    let mut found = Vec::new();
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        if is_hidden(&entry.file_name()) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else { continue };
        let path = entry.path();
        if file_type.is_dir() {
            subdirs.push(path);
        } else if file_type.is_file()
            && kind_of(&path).is_some()
            && let Some(file) = entry
                .metadata()
                .ok()
                .and_then(|metadata| found_file(root, &path, &metadata))
        {
            found.push(file);
            let count = counter.fetch_add(1, Ordering::Relaxed) + 1;
            if count.is_multiple_of(500) {
                progress(IndexStage::Scanning, count, 0);
            }
        }
    }
    let nested: Vec<(Vec<Found>, Vec<PathBuf>)> = subdirs
        .par_iter()
        .map(|subdir| walk_dir(root, subdir, counter, progress))
        .collect();
    let mut unreadable = Vec::new();
    for (files, failed) in nested {
        found.extend(files);
        unreadable.extend(failed);
    }
    (found, unreadable)
}

/// Scans every root; a root that cannot be reached keeps its rows, marked offline.
pub fn scan(db: &Db, roots: &[String], progress: &Progress<'_>) -> KhoResult<ScanSummary> {
    let mut summary = ScanSummary {
        removed: prune_outside_roots(db, roots)?,
        ..ScanSummary::default()
    };
    scan_each(db, roots, progress, &mut summary)?;
    Ok(summary)
}

/// Drops rows of folders that are no longer library roots; returns how many.
pub fn prune_outside_roots(db: &Db, roots: &[String]) -> KhoResult<usize> {
    store::prune_outside_roots(db, roots)
}

/// Scans `roots`, leaving rows of other folders alone. Returns the roots that were walked to the end.
pub fn scan_roots(db: &Db, roots: &[String], progress: &Progress<'_>) -> KhoResult<Vec<String>> {
    let mut summary = ScanSummary::default();
    let walked = scan_each(db, roots, progress, &mut summary)?;
    log::info!("Scanned {roots:?}: {summary:?}");
    Ok(walked)
}

fn scan_each(db: &Db, roots: &[String], progress: &Progress<'_>, summary: &mut ScanSummary) -> KhoResult<Vec<String>> {
    let mut walked = Vec::new();
    for root in roots {
        let reachable = Path::new(root).is_dir();
        scan_root(db, root, progress, summary)?;
        if reachable && Path::new(root).is_dir() {
            walked.push(root.clone());
        }
    }
    store::pair_live_photos(db)?;
    Ok(walked)
}

fn scan_root(db: &Db, root: &str, progress: &Progress<'_>, summary: &mut ScanSummary) -> KhoResult<()> {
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
    let changes = reconcile::apply(
        db,
        root_path,
        &reconcile::Disk { found, unreadable },
        &existing,
        progress,
    )?;
    summary.offline += changes.offline;
    summary.removed += changes.removed.len();
    summary.unchanged += changes.unchanged + changes.moves.len();
    summary.added_or_changed += changes.stored.len();
    Ok(())
}

/// Marks every row of an unreachable root offline; returns how many changed.
pub fn mark_root_offline(db: &Db, root: &str) -> KhoResult<usize> {
    store::mark_root_offline(db, root)
}

/// Marks every row of a root that is reachable again online; a file deleted meanwhile is dropped by the
/// comparison that follows.
pub fn mark_root_online(db: &Db, root: &str) -> KhoResult<usize> {
    store::mark_root_online(db, root)
}

/// Indexes exactly `paths` (files inside `root` that an import just placed) without walking the library, which
/// takes minutes on a big external drive. Files that are not media, are gone, or are already indexed with the
/// same size and modification time are left alone. Returns the paths that were stored.
pub fn index_files(db: &Db, root: &Path, paths: &[PathBuf], progress: &Progress<'_>) -> KhoResult<Vec<String>> {
    let found: Vec<Found> = paths
        .iter()
        .filter_map(|path| found_file(root, path, &fs::metadata(path).ok()?))
        .collect();
    let found_paths: Vec<&str> = found.iter().map(|file| file.path.as_str()).collect();
    let existing = store::existing_for(db, &found_paths)?;
    let to_read: Vec<&Found> = found
        .iter()
        .filter(|file| {
            existing
                .get(&file.path)
                .is_none_or(|old| old.size != file.size || old.mtime != file.mtime)
        })
        .collect();
    read_and_store(db, root, &to_read, &existing, progress)?;
    store::pair_live_photos(db)?;
    Ok(to_read.into_iter().map(|file| file.path.clone()).collect())
}

fn read_and_store(
    db: &Db,
    root: &Path,
    files: &[&Found],
    existing: &HashMap<String, store::Existing>,
    progress: &Progress<'_>,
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
