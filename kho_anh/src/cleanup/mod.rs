//! "Dọn dẹp": exact duplicates, similar pictures, broken pictures with their good copies, and sorting the
//! library into dated folders. One job at a time, stoppable, stepping aside for interactive requests.
//!
//! Nothing here deletes a file. The first three tools only store what they found; the user trashes assets
//! through the app trash. Organizing is the one action that moves library files, through `czkawka_core`'s
//! journaled mover, and it excludes scans, imports, backups and the AI job while it runs.

mod broken;
mod duplicates;
mod groups;
pub mod organize;
mod similar;
#[cfg(test)]
mod tests;
pub mod types;

use std::{
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use self::types::{CleanupOptions, CleanupStatus, CleanupTool};
use crate::{
    db::Db,
    error::{KhoError, KhoResult},
    library::Library,
};

const STATUS_INTERVAL: Duration = Duration::from_millis(200);
const QUIET_STEP: Duration = Duration::from_millis(100);
/// Error lines kept in the status; the rest is only logged.
pub const MAX_STATUS_ERRORS: usize = 50;

pub type CleanupListener = Box<dyn Fn(&CleanupStatus) + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn message(text: &str) -> KhoError {
    KhoError::Message(text.to_string())
}

#[derive(Default)]
struct Published {
    status: CleanupStatus,
    last_sent: Option<Instant>,
}

/// State of the cleanup job; the status of the last run stays until the next one starts.
#[derive(Default)]
pub struct Cleanup {
    running: AtomicBool,
    /// Library files are being moved (organize or its undo): scans, imports, backups and the AI job wait.
    organizing: AtomicBool,
    stop: Arc<AtomicBool>,
    published: Mutex<Published>,
    listener: Mutex<Option<CleanupListener>>,
    /// The last organize plan, applied by `organize_apply`.
    plan: Mutex<Option<organize::Planned>>,
}

impl Cleanup {
    pub fn set_listener(&self, listener: CleanupListener) {
        *lock(&self.listener) = Some(listener);
    }

    pub fn organizing(&self) -> bool {
        self.organizing.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn set_organizing(&self, organizing: bool) {
        self.organizing.store(organizing, Ordering::Release);
    }

    /// Asks the running job to stop at its next file.
    pub fn request_stop(&self) {
        if self.running.load(Ordering::Acquire) {
            self.stop.store(true, Ordering::Release);
        }
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Changes the status and tells the listener: always when `force`d, otherwise at most every 200 ms.
    fn update(&self, change: impl FnOnce(&mut CleanupStatus), force: bool) {
        let due = {
            let mut published = lock(&self.published);
            change(&mut published.status);
            let due = force || published.last_sent.is_none_or(|at| at.elapsed() >= STATUS_INTERVAL);
            if due {
                published.last_sent = Some(Instant::now());
            }
            due.then(|| published.status.clone())
        };
        if let Some(status) = due
            && let Some(listener) = lock(&self.listener).as_ref()
        {
            listener(&status);
        }
    }

    /// A new stage with `total` items (and bytes) ahead.
    fn stage(&self, stage: &'static str, total: u64, total_bytes: u64) {
        self.update(
            |status| {
                status.stage = stage;
                status.done = 0;
                status.total = total;
                status.done_bytes = 0;
                status.total_bytes = total_bytes;
            },
            true,
        );
    }

    fn progress(&self, done: u64, done_bytes: u64) {
        self.update(
            |status| {
                status.done = done;
                status.done_bytes = done_bytes;
            },
            false,
        );
    }

    fn add_error(&self, error: String) {
        log::warn!("Cleanup: {error}");
        self.update(
            |status| {
                status.error_count += 1;
                if status.errors.len() < MAX_STATUS_ERRORS {
                    status.errors.push(error);
                }
            },
            false,
        );
    }
}

/// Tells which indexed files can be read now: not marked offline and below a library root that is mounted.
/// The index only learns about an unplugged drive at the next scan.
pub(crate) struct Reachable {
    roots: Vec<String>,
}

impl Reachable {
    pub fn new(db: &Db) -> KhoResult<Self> {
        Ok(Self {
            roots: db
                .roots()?
                .iter()
                .filter(|root| Path::new(root).is_dir())
                .map(|root| format!("{}/", root.trim_end_matches('/')))
                .collect(),
        })
    }

    pub fn online(&self, path: &str, marked_offline: bool) -> bool {
        !marked_offline && self.roots.iter().any(|root| path.starts_with(root.as_str()))
    }
}

impl Library {
    pub fn cleanup_status(&self) -> KhoResult<CleanupStatus> {
        let mut status = lock(&self.cleanup.published).status.clone();
        status.finished_at = self.db.cleanup_finished_at()?;
        Ok(status)
    }

    /// Takes the job slot for `tool` and resets the status.
    fn begin_cleanup(&self, tool: CleanupTool, stage: &'static str) -> KhoResult<()> {
        if self.cleanup.running.swap(true, Ordering::AcqRel) {
            return Err(message(
                "Đang chạy một công cụ dọn dẹp khác, hãy đợi xong hoặc dừng nó trước",
            ));
        }
        self.cleanup.stop.store(false, Ordering::Release);
        let finished_at = self.db.cleanup_finished_at().unwrap_or_default();
        self.cleanup.update(
            |status| {
                *status = CleanupStatus {
                    running: true,
                    tool: Some(tool),
                    stage,
                    finished_at,
                    ..CleanupStatus::default()
                };
            },
            true,
        );
        Ok(())
    }

    /// Releases the job slot. A job that ran to the end without being stopped records when it finished.
    fn end_cleanup(&self, tool: CleanupTool, outcome: &KhoResult<()>, record_finish: bool) {
        let stopped = self.cleanup.stopping();
        match outcome {
            Ok(()) if stopped => log::info!("Cleanup {} stopped", tool.as_str()),
            Ok(()) => {
                log::info!("Cleanup {} finished", tool.as_str());
                if record_finish && let Err(e) = self.db.set_cleanup_finished(tool, &crate::db::now_local()) {
                    log::warn!("Cannot record the end of the cleanup job: {e}");
                }
            }
            Err(e) => self.cleanup.add_error(e.to_string()),
        }
        let finished_at = self.db.cleanup_finished_at().unwrap_or_default();
        self.cleanup.organizing.store(false, Ordering::Release);
        self.cleanup.running.store(false, Ordering::Release);
        self.cleanup.update(
            |status| {
                status.running = false;
                status.stage = "idle";
                status.stopped = stopped;
                status.last_error = match status.errors.first() {
                    Some(first) if status.error_count == 1 => Some(first.clone()),
                    Some(first) => Some(format!("{} lỗi, ví dụ: {first}", status.error_count)),
                    None => None,
                };
                status.finished_at = finished_at;
            },
            true,
        );
    }

    /// Starts `tool` in the background; refused while another cleanup job runs.
    pub fn cleanup_start(self: &Arc<Self>, tool: CleanupTool, options: CleanupOptions) -> KhoResult<()> {
        let stage = match tool {
            CleanupTool::Duplicates | CleanupTool::Similar => "hashing",
            CleanupTool::Broken => "checking",
            CleanupTool::Organize => {
                return Err(message("Sắp xếp thư mục cần xem trước kế hoạch rồi mới áp dụng"));
            }
        };
        self.begin_cleanup(tool, stage)?;
        self.spawn_cleanup(tool, move |library| match tool {
            CleanupTool::Duplicates => library.run_duplicates(),
            CleanupTool::Similar => library.run_similar(options.similarity.unwrap_or_default()),
            CleanupTool::Broken => library.run_broken(),
            CleanupTool::Organize => Ok(()),
        })
    }

    /// Runs `work` on the cleanup thread. Expects the job slot to be taken and releases it.
    fn spawn_cleanup(
        self: &Arc<Self>,
        tool: CleanupTool,
        work: impl FnOnce(&Self) -> KhoResult<()> + Send + 'static,
    ) -> KhoResult<()> {
        let library = Arc::clone(self);
        let spawned = thread::Builder::new().name("kho-cleanup".to_string()).spawn(move || {
            let _activity = crate::activity::Activity::begin("Cleaning up the photo library");
            let started = Instant::now();
            let outcome = work(&library);
            log::info!("Cleanup {} took {:?}", tool.as_str(), started.elapsed());
            library.end_cleanup(tool, &outcome, true);
        });
        if let Err(e) = spawned {
            self.end_cleanup(tool, &Ok(()), false);
            return Err(KhoError::Message(format!("Không khởi động được công cụ dọn dẹp: {e}")));
        }
        Ok(())
    }

    /// Blocks a cleanup worker while the user waits for pictures from the library drive.
    fn cleanup_wait_for_quiet(&self) {
        while self.priority.busy() && !self.cleanup.stopping() {
            thread::sleep(QUIET_STEP);
        }
    }

    /// Runs `work` for every item on the background pool, in order, until the job is stopped. Each item first
    /// lets interactive requests through: the workers read the library drive.
    fn cleanup_for_each<T: Sync>(&self, items: &[T], work: impl Fn(&T) + Sync) {
        let next = AtomicUsize::new(0);
        self.background.scope(|scope| {
            for _ in 0..self.background.current_num_threads() {
                scope.spawn(|_| {
                    while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                        self.cleanup_wait_for_quiet();
                        if self.cleanup.stopping() {
                            break;
                        }
                        work(item);
                    }
                });
            }
        });
    }
}
