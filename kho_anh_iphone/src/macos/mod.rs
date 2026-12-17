//! The real device layer, on top of `ImageCaptureCore`.
//!
//! Threading. The framework delivers every device and browser callback on the main thread, so all of its
//! objects are created and used there (`main_thread.rs`); nothing Objective-C ever leaves that thread. Callers
//! on other threads talk to it in two ways only: closures queued on the main dispatch queue, and the
//! mutex-protected [`Shared`] state the callbacks fill, with a condition variable to wait on. Download results
//! and progress come back over a channel.

mod catalog;
mod convert;
mod delegate;
mod main_thread;
mod shared;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_core_foundation::CFRunLoop;

use self::shared::{ActiveDownload, DownloadEvent, Session, Shared};
use crate::{DeviceItem, PhoneDevice, PhoneError, PhoneSource};

/// How often blocked callers look at the cancel flag.
const POLL_INTERVAL: Duration = Duration::from_millis(200);
/// A device that shows no sign of life for this long while listing is given up on.
const LIST_SILENCE_TIMEOUT: Duration = Duration::from_secs(120);
/// Last resort for a download that neither progresses nor ends (unplugging is noticed much sooner).
const DOWNLOAD_SILENCE_TIMEOUT: Duration = Duration::from_secs(300);
/// How long a cancelled download may take to confirm before the caller stops waiting.
const CANCEL_GRACE: Duration = Duration::from_secs(10);

static RUNNING: AtomicBool = AtomicBool::new(false);
static NEXT_DOWNLOAD_TOKEN: AtomicUsize = AtomicUsize::new(1);

/// Queues `action` on the main thread; it runs once the main run loop gets to it.
fn on_main_thread(action: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || match MainThreadMarker::new() {
        Some(mtm) => action(mtm),
        None => log::error!("The main dispatch queue ran off the main thread"),
    });
}

fn ensure_off_main_thread() -> Result<(), PhoneError> {
    if MainThreadMarker::new().is_some() {
        return Err(PhoneError::CalledOnMainThread);
    }
    Ok(())
}

/// Runs the main run loop forever. For command-line programs, whose main thread has nothing else to do; an app
/// with a UI already runs one.
pub fn run_main_loop() {
    CFRunLoop::run();
}

/// Cameras connected to this Mac by USB, iPhones first of all.
///
/// # Threading
///
/// - The process' main thread must run a run loop (`AppKit`, Tauri and `run_main_loop` all do). The device
///   browser lives there; this type puts it there itself, so [`start`](Self::start) may be called from any
///   thread, the main one included.
/// - [`devices`](PhoneSource::devices) and [`subscribe`](Self::subscribe) never block and may be called
///   anywhere.
/// - [`list_items`](PhoneSource::list_items) and [`download`](PhoneSource::download) (so also
///   [`Importer`](crate::Importer)) wait for the main thread and fail with
///   [`PhoneError::CalledOnMainThread`] when called on it.
/// - One download runs at a time; a second concurrent call replaces the first, which then times out.
///
/// A session is opened on every device as soon as it appears, asking for original files (HEIC, HEVC) instead of
/// converted ones. Dropping the source closes the sessions and stops the browser. Only one source can exist
/// per process.
pub struct ImageCaptureSource {
    shared: Arc<Shared>,
}

impl ImageCaptureSource {
    pub fn start() -> Result<Self, PhoneError> {
        if RUNNING.swap(true, Ordering::SeqCst) {
            return Err(PhoneError::AlreadyRunning);
        }
        let shared = Arc::new(Shared::default());
        let for_main = Arc::clone(&shared);
        on_main_thread(move |mtm| main_thread::start_browser(mtm, for_main));
        Ok(Self { shared })
    }

    /// The device list after every change: plugged, unplugged, locked, unlocked, catalog ready.
    pub fn subscribe(&self) -> Receiver<Vec<PhoneDevice>> {
        let (sender, receiver) = mpsc::channel();
        self.shared.subscribe(sender);
        receiver
    }

