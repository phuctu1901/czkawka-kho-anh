use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use log::debug;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::tools::broken_files::{BrokenEntry, CheckedTypesSingle};

/// How a readable file was matched to a broken image, strongest first.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Debug)]
pub enum GoodCopyMatch {
    /// Same name (after removing copy suffixes) and same size - the broken file is the same picture with damaged bytes.
    NameAndSize,
    /// Same name, different size - usually the same picture saved again or re-encoded.
    Name,
    /// Same size only - a weak hint, never selected automatically.
    Size,
}

/// A readable image found in the scanned folders that very likely holds the picture of a broken image.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct GoodCopy {
    pub path: PathBuf,
    pub matched_by: GoodCopyMatch,
}

impl GoodCopyMatch {
    /// Matches strong enough to remove the broken file without checking it by hand.
    pub const fn is_reliable(self) -> bool {
        matches!(self, Self::NameAndSize | Self::Name)
    }
}

/// Copy suffixes added by file managers and sync clients, checked against the lowercase stem.
const COPY_SUFFIXES: &[&str] = &[" - copy", " copy", "-copy", "_copy", " - bản sao"];

/// Lowercase stem without copy suffixes and `(n)` counters, so `IMG_1 - Copy (2).JPG` and `img_1.jpg` match.
pub(crate) fn normalized_stem(path: &Path) -> Option<String> {
    let mut stem = path.file_stem()?.to_str()?.trim().to_lowercase();
    loop {
        let before = stem.len();
        stem = strip_counter(&stem).trim_end().to_string();
        if let Some(suffix) = COPY_SUFFIXES.iter().find(|suffix| stem.ends_with(*suffix)) {
            stem.truncate(stem.len() - suffix.len());
        }
        if stem.len() == before {
            return (!stem.is_empty()).then_some(stem);
        }
    }
}

/// Removes a trailing `(n)` counter.
fn strip_counter(stem: &str) -> &str {
    match stem.strip_suffix(')').and_then(|rest| rest.rsplit_once('(')) {
        Some((before, counter)) if !counter.is_empty() && counter.bytes().all(|b| b.is_ascii_digit()) => before,
        _ => stem,
    }
}

/// Extensions of one format compare equal (`jpg`, `jpeg`, `jfif`).
pub(crate) fn extension_family(path: &Path) -> String {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "jpeg" | "jpe" | "jfif" | "jif" | "jfi" => "jpg".to_string(),
        "tif" => "tiff".to_string(),
        "heif" | "hif" => "heic".to_string(),
        _ => extension,
    }
}

fn is_image_entry(entry: &BrokenEntry) -> bool {
    entry.errors.contains_key(&CheckedTypesSingle::Image)
}

fn is_broken_image(entry: &BrokenEntry) -> bool {
    matches!(entry.errors.get(&CheckedTypesSingle::Image), Some(Some(_)))
}

struct Candidate<'a> {
    path: &'a Path,
    size: u64,
    stem: Option<String>,
    family: String,
}

/// Fills `good_copy` of every broken image in `entries`, which must hold all checked files, broken and readable.
pub(crate) fn assign_good_copies(entries: &mut [BrokenEntry]) {
    let readable: Vec<Candidate<'_>> = entries
        .iter()
        .filter(|entry| is_image_entry(entry) && !is_broken_image(entry))
        .map(|entry| Candidate {
            path: &entry.path,
            size: entry.size,
            stem: normalized_stem(&entry.path),
            family: extension_family(&entry.path),
        })
        .collect();
    let aliases = names_of_identical_broken_files(entries);

    let mut by_stem: HashMap<(&str, &str), Vec<&Candidate<'_>>> = HashMap::new();
    let mut by_size: HashMap<(u64, &str), Vec<&Candidate<'_>>> = HashMap::new();
    for candidate in &readable {
        if let Some(stem) = &candidate.stem {
            by_stem.entry((stem, &candidate.family)).or_default().push(candidate);
        }
        by_size
            .entry((candidate.size, &candidate.family))
            .or_default()
            .push(candidate);
    }

    let found: Vec<(usize, GoodCopy)> = entries
        .par_iter()
        .enumerate()
        .filter(|(_, entry)| is_broken_image(entry))
        .filter_map(|(idx, entry)| {
            let names = aliases
                .get(&entry.path)
                .cloned()
                .unwrap_or_else(|| normalized_stem(&entry.path).into_iter().collect());
            best_match(entry, &names, &by_stem, &by_size).map(|good_copy| (idx, good_copy))
        })
        .collect();
    debug!("Found good copies for {} broken images", found.len());

    for entry in entries.iter_mut() {
        entry.good_copy = None;
    }
    for (idx, good_copy) in found {
        if let Some(entry) = entries.get_mut(idx) {
            entry.good_copy = Some(good_copy);
        }
    }
}

