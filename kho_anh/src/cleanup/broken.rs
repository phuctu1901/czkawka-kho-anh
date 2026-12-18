//! Broken pictures: the ones no decoder could make a thumbnail of, each with the decoder's error and, when the
//! library holds one, a readable copy found with `czkawka_core`'s name and size matching.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use czkawka_core::{
    common::image::check_image_decodes_strictly,
    tools::broken_files::{
        BrokenEntry, CheckedTypesSingle,
        good_copy::{GoodCopyMatch, assign_good_copies},
    },
};

use super::{Reachable, types::MatchedBy};
use crate::{
    db::{BrokenRecord, ImageRow},
    error::KhoResult,
    library::Library,
};

/// Shown when the strict decoder accepts a file that the thumbnail decoders refused.
const NO_PREVIEW: &str = "Không tạo được ảnh xem trước từ tệp này";

fn entry(image: &ImageRow, error: Option<String>) -> BrokenEntry {
    BrokenEntry {
        path: PathBuf::from(&image.path),
        modified_date: 0,
        size: image.size,
        errors: BTreeMap::from([(CheckedTypesSingle::Image, error)]),
        good_copy: None,
    }
}

const fn matched_by(kind: GoodCopyMatch) -> MatchedBy {
    match kind {
        GoodCopyMatch::NameAndSize => MatchedBy::NameAndSize,
        GoodCopyMatch::Name => MatchedBy::Name,
        GoodCopyMatch::Size => MatchedBy::Size,
    }
}

/// Matches every broken picture (`errors` by asset id) against the readable ones.
fn find_good_copies(images: &[&ImageRow], errors: &HashMap<i64, String>) -> Vec<BrokenRecord> {
    let ids: HashMap<&Path, i64> = images.iter().map(|image| (Path::new(&image.path), image.id)).collect();
    let mut entries: Vec<BrokenEntry> = images
        .iter()
        .filter_map(|image| match errors.get(&image.id) {
            Some(error) => Some(entry(image, Some(error.clone()))),
            None if image.broken => None,
            None => Some(entry(image, None)),
        })
        .collect();
    assign_good_copies(&mut entries);
    entries
        .into_iter()
        .filter_map(|mut entry| {
            let error = entry.errors.remove(&CheckedTypesSingle::Image)??;
            let good_copy = entry
                .good_copy
                .and_then(|copy| Some((*ids.get(copy.path.as_path())?, matched_by(copy.matched_by))));
            Some(BrokenRecord {
                asset_id: *ids.get(entry.path.as_path())?,
                error,
                good_copy,
            })
        })
        .collect()
}

impl Library {
    pub(super) fn run_broken(&self) -> KhoResult<()> {
        let reachable = Reachable::new(&self.db)?;
        let images = self.db.cleanup_images()?;
        let (online, offline): (Vec<&ImageRow>, Vec<&ImageRow>) = images
            .iter()
            .partition(|image| reachable.online(&image.path, image.offline));
        self.cleanup
            .update(|status| status.skipped_offline = offline.len() as u64, false);
        let flagged: Vec<&ImageRow> = online.iter().filter(|image| image.broken).copied().collect();
        log::info!("Broken: {} flagged pictures to check", flagged.len());
        let errors = self.decode_errors(&flagged);
        if self.cleanup.stopping() {
            return Ok(());
        }
        self.cleanup.stage("matching", 0, 0);
        let records = find_good_copies(&online, &errors);
        log::info!(
            "Broken: {} pictures, {} with a good copy",
            records.len(),
            records.iter().filter(|record| record.good_copy.is_some()).count()
        );
        self.db.replace_broken(&records)
    }

    /// The strict decoder's error for each flagged picture that is still there.
    fn decode_errors(&self, flagged: &[&ImageRow]) -> HashMap<i64, String> {
        let total_bytes = flagged.iter().map(|image| image.size).sum();
        self.cleanup.stage("checking", flagged.len() as u64, total_bytes);
        let done = AtomicU64::new(0);
        let read_bytes = AtomicU64::new(0);
        let errors: Mutex<HashMap<i64, String>> = Mutex::new(HashMap::with_capacity(flagged.len()));
        self.cleanup_for_each(flagged, |image| {
            if Path::new(&image.path).is_file() {
                let error = check_image_decodes_strictly(&image.path)
                    .err()
                    .unwrap_or_else(|| NO_PREVIEW.to_string());
                errors
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(image.id, error);
            } else {
                self.cleanup.update(|status| status.skipped_offline += 1, false);
            }
            let bytes = read_bytes.fetch_add(image.size, Ordering::Relaxed) + image.size;
            self.cleanup.progress(done.fetch_add(1, Ordering::Relaxed) + 1, bytes);
        });
        errors.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}
