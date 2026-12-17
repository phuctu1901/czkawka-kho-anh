//! Progress snapshots handed to the caller, and the shared counters behind them.

use std::{
    collections::VecDeque,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const SPEED_WINDOW: Duration = Duration::from_secs(5);
const EMIT_INTERVAL: Duration = Duration::from_millis(200);

/// What a backup worker is doing; mirrors the app's `BackupStatus.stage`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupStage {
    Encrypting,
    Uploading,
    Verifying,
    /// Uploading the manifest or the database snapshot.
    Index,
}

/// Snapshot of a backup run. Byte counts are plaintext sizes of the caller's files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupProgress {
    pub stage: BackupStage,
    /// Files in this run.
    pub total: u64,
    /// Files on Drive, including those already there before the run.
    pub uploaded: u64,
    pub failed: u64,
    pub pending: u64,
    pub total_bytes: u64,
    pub uploaded_bytes: u64,
    pub current_file: Option<String>,
    /// Network throughput over the last few seconds.
    pub speed_bytes_per_sec: u64,
}

/// Snapshot of a restore run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreProgress {
    pub total: u64,
    /// Files handled: restored, already present, conflicting or failed.
    pub done: u64,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub current_file: Option<String>,
    pub speed_bytes_per_sec: u64,
}

/// Transfer rate over a sliding window.
#[derive(Default)]
struct SpeedMeter {
    samples: Mutex<VecDeque<(Instant, u64)>>,
}

impl SpeedMeter {
    fn record(&self, bytes: u64) {
        let now = Instant::now();
        let mut samples = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        samples.push_back((now, bytes));
        while samples
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) > SPEED_WINDOW)
        {
            samples.pop_front();
        }
    }

    fn rate(&self) -> u64 {
        let now = Instant::now();
        let samples = self.samples.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = samples.iter().filter(|(at, _)| now.duration_since(*at) <= SPEED_WINDOW);
        let bytes: u64 = recent.clone().map(|(_, bytes)| bytes).sum();
        let Some((oldest, _)) = recent.clone().next() else {
            return 0;
        };
        let elapsed = now.duration_since(*oldest).as_secs_f64().max(1.0);
        (bytes as f64 / elapsed) as u64
    }
}

/// Counters shared by the worker threads of one run.
pub(crate) struct Tracker {
    pub total: u64,
    pub total_bytes: u64,
    done: AtomicU64,
    failed: AtomicU64,
    done_bytes: AtomicU64,
    meter: SpeedMeter,
    last_emit: Mutex<Option<Instant>>,
}

impl Tracker {
    pub fn new(total: u64, total_bytes: u64) -> Self {
        Self {
            total,
            total_bytes,
            done: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            done_bytes: AtomicU64::new(0),
            meter: SpeedMeter::default(),
            last_emit: Mutex::new(None),
        }
    }

