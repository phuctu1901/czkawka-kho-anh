//! The watcher's thread: owns the streams, drains their events into the per-root queues and applies what is
//! quiet. It never walks a root itself; a root that needs a full comparison gets a scan job (`start_scan`).

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

use super::{
    Msg, Watch, WatchStatus,
    debounce::{self, Debounce, Kind},
    fsevents::{self, Stream},
    lock,
    plan::{self, Action},
};
use crate::{
    db::now_local,
    library::Library,
    model::{CatchUp, IndexStage, LibraryChanged},
    scan,
};

const TICK: Duration = Duration::from_millis(200);
/// How often the roots are checked for being plugged in or out; one `stat` per root.
const ROOTS_INTERVAL: Duration = Duration::from_secs(2);
const SAFETY_NET_INTERVAL: Duration = Duration::from_secs(600);
const PERSIST_INTERVAL: Duration = Duration::from_secs(5);
const EMIT_INTERVAL: Duration = Duration::from_secs(1);

/// Why a root must be compared with the index in full.
#[derive(Clone, Copy)]
pub(super) struct Need {
    /// A scan started at or after this event id satisfies the need.
    pub(super) since: u64,
    /// The need comes from starting to watch: a scan that began earlier still helps, the events between its
    /// start and now can be replayed. Not so after lost events.
    pub(super) replayable: bool,
}

pub(super) struct Watched {
    pub(super) root: String,
    pub(super) root_path: PathBuf,
    pub(super) real_root: PathBuf,
    pub(super) device: u64,
    pub(super) generation: u64,
    /// Held for its `Drop`, which ends the notifications.
    pub(super) stream: Stream,
    pub(super) uuid: Option<String>,
    /// Highest event id received.
    pub(super) seen_id: u64,
    pub(super) saved_id: Option<u64>,
    pub(super) phase: CatchUp,
    pub(super) history_done: bool,
    pub(super) scan_needed: Option<Need>,
    pub(super) debounce: Debounce,
}

pub(super) struct Service {
    pub(super) library: Arc<Library>,
    pub(super) sender: Sender<Msg>,
    pub(super) watched: Vec<Watched>,
    pub(super) generation: u64,
    pub(super) marked_offline: HashSet<String>,
    check_roots: bool,
    launched: bool,
    roots_checked: Option<Instant>,
    safety_checked: Instant,
    persisted: Instant,
    emitted: Instant,
    outbox: LibraryChanged,
    last_change_at: Option<String>,
}

pub(super) fn start(library: &Arc<Library>) {
    let mut thread = lock(&library.watch.thread);
    if thread.is_some() {
        return;
    }
    library.watch.stop.store(false, Ordering::Release);
    let (sender, receiver) = mpsc::channel();
    *lock(&library.watch.wake) = Some(sender.clone());
    let service_library = Arc::clone(library);
    let spawned = std::thread::Builder::new()
        .name("kho-watch".to_string())
        .spawn(move || Service::new(service_library, sender).run(&receiver));
    match spawned {
        Ok(handle) => *thread = Some(handle),
        Err(e) => log::error!("Cannot start the folder watcher: {e}"),
    }
}

pub(super) fn unix_now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn merge(outbox: &mut LibraryChanged, changes: &scan::Changes) {
    outbox.added.extend(&changes.added);
    outbox.changed.extend(&changes.changed);
    outbox.removed.extend(&changes.removed);
    let removed: HashSet<i64> = outbox.removed.iter().copied().collect();
    let added: HashSet<i64> = outbox.added.iter().copied().collect();
    outbox.added.retain(|id| !removed.contains(id));
    outbox.changed.retain(|id| !removed.contains(id) && !added.contains(id));
    for ids in [&mut outbox.added, &mut outbox.changed, &mut outbox.removed] {
        ids.sort_unstable();
        ids.dedup();
    }
}

impl Service {
    fn new(library: Arc<Library>, sender: Sender<Msg>) -> Self {
        let now = Instant::now();
        let last_change_at = library.db.last_change_at().unwrap_or_default();
        Self {
            library,
            sender,
            watched: Vec::new(),
            generation: 0,
            marked_offline: HashSet::new(),
            check_roots: true,
            launched: false,
            roots_checked: None,
            safety_checked: now,
            persisted: now,
            emitted: now,
            outbox: LibraryChanged::default(),
            last_change_at,
        }
    }

