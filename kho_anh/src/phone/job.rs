//! The import job: run the importer, then add exactly the placed files to the index.

use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use kho_anh_iphone::{ImportOutcome, ImportStage, Importer, PhoneError, PlacedFile};

use super::{ImportStatus, ImportTarget, index::DbLibraryIndex, phone_error};
use crate::{error::KhoResult, library::Library, model::IndexStage, scan};

/// How often the import looks whether a running library scan has finished.
const SCAN_WAIT_STEP: Duration = Duration::from_millis(200);

pub(super) fn starting_status() -> ImportStatus {
    ImportStatus {
        running: true,
        stage: ImportStage::Listing,
        ..ImportStatus::default()
    }
}

impl Library {
    /// The whole import on the calling thread: copy, index the placed files, hand them to the AI job. Expects
    /// `phone.running` to be set by the caller and clears it.
    pub(crate) fn run_import(self: &Arc<Self>, device_id: &str, target: &ImportTarget) {
        let copied = self.copy_from_phone(device_id, target);
        let mut status = self.phone.status();
        match copied {
            Ok(outcome) => {
                log::info!(
                    "Import from {device_id}: {} placed, {} already in the library, {} errors, cancelled: {}",
                    outcome.placed.len(),
                    outcome.already_in_library,
                    outcome.errors.len(),
                    outcome.cancelled
                );
                if !outcome.placed.is_empty() {
                    status.stage = ImportStage::Indexing;
                    self.phone.publish(&status, true);
                    if let Err(e) = self.index_imported(target, &outcome.placed) {
                        log::error!("Cannot index the imported files: {e}");
                        status.errors.push(format!("Không thêm được ảnh mới vào thư viện: {e}"));
                    }
                }
            }
            Err(PhoneError::Cancelled) => log::info!("Import from {device_id} cancelled before copying"),
            Err(e) => {
                log::error!("Import from {device_id} failed: {e}");
                status.errors.push(phone_error(e).to_string());
            }
        }
        status.running = false;
        status.stage = ImportStage::Idle;
        self.phone.running.store(false, Ordering::Release);
        self.phone.publish(&status, true);
    }

    fn copy_from_phone(&self, device_id: &str, target: &ImportTarget) -> Result<ImportOutcome, PhoneError> {
        let source = self
            .phone
            .source
            .get()
            .ok_or_else(|| PhoneError::Session("the device browser is not running".to_string()))?;
        if target.destination != target.root
            && let Some(destination) = target.destination.to_str()
            && let Err(e) = self.db.remember_import_destination(destination)
        {
            log::warn!("Cannot remember the import folder {destination}: {e}");
        }
        let index = DbLibraryIndex::new(&self.db);
        // The importer's last report says "not running"; for the app the run goes on until the index is updated.
        let mut on_status = |status: &kho_anh_iphone::ImportStatus| {
            let mut status = ImportStatus::from(status);
            let finished = !status.running;
            status.running = true;
            if finished {
                status.stage = self.phone.status().stage;
            }
            self.phone.publish(&status, false);
        };
        Importer::new(source.as_ref(), &index).run(device_id, &target.destination, &self.phone.cancel, &mut on_status)
    }

    /// Adds the placed files to the index and makes their thumbnails, reported as `index-status` like a scan.
    ///
    /// A library scan and this must not overlap: a scan that walked a folder before a file was placed there
    /// would drop the new row as "file gone". So this waits for a running scan and holds the scan slot itself.
    fn index_imported(self: &Arc<Self>, target: &ImportTarget, placed: &[PlacedFile]) -> KhoResult<()> {
        while self.running.swap(true, Ordering::AcqRel) {
            std::thread::sleep(SCAN_WAIT_STEP);
        }
        let indexed = self.index_placed(target, placed);
        self.running.store(false, Ordering::Release);
        self.report(IndexStage::Idle, 0, 0);
        indexed?;
        if self.ml.models_ready() {
            self.start_ml();
        }
        self.maybe_auto_backup();
        Ok(())
    }

    fn index_placed(&self, target: &ImportTarget, placed: &[PlacedFile]) -> KhoResult<()> {
        let files: Vec<PathBuf> = placed.iter().map(|file| file.path.clone()).collect();
        scan::index_files(&self.db, &target.root, &files, &|stage, done, total| {
            self.report(stage, done, total);
        })?;
        let hashes: Vec<(String, String)> = placed
            .iter()
            .filter_map(|file| Some((file.path.to_str()?.to_string(), file.record.blake3.clone())))
            .collect();
        self.db.set_blake3(&hashes)?;
        let paths: Vec<String> = hashes.into_iter().map(|(path, _)| path).collect();
        self.make_thumbs(&self.db.pending_thumbs_of(&paths)?);
        Ok(())
    }
}
