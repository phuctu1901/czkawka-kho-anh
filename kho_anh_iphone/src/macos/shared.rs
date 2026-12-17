//! State both sides see: written by the main thread from delegate callbacks, read by callers on other threads.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Condvar, Mutex, MutexGuard, PoisonError, mpsc::Sender},
};

use crate::{DeviceItem, PhoneDevice, PhoneError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Session {
    Closed,
    Opening,
    /// Open, the device is still sending its catalog.
    Enumerating,
    Ready,
    Failed(String),
}

pub(super) struct DeviceRecord {
    pub(super) info: PhoneDevice,
    pub(super) session: Session,
    /// The whole catalog, filled when the session becomes `Ready`.
    pub(super) items: Vec<DeviceItem>,
    /// Bumped on every sign of life, so waiters can tell a slow device from a silent one.
    pub(super) activity: u64,
}

pub(super) enum DownloadEvent {
    Progress(u64),
    Finished(Result<PathBuf, PhoneError>),
}

pub(super) struct ActiveDownload {
    pub(super) token: usize,
    pub(super) device_id: String,
    pub(super) directory: PathBuf,
    pub(super) sender: Sender<DownloadEvent>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) devices: BTreeMap<String, DeviceRecord>,
    /// The browser reported every device that was already connected when it started.
    pub(super) initial_scan_done: bool,
    pub(super) download: Option<ActiveDownload>,
    subscribers: Vec<Sender<Vec<PhoneDevice>>>,
}

impl State {
    pub(super) fn snapshot(&self) -> Vec<PhoneDevice> {
        self.devices.values().map(|record| record.info.clone()).collect()
    }
}

#[derive(Default)]
pub(super) struct Shared {
    state: Mutex<State>,
    pub(super) changed: Condvar,
}

impl Shared {
    /// A panic while the lock was held leaves plain data behind, still fine to read.
    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes one device record and wakes waiters; `announce` also tells subscribers.
    pub(super) fn update_device(&self, device_id: &str, announce: bool, change: impl FnOnce(&mut DeviceRecord)) {
        let mut state = self.state();
        if let Some(record) = state.devices.get_mut(device_id) {
            change(record);
            record.activity += 1;
        }
        self.finish_update(state, announce);
    }

    pub(super) fn update(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state();
        change(&mut state);
        self.finish_update(state, true);
    }

    fn finish_update(&self, mut state: MutexGuard<'_, State>, announce: bool) {
        if announce {
            let devices = state.snapshot();
            state
                .subscribers
                .retain(|subscriber| subscriber.send(devices.clone()).is_ok());
        }
        drop(state);
        self.changed.notify_all();
    }

    pub(super) fn subscribe(&self, subscriber: Sender<Vec<PhoneDevice>>) {
        self.state().subscribers.push(subscriber);
    }

    pub(super) fn download_progress(&self, bytes: u64) {
        if let Some(download) = &self.state().download {
            // The receiver is gone only when the caller already gave up on this download.
            let _ = download.sender.send(DownloadEvent::Progress(bytes));
        }
    }

    /// Ends the active download when `matches` accepts it; a late answer for an abandoned download is dropped.
    pub(super) fn finish_download(
        &self,
        matches: impl FnOnce(&ActiveDownload) -> bool,
        result: impl FnOnce(&ActiveDownload) -> Result<PathBuf, PhoneError>,
    ) {
        let mut state = self.state();
        if state.download.as_ref().is_some_and(matches)
            && let Some(download) = state.download.take()
        {
            let result = result(&download);
            // Same as above: nobody listening means nobody cares.
            let _ = download.sender.send(DownloadEvent::Finished(result));
        }
    }
}