    pub(super) fn watch(&self) -> &Watch {
        &self.library.watch
    }

    fn run(mut self, receiver: &Receiver<Msg>) {
        while !self.watch().stop.load(Ordering::Acquire) {
            match receiver.recv_timeout(TICK) {
                Ok(message) => {
                    self.handle(message);
                    while let Ok(message) = receiver.try_recv() {
                        self.handle(message);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.tick();
        }
        self.persist(true);
        self.emit(true);
        self.watched.clear();
        self.publish();
        *lock(&self.watch().wake) = None;
    }

    fn handle(&mut self, message: Msg) {
        let Msg::Events {
            root,
            generation,
            events,
        } = message
        else {
            self.check_roots = true;
            return;
        };
        // Events of a stream that was replaced meanwhile are dropped with it.
        let Some(watched) = self
            .watched
            .iter_mut()
            .find(|w| w.root == root && w.generation == generation)
        else {
            return;
        };
        let now = Instant::now();
        for event in &events {
            watched.seen_id = watched.seen_id.max(event.id);
            match plan::classify(&watched.root_path, &watched.real_root, event) {
                Action::File(path) => {
                    let sample = debounce::sample(&path);
                    watched.debounce.touch(path, Kind::File, now, sample);
                }
                Action::Dir(path) => watched.debounce.touch(path, Kind::Dir, now, None),
                Action::FullScan => {
                    log::warn!("{root} cannot be followed by events alone, it will be compared in full");
                    watched.scan_needed = Some(Need {
                        since: fsevents::current_event_id(),
                        replayable: false,
                    });
                    watched.phase = CatchUp::FullScan;
                }
                Action::CheckRoot => self.check_roots = true,
                Action::HistoryDone => watched.history_done = true,
                Action::Ignore => {}
            }
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.check_roots
            || self
                .roots_checked
                .is_none_or(|at| now.duration_since(at) >= ROOTS_INTERVAL)
        {
            self.check_roots = false;
            self.roots_checked = Some(now);
            self.sync_roots();
        }
        if now.duration_since(self.safety_checked) >= SAFETY_NET_INTERVAL {
            self.safety_checked = now;
            self.check_safety_net();
        }
        self.accept_scans();
        self.request_scans();
        self.apply_ready(now);
        for watched in &mut self.watched {
            if watched.phase == CatchUp::Replay && watched.history_done && watched.debounce.is_empty() {
                watched.phase = CatchUp::None;
            }
        }
        self.persist(false);
        self.emit(false);
        self.publish();
        if !self.launched {
            self.launched = true;
            // A scan runs the same follow-up when it ends; without one, work left from the last run resumes.
            if self.watched.iter().all(|w| w.scan_needed.is_none()) {
                self.follow_up(true);
            }
        }
    }

    fn apply_ready(&mut self, now: Instant) {
        if self.library.cleanup.organizing() {
            return;
        }
        for index in 0..self.watched.len() {
            let Some(watched) = self.watched.get_mut(index) else {
                continue;
            };
            // A pending full scan covers these paths; they are compared again after it, which costs nothing.
            if watched.scan_needed.is_some() || !watched.debounce.has_quiet(now) {
                continue;
            }
            if self.library.running.swap(true, Ordering::AcqRel) {
                return;
            }
            // The organizer raises its flag first and then looks at the slot; looking again after taking the
            // slot means the two never both go on.
            if self.library.cleanup.organizing() {
                self.library.running.store(false, Ordering::Release);
                return;
            }
            let ready = watched.debounce.take_ready(now, &debounce::sample);
            let root = watched.root.clone();
            // What was taken is no longer pending, however long applying it takes.
            self.publish();
            let mut files = Vec::new();
            let mut dirs = Vec::new();
            for (path, kind) in ready {
                match kind {
                    Kind::File => files.push(path),
                    Kind::Dir => dirs.push(path),
                }
            }
            let applied = if files.is_empty() && dirs.is_empty() {
                Ok(scan::Changes::default())
            } else {
                self.library.apply_watched(&root, &files, &dirs)
            };
            self.library.running.store(false, Ordering::Release);
            self.library.report(IndexStage::Idle, 0, 0);
            match applied {
                Ok(changes) if changes.is_empty() => {}
                Ok(changes) => self.applied(&root, &changes),
                Err(e) => {
                    log::error!("Cannot apply changes in {root}: {e}");
                    let Some(watched) = self.watched.get_mut(index) else {
                        continue;
                    };
                    watched.scan_needed = Some(Need {
                        since: fsevents::current_event_id(),
                        replayable: false,
                    });
                    watched.phase = CatchUp::FullScan;
                }
            }
        }
    }

    fn applied(&mut self, root: &str, changes: &scan::Changes) {
        log::info!(
            "{root}: {} added, {} changed, {} removed",
            changes.added.len(),
            changes.changed.len(),
            changes.removed.len()
        );
        merge(&mut self.outbox, changes);
        let at = now_local();
        if let Err(e) = self.library.db.set_last_change_at(&at) {
            log::warn!("Cannot record the time of the last change: {e}");
        }
        self.last_change_at = Some(at);
        self.follow_up(!changes.stored.is_empty());
    }

    /// What follows new index content: AI analysis of new pictures, then the automatic backup.
    fn follow_up(&self, new_pictures: bool) {
        if new_pictures && self.library.ml.models_ready() {
            self.library.start_ml();
        }
        self.library.maybe_auto_backup();
    }

    /// Saves how far `watched` got, unless something is still queued or being caught up with. Returns whether
    /// the position was saved.
    pub(super) fn save_position(&self, watched: &Watched) -> bool {
        if watched.phase != CatchUp::None || watched.scan_needed.is_some() || !watched.debounce.is_empty() {
            return false;
        }
        let saved = self
            .library
            .db
            .save_watch_position(&watched.root, watched.uuid.as_deref(), watched.seen_id);
        if let Err(e) = &saved {
            log::warn!("Cannot save the watch position of {}: {e}", watched.root);
        }
        saved.is_ok()
    }

    /// Saves, per root, the last event whose changes are in the index. Only when nothing is queued: every event
    /// up to the highest one received has then been applied.
    fn persist(&mut self, force: bool) {
        if !force && self.persisted.elapsed() < PERSIST_INTERVAL {
            return;
        }
        self.persisted = Instant::now();
        let saved: Vec<usize> = self
            .watched
            .iter()
            .enumerate()
            .filter(|(_, watched)| watched.saved_id != Some(watched.seen_id) && self.save_position(watched))
            .map(|(index, _)| index)
            .collect();
        for index in saved {
            if let Some(watched) = self.watched.get_mut(index) {
                watched.saved_id = Some(watched.seen_id);
            }
        }
    }

    fn emit(&mut self, force: bool) {
        let empty = self.outbox.added.is_empty() && self.outbox.changed.is_empty() && self.outbox.removed.is_empty();
        if empty || (!force && self.emitted.elapsed() < EMIT_INTERVAL) {
            return;
        }
        self.emitted = Instant::now();
        let changed = std::mem::take(&mut self.outbox);
        if let Some(listener) = lock(&self.watch().listener).as_ref() {
            listener(&changed);
        }
    }

    fn publish(&self) {
        let catch_up = if self.watched.iter().any(|w| w.phase == CatchUp::FullScan) {
            CatchUp::FullScan
        } else if self.watched.iter().any(|w| w.phase == CatchUp::Replay) {
            CatchUp::Replay
        } else {
            CatchUp::None
        };
        let status = WatchStatus {
            watching: self.watched.iter().map(|w| w.root.clone()).collect(),
            pending: self.watched.iter().map(|w| w.debounce.len() as u64).sum(),
            last_change_at: self.last_change_at.clone(),
            catch_up,
        };
        let changed = {
            let mut current = lock(&self.watch().status);
            let changed = *current != status;
            *current = status;
            changed
        };
        if changed {
            self.library.notify();
        }
    }
}
