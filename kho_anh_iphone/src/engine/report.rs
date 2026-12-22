use std::time::{Duration, Instant};

use crate::{Failure, ImportStage, ImportStatus};

/// Byte progress is reported at most this often; stage and item changes always are.
const BYTE_PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Owns the [`ImportStatus`] of a run and hands every change to the caller.
pub(crate) struct Reporter<'a> {
    status: ImportStatus,
    finished_bytes: u64,
    last_emit: Instant,
    on_status: &'a mut dyn FnMut(&ImportStatus),
}

impl<'a> Reporter<'a> {
    pub(crate) fn start(on_status: &'a mut dyn FnMut(&ImportStatus)) -> Self {
        let mut reporter = Self {
            status: ImportStatus {
                running: true,
                stage: ImportStage::Listing,
                ..ImportStatus::default()
            },
            finished_bytes: 0,
            last_emit: Instant::now(),
            on_status,
        };
        reporter.emit();
        reporter
    }

    fn emit(&mut self) {
        self.last_emit = Instant::now();
        (self.on_status)(&self.status);
    }

    pub(crate) fn set_totals(&mut self, items: usize, bytes: u64) {
        self.status.total = items;
        self.status.total_bytes = bytes;
        self.emit();
    }

    pub(crate) fn stage(&mut self, stage: ImportStage) {
        if self.status.stage != stage {
            self.status.stage = stage;
            self.emit();
        }
    }

    /// Bytes of the current file received so far.
    pub(crate) fn partial(&mut self, bytes: u64) {
        self.status.done_bytes = self.finished_bytes.saturating_add(bytes);
        if self.last_emit.elapsed() >= BYTE_PROGRESS_INTERVAL {
            self.emit();
        }
    }

    /// One file is finished, whatever its fate.
    pub(crate) fn item_done(&mut self, size: u64) {
        self.finished_bytes = self.finished_bytes.saturating_add(size);
        self.status.done_bytes = self.finished_bytes;
        self.status.done += 1;
        self.emit();
    }

    pub(crate) fn error(&mut self, failure: Failure) {
        log::warn!("Import: {failure}");
        self.status.errors.push(failure);
    }

    pub(crate) fn finish(mut self, import_id: Option<u64>) -> ImportStatus {
        self.status.running = false;
        self.status.stage = ImportStage::Idle;
        self.status.last_import_id = import_id;
        self.emit();
        self.status
    }
}