fn best_match(
    entry: &BrokenEntry,
    names: &HashSet<String>,
    by_stem: &HashMap<(&str, &str), Vec<&Candidate<'_>>>,
    by_size: &HashMap<(u64, &str), Vec<&Candidate<'_>>>,
) -> Option<GoodCopy> {
    let family = extension_family(&entry.path);
    let named: Vec<&Candidate<'_>> = names
        .iter()
        .filter_map(|name| by_stem.get(&(name.as_str(), family.as_str())))
        .flatten()
        .copied()
        .collect();

    if let Some(exact) = named.iter().find(|candidate| candidate.size == entry.size) {
        return Some(good_copy(exact.path, GoodCopyMatch::NameAndSize));
    }
    if let Some(closest) = named
        .iter()
        .min_by_key(|candidate| (candidate.size.abs_diff(entry.size), candidate.path))
    {
        return Some(good_copy(closest.path, GoodCopyMatch::Name));
    }
    match by_size.get(&(entry.size, family.as_str())).map(Vec::as_slice) {
        Some([only]) => Some(good_copy(only.path, GoodCopyMatch::Size)),
        _ => None,
    }
}

fn good_copy(path: &Path, matched_by: GoodCopyMatch) -> GoodCopy {
    GoodCopy {
        path: path.to_path_buf(),
        matched_by,
    }
}

/// Broken files with identical bytes share their names, so a renamed copy (e.g. a library that stores files
/// under generated names) still finds the readable original by the name of its twin.
fn names_of_identical_broken_files(entries: &[BrokenEntry]) -> HashMap<PathBuf, HashSet<String>> {
    let mut by_size: HashMap<u64, Vec<&Path>> = HashMap::new();
    for entry in entries.iter().filter(|entry| is_broken_image(entry)) {
        by_size.entry(entry.size).or_default().push(&entry.path);
    }
    let same_size: Vec<&Path> = by_size
        .into_values()
        .filter(|paths| paths.len() > 1)
        .flatten()
        .collect();

    let hashed: Vec<(&Path, blake3::Hash)> = same_size
        .par_iter()
        .filter_map(|path| hash_file(path).map(|hash| (*path, hash)))
        .collect();
    let mut by_hash: HashMap<blake3::Hash, Vec<&Path>> = HashMap::new();
    for (path, hash) in hashed {
        by_hash.entry(hash).or_default().push(path);
    }

    let mut aliases = HashMap::new();
    for twins in by_hash.into_values().filter(|twins| twins.len() > 1) {
        let names: HashSet<String> = twins.iter().filter_map(|path| normalized_stem(path)).collect();
        for path in twins {
            aliases.insert(path.to_path_buf(), names.clone());
        }
    }
    aliases
}

fn hash_file(path: &Path) -> Option<blake3::Hash> {
    let mut hasher = blake3::Hasher::new();
    let read = std::fs::File::open(path).and_then(|file| hasher.update_reader(file).map(|_| ()));
    match read {
        Ok(()) => Some(hasher.finalize()),
        Err(e) => {
            debug!("Cannot hash \"{}\": {e}", path.to_string_lossy());
            None
        }
    }
}
