//! Shared bandwidth limit for all transfers of one client.

use std::{
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const BURST: Duration = Duration::from_millis(250);
const SLEEP_SLICE: Duration = Duration::from_millis(100);

/// Rate limiter (virtual scheduling) shared by every upload and download thread.
/// The limit can change while transfers run.
#[derive(Debug)]
pub struct Throttle {
    /// 0 means unlimited.
    bytes_per_sec: AtomicU64,
    next_free: Mutex<Instant>,
}

impl Default for Throttle {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Throttle {
    pub fn new(bytes_per_sec: Option<u64>) -> Self {
        Self {
            bytes_per_sec: AtomicU64::new(bytes_per_sec.unwrap_or(0)),
            next_free: Mutex::new(Instant::now()),
        }
    }

    /// `None` removes the limit. Takes effect on the next piece sent.
    pub fn set_limit(&self, bytes_per_sec: Option<u64>) {
        self.bytes_per_sec.store(bytes_per_sec.unwrap_or(0), Ordering::Relaxed);
    }

    pub fn limit(&self) -> Option<u64> {
        match self.bytes_per_sec.load(Ordering::Relaxed) {
            0 => None,
            limit => Some(limit),
        }
    }

    /// Largest piece a caller should hand over at once so the rate stays smooth.
    pub fn piece_size(&self, wanted: usize) -> usize {
        match self.limit() {
            Some(limit) => wanted.min((limit / 8).clamp(1024, 64 * 1024) as usize),
            None => wanted,
        }
    }

    /// Blocks until `bytes` may be sent. Returns false when `stop` was raised while waiting.
    pub fn consume(&self, bytes: u64, stop: &AtomicBool) -> bool {
        let Some(limit) = self.limit() else {
            return !stop.load(Ordering::Relaxed);
        };
        let now = Instant::now();
        let start = {
            let mut next_free = self.next_free.lock().unwrap_or_else(PoisonError::into_inner);
            let start = (*next_free).max(now.checked_sub(BURST).unwrap_or(now));
            *next_free = start + Duration::from_secs_f64(bytes as f64 / limit as f64);
            start
        };
        sleep_until(start, stop)
    }
}

/// Sleeps in short slices so a stop request is noticed quickly. Returns false when stopped.
pub(crate) fn sleep_until(deadline: Instant, stop: &AtomicBool) -> bool {
    loop {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        thread::sleep(remaining.min(SLEEP_SLICE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlimited_does_not_wait() {
        let throttle = Throttle::new(None);
        let started = Instant::now();
        for _ in 0..1000 {
            assert!(throttle.consume(1 << 20, &AtomicBool::new(false)));
        }
        assert!(started.elapsed() < Duration::from_millis(200));
        assert_eq!(throttle.piece_size(1 << 20), 1 << 20);
    }

    #[test]
    fn limit_paces_transfers() {
        let throttle = Throttle::new(Some(200_000));
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        // 200 kB at 200 kB/s is one second, minus the 250 ms burst allowance.
        for _ in 0..20 {
            assert!(throttle.consume(10_000, &stop));
        }
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(600), "{elapsed:?}");
        assert!(elapsed < Duration::from_millis(2500), "{elapsed:?}");
        assert_eq!(throttle.piece_size(1 << 20), 25_000);
    }

    #[test]
    fn limit_can_be_lifted_and_stop_interrupts() {
        let throttle = Throttle::new(Some(1));
        assert_eq!(throttle.limit(), Some(1));
        let stop = AtomicBool::new(false);
        assert!(throttle.consume(1, &stop));
        stop.store(true, Ordering::Relaxed);
        let started = Instant::now();
        assert!(!throttle.consume(1000, &stop));
        assert!(started.elapsed() < Duration::from_secs(1));
        throttle.set_limit(None);
        assert_eq!(throttle.limit(), None);
    }
}
