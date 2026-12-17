//! Everything that touches `ImageCaptureCore` objects. All of it runs on the main thread: the functions take a
//! `MainThreadMarker`, and the objects live in a thread-local that only the main thread ever fills.

use std::{cell::RefCell, collections::HashMap, ffi::c_void, path::Path, sync::Arc};

use log::{error, info, warn};
use objc2::{
    MainThreadMarker, Message,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    sel,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL};
use objc2_image_capture_core::{
    ICCameraDevice, ICCameraFile, ICCameraItem, ICDeleteAfterSuccessfulDownload, ICDevice, ICDeviceBrowser,
    ICDeviceLocationTypeMask, ICDeviceTypeMask, ICDownloadSidecarFiles, ICDownloadsDirectoryURL, ICMediaPresentation,
    ICOverwrite, ICSaveAsFilename, ICTransportTypeMassStorage,
};

use super::{
    catalog::Catalog,
    convert::{describe_error, device_id, device_name},
    delegate::Delegate,
    shared::{DeviceRecord, Session, Shared},
};
use crate::{PhoneDevice, PhoneError};

/// `ICReturnDeviceIsPasscodeLocked`, also used for a phone that has not trusted this Mac.
const DEVICE_IS_PASSCODE_LOCKED: isize = -9943;

struct Camera {
    device: Retained<ICCameraDevice>,
    catalog: Catalog,
    /// Never reset, so an id from an earlier session cannot name a different file later.
    next_id: u64,
    reopen_after_close: bool,
}

struct MainState {
    shared: Arc<Shared>,
    browser: Retained<ICDeviceBrowser>,
    delegate: Retained<Delegate>,
    cameras: HashMap<String, Camera>,
}

thread_local! {
    static MAIN: RefCell<Option<MainState>> = const { RefCell::new(None) };
}

/// Runs `action` on the state if the browser is running. Framework requests are made outside of it, so a
/// callback fired from inside a request never finds the state borrowed.
fn with_state<R>(_mtm: MainThreadMarker, action: impl FnOnce(&mut MainState) -> R) -> Option<R> {
    MAIN.with(|cell| {
        if let Ok(mut state) = cell.try_borrow_mut() {
            state.as_mut().map(action)
        } else {
            error!("ImageCaptureCore callback re-entered the device state, ignored");
            None
        }
    })
}

pub(super) fn start_browser(mtm: MainThreadMarker, shared: Arc<Shared>) {
    let delegate = Delegate::new(mtm, Arc::clone(&shared));
    // SAFETY: on the main thread. The browser keeps an unretained pointer to the delegate; both live in `MAIN`
    // and `stop_browser` clears the pointer before they are dropped.
    let browser = unsafe {
        let browser = ICDeviceBrowser::new();
        browser.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // Cameras attached to this Mac; network, shared and Bluetooth devices are not asked for.
        browser.setBrowsedDeviceTypeMask(ICDeviceTypeMask(
            ICDeviceTypeMask::Camera.0 | ICDeviceLocationTypeMask::Local.0,
        ));
        browser
    };
    let previous = MAIN.replace(Some(MainState {
        shared,
        browser: browser.clone(),
        delegate,
        cameras: HashMap::new(),
    }));
    if let Some(previous) = previous {
        shut_down(&previous);
    }
    // SAFETY: on the main thread, with the delegate in place.
    unsafe { browser.start() };
}

pub(super) fn stop_browser(_mtm: MainThreadMarker) {
    if let Some(state) = MAIN.take() {
        shut_down(&state);
    }
}

fn shut_down(state: &MainState) {
    for camera in state.cameras.values() {
        // SAFETY: on the main thread; clearing the delegate first means no callback reaches the dropped state.
        unsafe {
            camera.device.setDelegate(None);
            if camera.device.hasOpenSession() {
                camera.device.requestCloseSession();
            }
        }
    }
    // SAFETY: as above.
    unsafe {
        state.browser.setDelegate(None);
        state.browser.stop();
    }
}

