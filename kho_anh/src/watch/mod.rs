//! Follows the library folders while the app runs, so the index always knows what changed on disk.
//!
//! One `FSEvents` stream per reachable root reports paths; they wait in a queue until quiet, then exactly those
//! paths are compared with the index by size and modification time (`scan::reconcile`). What changed while
//! nobody was watching is learned by replaying the system's event history from the last applied event id, or,
//! when that history cannot be trusted, by a full comparison of the root (`plan::start`).
//!
//! Measured on macOS 27 with disk images: an APFS volume keeps its history across unmounts, so replay works
//! after the drive was unplugged. An exFAT volume keeps it only while mounted (a restart of the app replays),
//! and gets a new history id at every mount, so plugging it in always means a full comparison. A volume
//! mounted hidden (`nobrowse`) has no history at all. The app runs its streams with "ignore self", so its own
//! imports, organizer moves and trash operations are never reported back to it.

mod debounce;
#[cfg(target_os = "macos")]
mod fsevents;
#[cfg(target_os = "macos")]
mod plan;
#[cfg(target_os = "macos")]
mod roots;
#[cfg(target_os = "macos")]
mod service;
#[cfg(test)]
mod tests;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::Sender,
    },
    thread::JoinHandle,
    time::Duration,
};

use crate::{
    error::KhoResult,
    library::Library,
    model::{CatchUp, LibraryChanged},
    scan::{self, Changes},
};

/// A reported file is indexed once its size and modification time stood still this long.
const SETTLE: Duration = Duration::from_secs(2);

pub type ChangeListener = Box<dyn Fn(&LibraryChanged) + Send + Sync>;

/// The part of `IndexStatus` the watcher owns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WatchStatus {
    pub watching: Vec<String>,
    pub pending: u64,
    pub last_change_at: Option<String>,
    pub catch_up: CatchUp,
}

/// A finished scan: the roots walked to the end and the system's event id when it started. Every change up to
/// that event is in the index.
pub(crate) struct ScanDone {
    pub walked: Vec<String>,
    pub event_id: u64,
}

pub(crate) enum Msg {
    #[cfg(target_os = "macos")]
    Events {
        root: String,
        generation: u64,
        events: Vec<fsevents::Event>,
    },
    Wake,
}

pub struct Watch {
    status: Mutex<WatchStatus>,
    listener: Mutex<Option<ChangeListener>>,
    stop: AtomicBool,
    thread: Mutex<Option<JoinHandle<()>>>,
    wake: Mutex<Option<Sender<Msg>>>,
    finished: Mutex<Vec<ScanDone>>,
    settle_ms: AtomicU64,
    ignore_self: AtomicBool,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            status: Mutex::default(),
            listener: Mutex::default(),
            stop: AtomicBool::new(false),
            thread: Mutex::default(),
            wake: Mutex::default(),
            finished: Mutex::default(),
            settle_ms: AtomicU64::new(SETTLE.as_millis() as u64),
            ignore_self: AtomicBool::new(true),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Watch {
    pub fn status(&self) -> WatchStatus {
        lock(&self.status).clone()
    }

    pub fn set_listener(&self, listener: ChangeListener) {
        *lock(&self.listener) = Some(listener);
    }

    /// Tells the UI about index changes made outside the watcher (uploads from the phone).
    pub(crate) fn announce(&self, changed: &LibraryChanged) {
        if let Some(listener) = lock(&self.listener).as_ref() {
            listener(changed);
        }
    }

    /// For tests: a shorter settle time, and whether changes made by this process are reported.
    pub fn configure(&self, settle: Duration, ignore_self: bool) {
        self.settle_ms.store(settle.as_millis() as u64, Ordering::Release);
        self.ignore_self.store(ignore_self, Ordering::Release);
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.wake();
    }

    /// Makes the watcher look at the configured roots now instead of at its next periodic check.
    pub fn wake(&self) {
        if let Some(sender) = lock(&self.wake).as_ref() {
            // The watcher has gone when this fails; there is nobody to wake.
            let _ = sender.send(Msg::Wake);
        }
    }

    /// The system's event id now; a scan started after this sees every earlier change.
    pub(crate) fn event_id_now() -> u64 {
        #[cfg(target_os = "macos")]
        {
            fsevents::current_event_id()
        }
        #[cfg(not(target_os = "macos"))]
        {
            0
        }
    }

    pub(crate) fn scan_finished(&self, done: ScanDone) {
        lock(&self.finished).push(done);
        self.wake();
    }
}

impl Library {
    /// Starts following the library folders. A root that needs it is scanned in full first; the others only
    /// replay what the system recorded since the app last ran.
    pub fn start_watching(self: &Arc<Self>) {
        #[cfg(target_os = "macos")]
        service::start(self);
        #[cfg(not(target_os = "macos"))]
        self.start_index();
    }

    /// Stops the watcher and waits for it; its position in the event history is saved.
    pub fn stop_watching(&self) {
        self.watch.request_stop();
        let thread = lock(&self.watch.thread).take();
        if let Some(thread) = thread
            && thread.join().is_err()
        {
            log::error!("The folder watcher panicked");
        }
    }

    /// Compares `files` and everything under `dirs` with the index, then makes thumbnails for what is new. The
    /// caller holds the scan slot (`running`).
    pub(crate) fn apply_watched(&self, root: &str, files: &[PathBuf], dirs: &[PathBuf]) -> KhoResult<Changes> {
        let changes = self.background.install(|| {
            scan::reconcile(&self.db, Path::new(root), files, dirs, &|stage, done, total| {
                self.priority.yield_to_interactive();
                self.report(stage, done, total);
            })
        })?;
        if !changes.moves.is_empty() {
            // A file that only moved is not uploaded again: its backup record follows it.
            let mut backup = self.backup_moves();
            for (from, to) in &changes.moves {
                if let Some(backup) = backup.as_mut() {
                    backup.note(from, to);
                }
                self.wifi_note_move(Path::new(from), Path::new(to));
            }
            self.backup_moves_done(backup);
        }
        if !changes.is_empty() {
            self.ml.forget_embeddings();
        }
        if !changes.stored.is_empty() {
            self.make_thumbs(&self.db.pending_thumbs_of(&changes.stored)?);
        }
        Ok(changes)
    }
}
