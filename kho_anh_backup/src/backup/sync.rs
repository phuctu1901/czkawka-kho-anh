//! Coordination between the worker threads of a backup run.

use std::{
    collections::HashSet,
    sync::{
        Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::keys::ObjectId;

const WAIT_SLICE: Duration = Duration::from_millis(200);

/// Caps the bytes of ciphertext sitting in the cache directory at once.
pub(crate) struct TempBudget {
    limit: u64,
    used: Mutex<u64>,
    freed: Condvar,
}

pub(crate) struct Reservation<'a> {
    budget: &'a TempBudget,
    bytes: u64,
}

impl TempBudget {
    pub fn new(limit: u64) -> Self {
        Self {
            limit,
            used: Mutex::new(0),
            freed: Condvar::new(),
        }
    }

    /// Waits until `bytes` fit. A file larger than the whole budget is admitted alone, so one
    /// huge video cannot block the run. `None` when stopped while waiting.
    pub fn reserve(&self, bytes: u64, stop: &AtomicBool) -> Option<Reservation<'_>> {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        while *used > 0 && *used + bytes > self.limit {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            used = self
                .freed
                .wait_timeout(used, WAIT_SLICE)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        *used += bytes;
        Some(Reservation { budget: self, bytes })
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        *self.budget.used.lock().unwrap_or_else(PoisonError::into_inner) -= self.bytes;
        self.budget.freed.notify_all();
    }
}

/// Makes sure one object is uploaded by one worker at a time, so identical files found
/// concurrently become one object.
#[derive(Default)]
pub(crate) struct Claims {
    held: Mutex<HashSet<ObjectId>>,
    released: Condvar,
}

pub(crate) struct Claim<'a> {
    claims: &'a Claims,
    object_id: ObjectId,
}

impl Claims {
    /// Waits for exclusive use of the object. `None` when stopped while waiting.
    pub fn claim(&self, object_id: &ObjectId, stop: &AtomicBool) -> Option<Claim<'_>> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        while held.contains(object_id) {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            held = self
                .released
                .wait_timeout(held, WAIT_SLICE)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        held.insert(object_id.clone());
        Some(Claim {
            claims: self,
            object_id: object_id.clone(),
        })
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.claims
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.object_id);
        self.claims.released.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::atomic::AtomicU64, thread, time::Instant};

    use super::*;

    #[test]
    fn budget_bounds_concurrent_reservations() {
        let budget = TempBudget::new(100);
        let stop = AtomicBool::new(false);
        let peak = AtomicU64::new(0);
        let current = AtomicU64::new(0);
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..20 {
                        let _reservation = budget.reserve(40, &stop).unwrap();
                        let now = current.fetch_add(40, Ordering::SeqCst) + 40;
                        peak.fetch_max(now, Ordering::SeqCst);
                        thread::sleep(Duration::from_micros(200));
                        current.fetch_sub(40, Ordering::SeqCst);
                    }
                });
            }
        });
        assert!(
            peak.load(Ordering::SeqCst) <= 100,
            "peak {}",
            peak.load(Ordering::SeqCst)
        );
        assert_eq!(*budget.used.lock().unwrap(), 0);
    }

    #[test]
    fn oversized_file_is_admitted_alone_and_stop_ends_the_wait() {
        let budget = TempBudget::new(100);
        let stop = AtomicBool::new(false);
        let huge = budget.reserve(1000, &stop).unwrap();
        stop.store(true, Ordering::Relaxed);
        let started = Instant::now();
        assert!(budget.reserve(1, &stop).is_none());
        assert!(started.elapsed() < Duration::from_secs(1));
        drop(huge);
        stop.store(false, Ordering::Relaxed);
        assert!(budget.reserve(1, &stop).is_some());
    }

    #[test]
    fn claim_is_exclusive_per_object() {
        let claims = Claims::default();
        let stop = AtomicBool::new(false);
        let a = ObjectId::parse(&"a".repeat(64)).unwrap();
        let b = ObjectId::parse(&"b".repeat(64)).unwrap();
        let first = claims.claim(&a, &stop).unwrap();
        assert!(claims.claim(&b, &stop).is_some(), "other objects are independent");
        thread::scope(|scope| {
            let waiter = scope.spawn(|| claims.claim(&a, &stop).is_some());
            thread::sleep(Duration::from_millis(50));
            assert!(!waiter.is_finished());
            drop(first);
            assert!(waiter.join().unwrap());
        });
    }
}