/// Asks for the unconverted files (HEIC, HEVC) and opens the session; the catalog starts over with it.
fn open_session(mtm: MainThreadMarker, id: &str) {
    let found = with_state(mtm, |state| {
        let camera = state.cameras.get_mut(id)?;
        camera.catalog = Catalog::default();
        Some((camera.device.clone(), state.delegate.clone(), Arc::clone(&state.shared)))
    });
    let Some((device, delegate, shared)) = found.flatten() else {
        return;
    };
    shared.update_device(id, true, |record| {
        record.session = Session::Opening;
        record.items.clear();
        record.info.ready = false;
        record.info.item_count = None;
    });
    // SAFETY: on the main thread; the delegate lives in `MAIN` until `shut_down` clears this pointer.
    unsafe {
        device.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        device.setMediaPresentation(ICMediaPresentation::OriginalAssets);
        device.requestOpenSession();
    }
}

/// Starts the session over to get one clean catalog: after an unlock, or when a caller retries a device whose
/// session failed. An open session is closed first; `session_closed` then opens the new one.
pub(super) fn restart_session(mtm: MainThreadMarker, id: &str) {
    let device = with_state(mtm, |state| {
        let camera = state.cameras.get_mut(id)?;
        // SAFETY: plain property read on a live device object, on the main thread.
        let open = unsafe { camera.device.hasOpenSession() };
        camera.reopen_after_close = open;
        open.then(|| camera.device.clone())
    });
    match device.flatten() {
        // SAFETY: on the main thread with a live device object.
        Some(device) => unsafe { device.requestCloseSession() },
        None => open_session(mtm, id),
    }
}

pub(super) fn device_added(mtm: MainThreadMarker, device: &ICDevice) {
    let Some(camera) = device.downcast_ref::<ICCameraDevice>() else {
        return;
    };
    let id = device_id(device);
    let name = device_name(device);
    // SAFETY: plain property reads on a live device object, on the main thread.
    let (transport, locked, icloud_photos_enabled) = unsafe {
        (
            device.transportType(),
            camera.isAccessRestrictedAppleDevice(),
            camera.iCloudPhotosEnabled(),
        )
    };
    info!("Camera device {name:?} ({id}) connected over {transport:?}, locked: {locked}");
    // SAFETY: reading a framework constant.
    if transport.as_deref() == Some(unsafe { ICTransportTypeMassStorage }) {
        // Memory cards and disks with a DCIM folder; importing those is not this crate's job.
        return;
    }
    let shared = with_state(mtm, |state| {
        state.cameras.insert(
            id.clone(),
            Camera {
                device: camera.retain(),
                catalog: Catalog::default(),
                next_id: 1,
                reopen_after_close: false,
            },
        );
        Arc::clone(&state.shared)
    });
    let Some(shared) = shared else {
        return;
    };
    shared.update(|state| {
        state.devices.insert(
            id.clone(),
            DeviceRecord {
                info: PhoneDevice {
                    id: id.clone(),
                    name,
                    locked,
                    ready: false,
                    item_count: None,
                    icloud_photos_enabled,
                },
                session: Session::Closed,
                items: Vec::new(),
                activity: 0,
            },
        );
    });
    open_session(mtm, &id);
}

pub(super) fn device_removed(mtm: MainThreadMarker, device: &ICDevice) {
    let id = device_id(device);
    let removed = with_state(mtm, |state| (state.cameras.remove(&id), Arc::clone(&state.shared)));
    let Some((Some(camera), shared)) = removed else {
        return;
    };
    info!("Camera device {id} disconnected");
    // SAFETY: on the main thread; the device object is still alive, held by `camera`.
    unsafe { camera.device.setDelegate(None) };
    shared.update(|state| {
        state.devices.remove(&id);
    });
    shared.finish_download(
        |download| download.device_id == id,
        |_| Err(PhoneError::DeviceNotFound(id.clone())),
    );
}

pub(super) fn name_changed(mtm: MainThreadMarker, device: &ICDevice) {
    let (id, name) = (device_id(device), device_name(device));
    if let Some(shared) = with_state(mtm, |state| Arc::clone(&state.shared)) {
        shared.update_device(&id, true, |record| record.info.name = name);
    }
}