    /// Waits until the browser has reported the devices that were already connected when it started; `false`
    /// when that takes longer than `timeout`.
    pub fn wait_for_initial_scan(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.shared.state();
        while !state.initial_scan_done {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            state = match self.shared.changed.wait_timeout(state, left) {
                Ok((state, _)) => state,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
        true
    }
}

impl Drop for ImageCaptureSource {
    fn drop(&mut self) {
        // Queued after anything this source queued before, and before a later source's start.
        on_main_thread(main_thread::stop_browser);
        RUNNING.store(false, Ordering::SeqCst);
    }
}

impl PhoneSource for ImageCaptureSource {
    fn devices(&self) -> Result<Vec<PhoneDevice>, PhoneError> {
        Ok(self.shared.state().snapshot())
    }

    fn list_items(&self, device_id: &str, cancel: &AtomicBool) -> Result<Vec<DeviceItem>, PhoneError> {
        ensure_off_main_thread()?;
        let mut state = self.shared.state();
        let mut retried = false;
        let mut last_activity = (0, Instant::now());
        loop {
            let record = state
                .devices
                .get_mut(device_id)
                .ok_or_else(|| PhoneError::DeviceNotFound(device_id.to_string()))?;
            match (&record.session, record.info.locked) {
                (Session::Ready, false) => return Ok(record.items.clone()),
                (Session::Opening | Session::Enumerating, _) => {}
                // One fresh attempt, also for a phone last seen locked: it may have been unlocked since.
                _ if !retried => {
                    retried = true;
                    record.session = Session::Opening;
                    let id = device_id.to_string();
                    on_main_thread(move |mtm| main_thread::restart_session(mtm, &id));
                }
                (_, true) => return Err(PhoneError::Locked),
                (Session::Failed(message), _) => return Err(PhoneError::Session(message.clone())),
                _ => return Err(PhoneError::Session("the device closed the session".to_string())),
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(PhoneError::Cancelled);
            }
            if record.activity != last_activity.0 {
                last_activity = (record.activity, Instant::now());
            } else if last_activity.1.elapsed() > LIST_SILENCE_TIMEOUT {
                return Err(PhoneError::Timeout(LIST_SILENCE_TIMEOUT.as_secs()));
            }
            state = match self.shared.changed.wait_timeout(state, POLL_INTERVAL) {
                Ok((state, _)) => state,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
    }

    fn download(
        &self,
        device_id: &str,
        item: &DeviceItem,
        directory: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<PathBuf, PhoneError> {
        ensure_off_main_thread()?;
        let token = NEXT_DOWNLOAD_TOKEN.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();
        self.shared.state().download = Some(ActiveDownload {
            token,
            device_id: device_id.to_string(),
            directory: directory.to_path_buf(),
            sender,
        });
        let shared = Arc::clone(&self.shared);
        let (id, name, folder, item_id) = (
            device_id.to_string(),
            item.name.clone(),
            directory.to_path_buf(),
            item.id,
        );
        on_main_thread(move |mtm| main_thread::request_download(mtm, &shared, token, &id, item_id, &name, &folder));

        let abandon = |error: PhoneError| {
            self.shared
                .finish_download(|download| download.token == token, |_| Err(PhoneError::Cancelled));
            Err(error)
        };
        let request_cancel = || {
            let id = device_id.to_string();
            on_main_thread(move |mtm| main_thread::cancel_download(mtm, &id));
        };
        let mut last_activity = Instant::now();
        let mut cancelled_at: Option<Instant> = None;
        loop {
            match receiver.recv_timeout(POLL_INTERVAL) {
                Ok(DownloadEvent::Progress(bytes)) => {
                    last_activity = Instant::now();
                    progress(bytes);
                }
                Ok(DownloadEvent::Finished(Err(_))) if cancelled_at.is_some() => return Err(PhoneError::Cancelled),
                Ok(DownloadEvent::Finished(result)) => return result,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(PhoneError::Session(
                        "the download was replaced by another one".to_string(),
                    ));
                }
            }
            if let Some(at) = cancelled_at {
                if at.elapsed() > CANCEL_GRACE {
                    return abandon(PhoneError::Cancelled);
                }
            } else if cancel.load(Ordering::Relaxed) {
                request_cancel();
                cancelled_at = Some(Instant::now());
            } else if last_activity.elapsed() > DOWNLOAD_SILENCE_TIMEOUT {
                request_cancel();
                return abandon(PhoneError::Timeout(DOWNLOAD_SILENCE_TIMEOUT.as_secs()));
            }
        }
    }
}
