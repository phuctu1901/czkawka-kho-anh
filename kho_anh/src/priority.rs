//! Interactive requests first: the library drive (often a slow USB disk) serves the picture the user waits for
//! before background thumbnail, scan and AI work touches it again.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

/// Background work waits this long after the last interactive request.
const QUIET: Duration = Duration::from_millis(1500);
const STEP: Duration = Duration::from_millis(100);

pub struct Priority {
    epoch: Instant,
    /// Milliseconds since `epoch` plus one of the last interactive request; 0 when there was none.
    last_interactive: AtomicU64,
}

impl Default for Priority {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            last_interactive: AtomicU64::new(0),
        }
    }
}

impl Priority {
    fn now(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX - 1) + 1
    }

    /// Called when the UI waits for something read from the library drive.
    pub fn interactive(&self) {
        self.last_interactive.store(self.now(), Ordering::Relaxed);
    }

    pub fn busy(&self) -> bool {
        let last = self.last_interactive.load(Ordering::Relaxed);
        last != 0 && self.now().saturating_sub(last) < QUIET.as_millis() as u64
    }

    /// Blocks a background worker while the user is waiting for pictures.
    pub fn yield_to_interactive(&self) {
        while self.busy() {
            thread::sleep(STEP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_waits_until_interactive_requests_calm_down() {
        let priority = Priority::default();
        assert!(!priority.busy());
        priority.yield_to_interactive();
        priority.interactive();
        assert!(priority.busy());
        let started = Instant::now();
        priority.yield_to_interactive();
        let waited = started.elapsed();
        assert!(waited + STEP >= QUIET && waited < QUIET + 4 * STEP, "{waited:?}");
        assert!(!priority.busy());
    }

    /// Latency of preview requests while thumbnails are generated in the background, with the old scheduling
    /// (unordered, half the cores, no yielding) and the current one. `KHO_ANH_BENCH_DIR` holds `photo-4032.heic`.
    #[test]
    #[ignore = "benchmark, run with --ignored --nocapture"]
    #[expect(clippy::print_stdout, reason = "benchmark output")]
    fn interactive_latency_under_background_load() {
        use rayon::prelude::*;

        use crate::{library::Library, media, media::Variant, scan::tests::TestLibrary};

        let dir = std::env::var("KHO_ANH_BENCH_DIR").expect("KHO_ANH_BENCH_DIR");
        let test = TestLibrary::new();
        for i in 0..80 {
            std::fs::copy(
                format!("{dir}/photo-4032.heic"),
                test.root.join(format!("p{i:02}.heic")),
            )
            .unwrap();
        }
        test.scan();
        let library = Library::open(&test.dir.path().join("data"), &test.dir.path().join("cache")).unwrap();
        let ids: Vec<i64> = (0..80).map(|i| test.id_of(&format!("p{i:02}.heic"))).collect();
        let measure = |set: &[i64]| -> Vec<Duration> {
            set.iter()
                .map(|&id| {
                    let started = Instant::now();
                    library.rendition(id, Variant::Preview).unwrap();
                    started.elapsed()
                })
                .collect()
        };
        let report = |name: &str, times: &[Duration]| {
            let mut sorted = times.to_vec();
            sorted.sort();
            let mean = times.iter().sum::<Duration>() / times.len() as u32;
            println!(
                "{name:<34} mean {mean:>9.1?}  median {:>9.1?}  max {:>9.1?}",
                sorted[sorted.len() / 2],
                sorted[sorted.len() - 1]
            );
        };
        report("idle", &measure(&ids[0..8]));

        let cores = std::thread::available_parallelism().unwrap().get();
        let old_pool = rayon::ThreadPoolBuilder::new().num_threads(cores / 2).build().unwrap();
        let files: Vec<_> = ids.iter().map(|&id| test.db.asset_file(id).unwrap()).collect();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                old_pool.install(|| {
                    files
                        .par_iter()
                        .for_each(|file| drop(media::render(file, Variant::Thumb)));
                });
            });
            thread::sleep(Duration::from_millis(300));
            report("old: unordered, cores/2, no yield", &measure(&ids[8..16]));
        });

        std::thread::scope(|scope| {
            scope.spawn(|| library.pregenerate_thumbs().unwrap());
            thread::sleep(Duration::from_millis(300));
            report("new: ordered, 3 threads, yielding", &measure(&ids[16..24]));
        });
    }
}