pub(super) fn session_opened(mtm: MainThreadMarker, device: &ICDevice, error: Option<&NSError>) {
    let id = device_id(device);
    let Some(shared) = with_state(mtm, |state| Arc::clone(&state.shared)) else {
        return;
    };
    let camera = device.downcast_ref::<ICCameraDevice>();
    // SAFETY: plain property reads on a live device object, on the main thread.
    let (restricted, icloud_photos_enabled) = camera.map_or((false, false), |camera| unsafe {
        (camera.isAccessRestrictedAppleDevice(), camera.iCloudPhotosEnabled())
    });
    match error {
        None => shared.update_device(&id, true, |record| {
            record.session = Session::Enumerating;
            record.info.locked = false;
            record.info.icloud_photos_enabled = icloud_photos_enabled;
        }),
        Some(error) => {
            let locked = restricted || error.code() == DEVICE_IS_PASSCODE_LOCKED;
            let message = describe_error(error);
            warn!("Cannot open a session on {id}: {message}");
            shared.update_device(&id, true, |record| {
                record.info.locked = locked;
                record.session = if locked {
                    Session::Closed
                } else {
                    Session::Failed(message)
                };
            });
        }
    }
}

pub(super) fn session_closed(mtm: MainThreadMarker, device: &ICDevice) {
    let id = device_id(device);
    let found = with_state(mtm, |state| {
        let reopen = state
            .cameras
            .get_mut(&id)
            .is_some_and(|camera| std::mem::take(&mut camera.reopen_after_close));
        (reopen, Arc::clone(&state.shared))
    });
    let Some((reopen, shared)) = found else {
        return;
    };
    shared.update_device(&id, true, |record| {
        // Straight to `Opening` when a restart is under way, so waiters never see the gap in between.
        record.session = if reopen { Session::Opening } else { Session::Closed };
        record.items.clear();
        record.info.ready = false;
        record.info.item_count = None;
    });
    if reopen {
        open_session(mtm, &id);
    }
}

pub(super) fn device_error(mtm: MainThreadMarker, device: &ICDevice, error: Option<&NSError>) {
    let id = device_id(device);
    let message = error.map_or_else(|| "unknown error".to_string(), describe_error);
    warn!("Device {id} reported: {message}");
    // Counts as a sign of life for anyone waiting on the device.
    if let Some(shared) = with_state(mtm, |state| Arc::clone(&state.shared)) {
        shared.update_device(&id, false, |_| {});
    }
}

pub(super) fn locked(mtm: MainThreadMarker, device: &ICDevice) {
    let id = device_id(device);
    let Some(shared) = with_state(mtm, |state| Arc::clone(&state.shared)) else {
        return;
    };
    info!("Device {id} was locked");
    shared.update_device(&id, true, |record| {
        record.info.locked = true;
        record.info.ready = false;
        record.info.item_count = None;
        record.session = Session::Closed;
        record.items.clear();
    });
    shared.finish_download(|download| download.device_id == id, |_| Err(PhoneError::Locked));
}

/// The phone was unlocked (or just trusted this Mac). What it sends next is not documented, so the session is
/// started over.
pub(super) fn unlocked(mtm: MainThreadMarker, device: &ICDevice) {
    let id = device_id(device);
    let Some(shared) = with_state(mtm, |state| Arc::clone(&state.shared)) else {
        return;
    };
    let was_locked = shared.state().devices.get(&id).is_some_and(|record| record.info.locked);
    if !was_locked {
        return;
    }
    info!("Device {id} was unlocked");
    shared.update_device(&id, true, |record| record.info.locked = false);
    restart_session(mtm, &id);
}

/// Copies the main-thread catalog into the shared record once it is complete.
fn publish_catalog(shared: &Shared, id: &str, catalog: &Catalog, icloud_photos_enabled: bool) {
    let (items, media_count) = (catalog.items.clone(), catalog.media_count());
    shared.update_device(id, true, |record| {
        record.items = items;
        record.session = Session::Ready;
        record.info.ready = true;
        record.info.item_count = Some(media_count);
        record.info.icloud_photos_enabled = icloud_photos_enabled;
    });
}

fn catalog_changed(mtm: MainThreadMarker, camera: &ICCameraDevice, change: impl FnOnce(&mut Catalog, &mut u64)) {
    let id = device_id(camera);
    // SAFETY: plain property read on a live device object, on the main thread.
    let icloud_photos_enabled = unsafe { camera.iCloudPhotosEnabled() };
    with_state(mtm, |state| {
        let Some(entry) = state.cameras.get_mut(&id) else {
            return;
        };
        change(&mut entry.catalog, &mut entry.next_id);
        if entry.catalog.complete {
            publish_catalog(&state.shared, &id, &entry.catalog, icloud_photos_enabled);
        } else {
            state.shared.update_device(&id, false, |_| {});
        }
    });
}

