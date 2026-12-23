//! Holds reported paths back until they are quiet: a file being copied in arrives as many events and must not
//! be indexed half-written.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Size and modification time in nanoseconds; `None` when there is no such file.
pub type Sample = Option<(u64, i64)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    /// A folder to compare with the index as a whole.
    Dir,
}

/// A queue that never goes quiet (a long copy) still lets settled paths through after this many settle times.
const MAX_HOLD_SETTLES: u32 = 5;

struct Entry {
    kind: Kind,
    first_event: Instant,
    last_event: Instant,
    sample: Sample,
}

pub struct Debounce {
    settle: Duration,
    entries: HashMap<PathBuf, Entry>,
}

impl Debounce {
    pub fn new(settle: Duration) -> Self {
        Self {
            settle,
            entries: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether paths may leave the queue at `now`: the whole queue was quiet for the settle time, so the two
    /// paths of a move leave together and the file keeps its row, or something has waited too long for that.
    fn open(&self, now: Instant) -> bool {
        let since = |at: Instant| now.saturating_duration_since(at);
        let quiet = self
            .entries
            .values()
            .all(|entry| since(entry.last_event) >= self.settle);
        quiet
            || self
                .entries
                .values()
                .any(|entry| since(entry.first_event) >= self.settle * MAX_HOLD_SETTLES)
    }

    /// True when `take_ready` is worth calling.
    pub fn has_quiet(&self, now: Instant) -> bool {
        !self.entries.is_empty() && self.open(now)
    }

    /// Notes an event for `path` seen at `now`, with the file's state at that moment.
    pub fn touch(&mut self, path: PathBuf, kind: Kind, now: Instant, sample: Sample) {
        let entry = self.entries.entry(path).or_insert(Entry {
            kind,
            first_event: now,
            last_event: now,
            sample,
        });
        if kind == Kind::Dir {
            entry.kind = Kind::Dir;
        }
        entry.last_event = now;
        entry.sample = sample;
    }

    /// Removes and returns the paths without an event for the settle time whose size and modification time
    /// are still what they were at the last event. A file that moved meanwhile waits another round, and with
    /// it the rest of the queue.
    pub fn take_ready(&mut self, now: Instant, stat: &dyn Fn(&Path) -> Sample) -> Vec<(PathBuf, Kind)> {
        if !self.open(now) {
            return Vec::new();
        }
        let mut ready = Vec::new();
        for (path, entry) in &mut self.entries {
            if now.saturating_duration_since(entry.last_event) < self.settle {
                continue;
            }
            if entry.kind == Kind::File {
                let current = stat(path);
                if current != entry.sample {
                    entry.sample = current;
                    entry.last_event = now;
                    continue;
                }
            }
            ready.push((path.clone(), entry.kind));
        }
        for (path, _) in &ready {
            self.entries.remove(path);
        }
        ready.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        ready
    }
}

/// Size and modification time of a regular file.
pub fn sample(path: &Path) -> Sample {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| i64::try_from(since.as_nanos()).unwrap_or(i64::MAX));
    Some((metadata.len(), mtime))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const SETTLE: Duration = Duration::from_secs(2);

    #[test]
    fn a_path_is_ready_only_after_the_settle_time_without_events() {
        let mut debounce = Debounce::new(SETTLE);
        let start = Instant::now();
        let stat = |_: &Path| Some((10, 1));
        debounce.touch("/lib/a.jpg".into(), Kind::File, start, Some((10, 1)));
        assert!(
            debounce
                .take_ready(start + Duration::from_millis(1900), &stat)
                .is_empty()
        );
        debounce.touch(
            "/lib/a.jpg".into(),
            Kind::File,
            start + Duration::from_secs(1),
            Some((10, 1)),
        );
        assert!(
            debounce
                .take_ready(start + Duration::from_millis(2900), &stat)
                .is_empty()
        );
        assert_eq!(debounce.len(), 1);
        let ready = debounce.take_ready(start + Duration::from_secs(3), &stat);
        assert_eq!(ready, [(PathBuf::from("/lib/a.jpg"), Kind::File)]);
        assert!(debounce.is_empty());
    }

    /// A copy whose writes pause for longer than the settle time is still not taken half-written.
    #[test]
    fn a_file_that_grew_since_its_last_event_waits_another_round() {
        let mut debounce = Debounce::new(SETTLE);
        let start = Instant::now();
        let size = Cell::new(500);
        let stat = |_: &Path| Some((size.get(), 1));
        debounce.touch("/lib/big.mov".into(), Kind::File, start, Some((100, 1)));
        assert!(debounce.take_ready(start + Duration::from_secs(2), &stat).is_empty());
        size.set(900);
        assert!(debounce.take_ready(start + Duration::from_secs(4), &stat).is_empty());
        assert!(debounce.take_ready(start + Duration::from_secs(5), &stat).is_empty());
        assert_eq!(debounce.take_ready(start + Duration::from_secs(6), &stat).len(), 1);
    }

    /// The two paths of a move can arrive in different event batches; the old one must not leave alone, or the
    /// row would be dropped before the new path shows where the file went.
    #[test]
    fn both_paths_of_a_move_leave_the_queue_together() {
        let mut debounce = Debounce::new(SETTLE);
        let start = Instant::now();
        let stat = |path: &Path| (path == Path::new("/lib/new.jpg")).then_some((10, 1));
        debounce.touch("/lib/old.jpg".into(), Kind::File, start, None);
        debounce.touch(
            "/lib/new.jpg".into(),
            Kind::File,
            start + Duration::from_millis(300),
            Some((10, 1)),
        );
        assert!(!debounce.has_quiet(start + SETTLE));
        assert!(debounce.take_ready(start + SETTLE, &stat).is_empty());
        let ready = debounce.take_ready(start + SETTLE + Duration::from_millis(300), &stat);
        assert_eq!(
            ready,
            [
                (PathBuf::from("/lib/new.jpg"), Kind::File),
                (PathBuf::from("/lib/old.jpg"), Kind::File)
            ]
        );
    }

    /// A copy of many files keeps the queue busy for minutes; what has settled is not held back forever.
    #[test]
    fn a_queue_that_never_goes_quiet_still_lets_settled_paths_through() {
        let mut debounce = Debounce::new(SETTLE);
        let start = Instant::now();
        let stat = |_: &Path| Some((10, 1));
        debounce.touch("/lib/first.jpg".into(), Kind::File, start, Some((10, 1)));
        for second in 1..=10 {
            let now = start + Duration::from_secs(second);
            debounce.touch(format!("/lib/{second}.jpg").into(), Kind::File, now, Some((10, 1)));
            let ready = debounce.take_ready(now, &stat);
            if second < 10 {
                assert!(ready.is_empty(), "second {second}");
            } else {
                // Everything older than the settle time, not the files still arriving.
                assert_eq!(ready.len(), 9);
                assert_eq!(debounce.len(), 2);
            }
        }
    }

    #[test]
    fn a_folder_event_wins_over_a_file_event_for_the_same_path() {
        let mut debounce = Debounce::new(SETTLE);
        let start = Instant::now();
        debounce.touch("/lib/trip".into(), Kind::Dir, start, None);
        debounce.touch("/lib/trip".into(), Kind::File, start, None);
        let ready = debounce.take_ready(start + SETTLE, &|_| None);
        assert_eq!(ready, [(PathBuf::from("/lib/trip"), Kind::Dir)]);
    }
}
