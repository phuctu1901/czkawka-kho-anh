//! Wi-Fi backup from the phone: the app runs `kho_anh_server`, an Immich-compatible upload server, so the
//! Immich phone app backs photos up into the library. This module owns the settings, starts and stops the
//! server, keeps the status the UI shows, and adds every stored upload to the index (the folder watcher
//! ignores files this process writes).

mod addresses;
mod indexer;
mod service;
mod sink;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc::Sender},
    time::{Duration, Instant},
};

use kho_anh_server::{Handle, ServerEvent, Store, UploadOutcome};
use serde::{Deserialize, Serialize};

use self::{indexer::Stored, sink::AppSink};

const STATUS_INTERVAL: Duration = Duration::from_millis(200);
/// Folder below the app data folder with the server's own database (account, sessions, what was uploaded).
const SERVER_FOLDER: &str = "phone-wifi";

pub type WifiListener = Box<dyn Fn(&WifiStatus) + Send + Sync>;

/// A phone that is logged in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiDevice {
    pub id: String,
    pub name: String,
    pub app_version: Option<String>,
    /// RFC 3339 UTC.
    pub created_at: String,
    pub last_seen_at: String,
    /// The Immich app is open on it right now.
    pub online: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiLastUpload {
    /// RFC 3339 UTC.
    pub at: String,
    pub file_name: String,
    pub device_name: String,
}

/// Uploads of the current run; the counters start again once a run has been quiet for a while.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiReceiving {
    /// Uploads arriving right now.
    pub active: usize,
    pub file_name: Option<String>,
    pub received_bytes: u64,
    pub expected_bytes: u64,
    pub stored: u64,
    pub duplicates: u64,
    pub failed: u64,
    /// Stored files are still being added to the library.
    pub indexing: bool,
}

/// `WifiStatus` of the API contract.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub all_interfaces: bool,
    /// The chosen destination folder; `None` = the iPhone import's destination.
    pub destination: Option<String>,
    /// Where uploads go now; `None` when there is no library folder yet.
    pub destination_path: Option<String>,
    /// What to type into the phone app, `http://` included.
    pub addresses: Vec<String>,
    pub owner_email: Option<String>,
    pub devices: Vec<WifiDevice>,
    pub last_upload: Option<WifiLastUpload>,
    pub receiving: WifiReceiving,
    /// Why the server is not running although it is turned on, in Vietnamese.
    pub error: Option<String>,
    /// Something the owner should know while it runs (destination unplugged, disk nearly full).
    pub notice: Option<String>,
}

#[derive(Default)]
struct Flight {
    file_name: Option<String>,
    received: u64,
    expected: u64,
}

struct Running {
    handle: Arc<Handle>,
    sink: Arc<AppSink>,
}

#[derive(Default)]
struct State {
    running: Option<Running>,
    status: WifiStatus,
    flights: HashMap<u64, Flight>,
    /// Stored files handed to the indexer and not in the index yet.
    unindexed: usize,
    /// The current run has ended; the next upload starts the counters again.
    run_closed: bool,
    last_sent: Option<Instant>,
}