pub(super) fn items_added(mtm: MainThreadMarker, camera: &ICCameraDevice, items: &NSArray<ICCameraItem>) {
    catalog_changed(mtm, camera, |catalog, next_id| {
        for item in items {
            if let Some(file) = item.downcast_ref::<ICCameraFile>() {
                catalog.add(next_id, file);
            }
        }
    });
}

pub(super) fn items_removed(mtm: MainThreadMarker, camera: &ICCameraDevice, items: &NSArray<ICCameraItem>) {
    catalog_changed(mtm, camera, |catalog, _| {
        for item in items {
            if let Some(file) = item.downcast_ref::<ICCameraFile>() {
                catalog.remove(file);
            }
        }
    });
}

pub(super) fn catalog_complete(mtm: MainThreadMarker, camera: &ICCameraDevice) {
    // SAFETY: plain property read on a live device object, on the main thread.
    let presentation = unsafe { camera.mediaPresentation() };
    if presentation != ICMediaPresentation::OriginalAssets {
        warn!("The device presents converted files ({presentation:?}), not originals");
    }
    catalog_changed(mtm, camera, |catalog, _| catalog.complete = true);
}

fn download_options(directory: &Path, name: &str) -> Option<Retained<NSDictionary<NSString, AnyObject>>> {
    let directory = NSURL::from_directory_path(directory)?;
    let name = NSString::from_str(name);
    let no = NSNumber::new_bool(false);
    // SAFETY: reading framework constants.
    let keys = unsafe {
        [
            ICDownloadsDirectoryURL,
            ICSaveAsFilename,
            ICOverwrite,
            ICDownloadSidecarFiles,
            ICDeleteAfterSuccessfulDownload,
        ]
    };
    // Nothing is ever replaced on the Mac or deleted on the device.
    let values: [&AnyObject; 5] = [&directory, &name, &no, &no, &no];
    Some(NSDictionary::from_slices(&keys, &values))
}

/// Starts the download registered in the shared state under `token`; the delegate reports how it ends.
pub(super) fn request_download(
    mtm: MainThreadMarker,
    shared: &Shared,
    token: usize,
    device_id: &str,
    item_id: u64,
    name: &str,
    directory: &Path,
) {
    let found = with_state(mtm, |state| {
        let camera = state
            .cameras
            .get(device_id)
            .ok_or_else(|| PhoneError::DeviceNotFound(device_id.to_string()))?;
        let file = camera
            .catalog
            .files
            .get(&item_id)
            .ok_or_else(|| PhoneError::ItemNotFound(name.to_string()))?;
        Ok((camera.device.clone(), file.clone(), state.delegate.clone()))
    })
    .unwrap_or_else(|| Err(PhoneError::DeviceNotFound(device_id.to_string())));
    let request = found.and_then(|parts| {
        let options = download_options(directory, name).ok_or_else(|| PhoneError::Download {
            name: name.to_string(),
            message: format!("{directory:?} is not a usable folder"),
        })?;
        Ok((parts, options))
    });
    match request {
        Ok(((device, file, delegate), options)) => {
            // SAFETY: on the main thread with live objects. The selector has the signature the framework
            // documents for `didDownloadSelector`, and the context is an integer token, never dereferenced.
            unsafe {
                device.requestDownloadFile_options_downloadDelegate_didDownloadSelector_contextInfo(
                    &file,
                    &options,
                    ProtocolObject::from_ref(&*delegate),
                    sel!(didDownloadFile:error:options:contextInfo:),
                    token as *mut c_void,
                );
            }
        }
        Err(e) => shared.finish_download(|download| download.token == token, |_| Err(e)),
    }
}

pub(super) fn cancel_download(mtm: MainThreadMarker, device_id: &str) {
    let device = with_state(mtm, |state| {
        state.cameras.get(device_id).map(|camera| camera.device.clone())
    });
    if let Some(device) = device.flatten() {
        // SAFETY: on the main thread with a live device object.
        unsafe { device.cancelDownload() };
    }
}