    pub fn file_done(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    pub fn file_failed(&self) {
        self.failed.fetch_add(1, Ordering::Relaxed);
    }

    pub fn failed(&self) -> u64 {
        self.failed.load(Ordering::Relaxed)
    }

    pub fn add_bytes(&self, bytes: u64) {
        self.done_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn network_bytes(&self, bytes: u64) {
        self.meter.record(bytes);
    }

    /// True when enough time passed since the last emitted snapshot, or `force` is set.
    fn should_emit(&self, force: bool) -> bool {
        let mut last = self.last_emit.lock().unwrap_or_else(PoisonError::into_inner);
        let due = force || last.is_none_or(|at| at.elapsed() >= EMIT_INTERVAL);
        if due {
            *last = Some(Instant::now());
        }
        due
    }

    pub fn backup(&self, stage: BackupStage, current_file: Option<&str>, force: bool) -> Option<BackupProgress> {
        if !self.should_emit(force) {
            return None;
        }
        let uploaded = self.done.load(Ordering::Relaxed);
        let failed = self.failed.load(Ordering::Relaxed);
        Some(BackupProgress {
            stage,
            total: self.total,
            uploaded,
            failed,
            pending: self.total.saturating_sub(uploaded + failed),
            total_bytes: self.total_bytes,
            uploaded_bytes: self.done_bytes.load(Ordering::Relaxed).min(self.total_bytes),
            current_file: current_file.map(str::to_owned),
            speed_bytes_per_sec: self.meter.rate(),
        })
    }

    pub fn restore(&self, current_file: Option<&str>, force: bool) -> Option<RestoreProgress> {
        if !self.should_emit(force) {
            return None;
        }
        Some(RestoreProgress {
            total: self.total,
            done: self.done.load(Ordering::Relaxed) + self.failed.load(Ordering::Relaxed),
            total_bytes: self.total_bytes,
            done_bytes: self.done_bytes.load(Ordering::Relaxed).min(self.total_bytes),
            current_file: current_file.map(str::to_owned),
            speed_bytes_per_sec: self.meter.rate(),
        })
    }
}

/// Bytes of one file already counted in the tracker, so retries and resumes never count twice.
pub(crate) struct FileProgress<'a> {
    tracker: &'a Tracker,
    size: u64,
    transferred: u64,
    counted: u64,
}

impl<'a> FileProgress<'a> {
    pub fn new(tracker: &'a Tracker, size: u64) -> Self {
        Self {
            tracker,
            size,
            transferred: 0,
            counted: 0,
        }
    }

    fn count(&mut self, target: u64) {
        let target = target.min(self.size);
        if target >= self.counted {
            self.tracker
                .done_bytes
                .fetch_add(target - self.counted, Ordering::Relaxed);
        } else {
            self.tracker
                .done_bytes
                .fetch_sub(self.counted - target, Ordering::Relaxed);
        }
        self.counted = target;
    }

    /// More bytes went over the network.
    pub fn transferred(&mut self, bytes: u64) {
        self.transferred += bytes;
        self.tracker.network_bytes(bytes);
        self.count(self.transferred);
    }

    /// The transfer stands at this offset (after a resume or a server confirmation).
    pub fn rewind_to(&mut self, offset: u64) {
        self.transferred = offset;
        self.count(offset);
    }

    /// The whole file is done.
    pub fn complete(&mut self) {
        self.count(self.size);
    }

    /// The file failed: take its bytes out of the total again.
    pub fn discard(&mut self) {
        self.count(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_progress_never_counts_twice() {
        let tracker = Tracker::new(2, 300);
        let mut first = FileProgress::new(&tracker, 100);
        first.transferred(60);
        first.transferred(60);
        assert_eq!(
            tracker.done_bytes.load(Ordering::Relaxed),
            100,
            "capped at the file size"
        );
        first.rewind_to(40);
        assert_eq!(tracker.done_bytes.load(Ordering::Relaxed), 40);
        first.complete();
        let mut second = FileProgress::new(&tracker, 200);
        second.transferred(150);
        second.discard();
        assert_eq!(tracker.done_bytes.load(Ordering::Relaxed), 100);
    }

    #[test]
    fn snapshots_are_rate_limited_unless_forced() {
        let tracker = Tracker::new(3, 300);
        tracker.file_done();
        tracker.file_failed();
        tracker.add_bytes(100);
        let first = tracker.backup(BackupStage::Uploading, Some("a.jpg"), false).unwrap();
        assert_eq!(
            (first.uploaded, first.failed, first.pending, first.uploaded_bytes),
            (1, 1, 1, 100)
        );
        assert_eq!(first.current_file.as_deref(), Some("a.jpg"));
        assert!(tracker.backup(BackupStage::Uploading, None, false).is_none());
        assert!(tracker.backup(BackupStage::Index, None, true).is_some());
        assert_eq!(tracker.restore(None, true).unwrap().done, 2);
    }

    #[test]
    fn speed_is_bytes_over_the_window() {
        let meter = SpeedMeter::default();
        assert_eq!(meter.rate(), 0);
        meter.record(4000);
        meter.record(4000);
        // Less than a second of samples is averaged over one second.
        assert_eq!(meter.rate(), 8000);
    }
}