/// State of the embedded server; lives in [`crate::library::Library`].
pub struct PhoneWifi {
    data_dir: PathBuf,
    /// Serializes start, stop and settings changes.
    control: Mutex<()>,
    state: Mutex<State>,
    store: Mutex<Option<Store>>,
    listener: Mutex<Option<WifiListener>>,
    indexer: Mutex<Option<Sender<Stored>>>,
    /// How long uploads must be quiet before a run counts as over (AI analysis and backup follow).
    pub(crate) follow_up_idle: Mutex<Duration>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PhoneWifi {
    pub fn new(app_data_dir: &std::path::Path) -> Self {
        Self {
            data_dir: app_data_dir.join(SERVER_FOLDER),
            control: Mutex::default(),
            state: Mutex::default(),
            store: Mutex::default(),
            listener: Mutex::default(),
            indexer: Mutex::default(),
            follow_up_idle: Mutex::new(indexer::FOLLOW_UP_IDLE),
        }
    }

    pub fn set_listener(&self, listener: WifiListener) {
        *lock(&self.listener) = Some(listener);
    }

    pub fn is_running(&self) -> bool {
        lock(&self.state).running.is_some()
    }

    /// Uploads are arriving or waiting to be indexed: library files must not be moved now.
    pub fn receiving(&self) -> bool {
        let state = lock(&self.state);
        !state.flights.is_empty() || state.unindexed > 0
    }

    /// Bytes are arriving from a phone right now.
    pub fn uploading(&self) -> bool {
        !lock(&self.state).flights.is_empty()
    }

    /// The last status as published; `Library::wifi_status` reads devices and addresses afresh.
    pub fn snapshot(&self) -> WifiStatus {
        lock(&self.state).status.clone()
    }

    /// Changes the status and tells the listener: always when `force`d, otherwise at most every 200 ms.
    fn update(&self, change: impl FnOnce(&mut State), force: bool) {
        let (status, due) = {
            let mut state = lock(&self.state);
            change(&mut state);
            let active = state.flights.len();
            let first = state.flights.values().next();
            let file_name = first.and_then(|flight| flight.file_name.clone());
            let received_bytes = state.flights.values().map(|flight| flight.received).sum();
            let expected_bytes = state.flights.values().map(|flight| flight.expected).sum();
            let indexing = state.unindexed > 0;
            let running = state.running.is_some();
            let receiving = &mut state.status.receiving;
            receiving.active = active;
            receiving.file_name = file_name;
            receiving.received_bytes = received_bytes;
            receiving.expected_bytes = expected_bytes;
            receiving.indexing = indexing;
            state.status.running = running;
            let due = force || state.last_sent.is_none_or(|at| at.elapsed() >= STATUS_INTERVAL);
            if due {
                state.last_sent = Some(Instant::now());
            }
            (state.status.clone(), due)
        };
        if due && let Some(listener) = lock(&self.listener).as_ref() {
            listener(&status);
        }
    }

    /// Called by the server on its own threads for everything that happens; must not block.
    fn on_event(&self, event: &ServerEvent, root: &std::path::Path) {
        match event {
            ServerEvent::UploadStarted {
                upload_id,
                expected_bytes,
                ..
            } => self.update(
                |state| {
                    if std::mem::take(&mut state.run_closed) {
                        let receiving = &mut state.status.receiving;
                        (receiving.stored, receiving.duplicates, receiving.failed) = (0, 0, 0);
                    }
                    state.flights.insert(
                        *upload_id,
                        Flight {
                            expected: expected_bytes.unwrap_or(0),
                            ..Flight::default()
                        },
                    );
                },
                true,
            ),
            ServerEvent::UploadProgress {
                upload_id,
                file_name,
                received_bytes,
                ..
            } => self.update(
                |state| {
                    if let Some(flight) = state.flights.get_mut(upload_id) {
                        flight.file_name.clone_from(file_name);
                        flight.received = *received_bytes;
                    }
                },
                false,
            ),
            ServerEvent::UploadFinished { upload_id, outcome } => self.upload_finished(*upload_id, outcome, root),
            ServerEvent::LowDiskSpace { .. } => self.update(
                |state| {
                    state.status.notice =
                        Some("Ổ chứa thư viện gần đầy nên máy Mac đang từ chối nhận ảnh từ điện thoại".to_string());
                },
                true,
            ),
            ServerEvent::DeviceConnected { .. } | ServerEvent::DeviceLoggedOut { .. } => self.devices_changed(),
            ServerEvent::LoginFailed { remote, locked_out } => {
                log::warn!("Wi-Fi backup: failed login from {remote}, locked out: {locked_out}");
            }
            ServerEvent::Started { .. } | ServerEvent::Stopped => {}
        }
    }

    fn upload_finished(&self, upload_id: u64, outcome: &UploadOutcome, root: &std::path::Path) {
        let stored = match outcome {
            UploadOutcome::Stored(file) => Some(Stored {
                file: (**file).clone(),
                root: root.to_path_buf(),
            }),
            UploadOutcome::Duplicate { .. } => None,
            UploadOutcome::Failed { reason } => {
                log::warn!("Wi-Fi backup: an upload failed: {reason}");
                None
            }
        };
        // Counted before the indexer hears of it, so `receiving` never reads false in between.
        self.update(
            |state| {
                state.flights.remove(&upload_id);
                let receiving = &mut state.status.receiving;
                match outcome {
                    UploadOutcome::Stored(_) => {
                        receiving.stored += 1;
                        state.unindexed += 1;
                        state.status.notice = None;
                    }
                    UploadOutcome::Duplicate { .. } => receiving.duplicates += 1,
                    UploadOutcome::Failed { .. } => receiving.failed += 1,
                }
            },
            true,
        );
        if let Some(stored) = stored
            && !self.send_to_indexer(stored)
        {
            log::error!("Wi-Fi backup: the indexer is gone; the upload shows after the next full comparison");
            self.update(|state| state.unindexed = state.unindexed.saturating_sub(1), true);
        }
    }
}

impl PhoneWifi {
    /// Reads who is logged in from the running server.
    fn devices_changed(&self) {
        let Some(handle) = lock(&self.state)
            .running
            .as_ref()
            .map(|running| Arc::clone(&running.handle))
        else {
            return;
        };
        match handle.status() {
            Ok(status) => self.update(|state| state.status.devices = service::devices_of(&status), true),
            Err(e) => log::warn!("Wi-Fi backup: cannot list the devices: {e}"),
        }
    }
}
