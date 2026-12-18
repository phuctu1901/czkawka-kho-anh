//! Similar pictures: a perceptual hash per picture, computed from the cached timeline thumbnail (no read of
//! the library drive unless the thumbnail is missing) and kept per asset, then grouped by `czkawka_core`.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use czkawka_core::{
    common::model::WorkContinueStatus,
    tools::similar_images::{
        GeometricInvariance, ImagesEntry, SimilarImages, SimilarImagesParameters, SimilarityPreset,
        return_similarity_from_similarity_preset,
    },
};
use image_hasher::{FilterType, HashAlg, HasherConfig};
use imagia::{Decode, Format};
use rayon::prelude::*;

use super::{
    Reachable,
    types::{CleanupTool, Similarity},
};
use crate::{
    db::{AssetFile, NewGroup},
    error::KhoResult,
    library::Library,
    media::{MediaCache, Variant},
};

/// Krokiet's default hash size and algorithm.
const HASH_SIZE: u8 = 16;
const HASH_ALG: HashAlg = HashAlg::Gradient;
const RESIZE_FILTER: FilterType = FilterType::Lanczos3;
/// Names how stored hashes were made; hashes with another tag are computed again.
const PHASH_ALGO: &str = "gradient-16-lanczos3-thumb";
const STORE_BATCH: usize = 500;

/// Hash distance allowed inside a group: Krokiet's "very high", "high" and "medium" similarity for the hash size.
fn max_difference(similarity: Similarity) -> u32 {
    let preset = match similarity {
        Similarity::Strict => SimilarityPreset::VeryHigh,
        Similarity::Normal => SimilarityPreset::High,
        Similarity::Loose => SimilarityPreset::Medium,
    };
    return_similarity_from_similarity_preset(preset, HASH_SIZE)
}

fn hash_thumbnail(jpeg: &[u8]) -> Option<Vec<u8>> {
    catch_unwind(AssertUnwindSafe(|| {
        let image = Decode::new(jpeg).format(Format::Jpeg).run().ok()?;
        let hasher = HasherConfig::new()
            .hash_size(u32::from(HASH_SIZE), u32::from(HASH_SIZE))
            .hash_alg(HASH_ALG)
            .resize_filter(RESIZE_FILTER)
            .to_hasher();
        Some(hasher.hash_image(&image).as_bytes().to_vec())
    }))
    .ok()
    .flatten()
}

/// Groups `(asset id, hash)` pairs; `None` when the job was stopped.
fn group_hashes(hashed: Vec<(i64, Vec<u8>)>, max_difference: u32, library: &Library) -> Option<Vec<NewGroup>> {
    let entries: Vec<ImagesEntry> = hashed
        .into_iter()
        .map(|(id, hash)| ImagesEntry {
            path: PathBuf::from(id.to_string()),
            size: 0,
            width: 0,
            height: 0,
            modified_date: 0,
            hashes: vec![hash],
            difference: 0,
        })
        .collect();
    let mut finder = SimilarImages::new(SimilarImagesParameters::new(
        max_difference,
        HASH_SIZE,
        HASH_ALG,
        RESIZE_FILTER,
        false,
        false,
        GeometricInvariance::Off,
    ));
    if finder.group_hashed_images(entries, &library.cleanup.stop) == WorkContinueStatus::Stop {
        return None;
    }
    let mut groups: Vec<NewGroup> = finder
        .get_similar_images()
        .iter()
        .map(|group| NewGroup {
            size: 0,
            members: group
                .iter()
                .filter_map(|entry| Some((entry.path.to_str()?.parse().ok()?, entry.difference)))
                .collect(),
        })
        .filter(|group| group.members.len() > 1)
        .collect();
    groups.sort_unstable_by_key(|group| group.members.iter().map(|(id, _)| *id).min());
    Some(groups)
}

impl Library {
    pub(super) fn run_similar(&self, similarity: Similarity) -> KhoResult<()> {
        let reachable = Reachable::new(&self.db)?;
        let candidates = self.db.phash_candidates(PHASH_ALGO)?;
        let offline = candidates
            .iter()
            .filter(|(file, marked, _)| !reachable.online(&file.path, *marked))
            .count();
        self.cleanup
            .update(|status| status.skipped_offline = offline as u64, false);
        let mut hashed: Vec<(i64, Vec<u8>)> = Vec::with_capacity(candidates.len());
        let mut pending: Vec<AssetFile> = Vec::new();
        for (file, marked_offline, hash) in candidates {
            if !reachable.online(&file.path, marked_offline) {
                continue;
            }
            match hash {
                Some(hash) => hashed.push((file.id, hash)),
                None => pending.push(file),
            }
        }
        log::info!(
            "Similar: {} pictures hashed before, {} to hash, {offline} offline",
            hashed.len(),
            pending.len()
        );
        hashed.extend(self.hash_pictures(&pending)?);
        if self.cleanup.stopping() {
            return Ok(());
        }
        self.cleanup.stage("grouping", 0, 0);
        let Some(groups) = group_hashes(hashed, max_difference(similarity), self) else {
            return Ok(());
        };
        log::info!("Similar: {} groups", groups.len());
        self.db.replace_cleanup_groups(CleanupTool::Similar, &groups)
    }

    /// Perceptual hashes of `files`, stored as they are made. Cached thumbnails are hashed on every core;
    /// pictures without one get it made from the original on the background pool, like after a scan.
    fn hash_pictures(&self, files: &[AssetFile]) -> KhoResult<Vec<(i64, Vec<u8>)>> {
        self.cleanup.stage("hashing", files.len() as u64, 0);
        let done = AtomicU64::new(0);
        let tick = || self.cleanup.progress(done.fetch_add(1, Ordering::Relaxed) + 1, 0);
        let mut results: Vec<(AssetFile, Vec<u8>)> = Vec::with_capacity(files.len());
        let mut uncached: Vec<&AssetFile> = Vec::new();
        for chunk in files.chunks(STORE_BATCH) {
            if self.cleanup.stopping() {
                break;
            }
            let hashed: Vec<(&AssetFile, Option<Vec<u8>>)> = chunk
                .par_iter()
                .map(|file| {
                    let cached = MediaCache::read(&self.cache.rendition_path(file, Variant::Thumb));
                    let hash = cached.as_deref().and_then(hash_thumbnail);
                    if hash.is_some() {
                        tick();
                    }
                    (file, hash)
                })
                .collect();
            let mut batch = Vec::with_capacity(hashed.len());
            for (file, hash) in hashed {
                match hash {
                    Some(hash) => batch.push((file.clone(), hash)),
                    None => uncached.push(file),
                }
            }
            self.db.store_phashes(PHASH_ALGO, &batch)?;
            results.extend(batch);
        }
        let rendered: Mutex<Vec<(AssetFile, Vec<u8>)>> = Mutex::new(Vec::new());
        self.cleanup_for_each(&uncached, |file| {
            let hash = self
                .render_cached(file, Variant::Thumb)
                .ok()
                .as_deref()
                .and_then(hash_thumbnail);
            if let Some(hash) = hash {
                rendered
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(((*file).clone(), hash));
            }
            tick();
        });
        let rendered = rendered.into_inner().unwrap_or_else(PoisonError::into_inner);
        for batch in rendered.chunks(STORE_BATCH) {
            self.db.store_phashes(PHASH_ALGO, batch)?;
        }
        results.extend(rendered);
        Ok(results.into_iter().map(|(file, hash)| (file.id, hash)).collect())
    }
}
