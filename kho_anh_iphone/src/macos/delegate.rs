//! The one Objective-C object that receives every `ImageCaptureCore` callback and forwards it to plain functions.

use std::{ffi::c_void, sync::Arc};

use log::error;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol},
};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSString};
use objc2_image_capture_core::{
    ICCameraDevice, ICCameraDeviceDelegate, ICCameraDeviceDownloadDelegate, ICCameraFile, ICCameraItem, ICDevice,
    ICDeviceBrowser, ICDeviceBrowserDelegate, ICDeviceDelegate, ICSavedFilename,
};

use super::{convert::describe_error, main_thread, shared::Shared};
use crate::PhoneError;

/// `ICReturnDownloadCanceled`.
const DOWNLOAD_CANCELED: isize = -9937;

/// Device and browser callbacks are documented to arrive on the main thread; anything else is dropped loudly
/// instead of touching main-thread state from elsewhere.
fn on_main(callback: &str, run: impl FnOnce(MainThreadMarker)) {
    match MainThreadMarker::new() {
        Some(mtm) => run(mtm),
        None => error!("ImageCaptureCore called {callback} off the main thread, ignored"),
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and this class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KhoAnhPhoneDelegate"]
    #[ivars = Arc<Shared>]
    pub(super) struct Delegate;

    // SAFETY: NSObjectProtocol has no requirements beyond NSObject's.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: selectors and signatures match the protocol declaration.
    unsafe impl ICDeviceBrowserDelegate for Delegate {
        #[unsafe(method(deviceBrowser:didAddDevice:moreComing:))]
        fn browser_did_add_device(&self, _browser: &ICDeviceBrowser, device: &ICDevice, _more_coming: bool) {
            on_main("didAddDevice", |mtm| main_thread::device_added(mtm, device));
        }

        #[unsafe(method(deviceBrowser:didRemoveDevice:moreGoing:))]
        fn browser_did_remove_device(&self, _browser: &ICDeviceBrowser, device: &ICDevice, _more_going: bool) {
            on_main("didRemoveDevice", |mtm| main_thread::device_removed(mtm, device));
        }

        #[unsafe(method(deviceBrowser:deviceDidChangeName:))]
        fn browser_device_did_change_name(&self, _browser: &ICDeviceBrowser, device: &ICDevice) {
            on_main("deviceDidChangeName", |mtm| main_thread::name_changed(mtm, device));
        }

        #[unsafe(method(deviceBrowserDidEnumerateLocalDevices:))]
        fn browser_did_enumerate_local_devices(&self, _browser: &ICDeviceBrowser) {
            self.ivars().update(|state| state.initial_scan_done = true);
        }
    }

    // SAFETY: selectors and signatures match the protocol declaration.
    unsafe impl ICDeviceDelegate for Delegate {
        #[unsafe(method(device:didCloseSessionWithError:))]
        fn device_did_close_session(&self, device: &ICDevice, _error: Option<&NSError>) {
            on_main("didCloseSession", |mtm| main_thread::session_closed(mtm, device));
        }

        #[unsafe(method(didRemoveDevice:))]
        fn did_remove_device(&self, device: &ICDevice) {
            on_main("didRemoveDevice", |mtm| main_thread::device_removed(mtm, device));
        }

        #[unsafe(method(device:didOpenSessionWithError:))]
        fn device_did_open_session(&self, device: &ICDevice, error: Option<&NSError>) {
            on_main("didOpenSession", |mtm| main_thread::session_opened(mtm, device, error));
        }

        #[unsafe(method(device:didEncounterError:))]
        fn device_did_encounter_error(&self, device: &ICDevice, error: Option<&NSError>) {
            on_main("didEncounterError", |mtm| main_thread::device_error(mtm, device, error));
        }
    }

    // SAFETY: selectors and signatures match the protocol declaration; every required method is present.
    unsafe impl ICCameraDeviceDelegate for Delegate {
        #[unsafe(method(cameraDevice:didAddItems:))]
        fn camera_did_add_items(&self, camera: &ICCameraDevice, items: &NSArray<ICCameraItem>) {
            on_main("didAddItems", |mtm| main_thread::items_added(mtm, camera, items));
        }

        #[unsafe(method(cameraDevice:didRemoveItems:))]
        fn camera_did_remove_items(&self, camera: &ICCameraDevice, items: &NSArray<ICCameraItem>) {
            on_main("didRemoveItems", |mtm| main_thread::items_removed(mtm, camera, items));
        }

        #[unsafe(method(cameraDevice:didReceiveThumbnail:forItem:error:))]
        fn camera_did_receive_thumbnail(
            &self,
            _camera: &ICCameraDevice,
            _thumbnail: Option<&CGImage>,
            _item: &ICCameraItem,
            _error: Option<&NSError>,
        ) {
        }

        #[unsafe(method(cameraDevice:didReceiveMetadata:forItem:error:))]
        fn camera_did_receive_metadata(
            &self,
            _camera: &ICCameraDevice,
            _metadata: Option<&NSDictionary>,
            _item: &ICCameraItem,
            _error: Option<&NSError>,
        ) {
        }

        #[unsafe(method(cameraDevice:didRenameItems:))]
        fn camera_did_rename_items(&self, _camera: &ICCameraDevice, _items: &NSArray<ICCameraItem>) {}

        #[unsafe(method(cameraDeviceDidChangeCapability:))]
        fn camera_did_change_capability(&self, _camera: &ICCameraDevice) {}

        #[unsafe(method(cameraDevice:didReceivePTPEvent:))]
        fn camera_did_receive_ptp_event(&self, _camera: &ICCameraDevice, _event: &NSData) {}

        #[unsafe(method(deviceDidBecomeReadyWithCompleteContentCatalog:))]
        fn camera_catalog_complete(&self, camera: &ICCameraDevice) {
            on_main("catalogComplete", |mtm| main_thread::catalog_complete(mtm, camera));
        }

        #[unsafe(method(cameraDeviceDidRemoveAccessRestriction:))]
        fn camera_did_remove_access_restriction(&self, device: &ICDevice) {
            on_main("didRemoveAccessRestriction", |mtm| main_thread::unlocked(mtm, device));
        }

        #[unsafe(method(cameraDeviceDidEnableAccessRestriction:))]
        fn camera_did_enable_access_restriction(&self, device: &ICDevice) {
            on_main("didEnableAccessRestriction", |mtm| main_thread::locked(mtm, device));
        }

        // The device asks before fetching thumbnails and metadata for every item; the importer needs neither.
        #[unsafe(method(cameraDevice:shouldGetThumbnailOfItem:))]
        fn camera_should_get_thumbnail(&self, _camera: &ICCameraDevice, _item: &ICCameraItem) -> bool {
            false
        }

        #[unsafe(method(cameraDevice:shouldGetMetadataOfItem:))]
        fn camera_should_get_metadata(&self, _camera: &ICCameraDevice, _item: &ICCameraItem) -> bool {
            false
        }
    }

    // SAFETY: selectors and signatures match the protocol declaration. These two only touch the shared state
    // behind its mutex, so they are safe on whatever thread the framework picks.
    unsafe impl ICCameraDeviceDownloadDelegate for Delegate {
        #[unsafe(method(didDownloadFile:error:options:contextInfo:))]
        fn did_download_file(
            &self,
            file: &ICCameraFile,
            error: Option<&NSError>,
            options: &NSDictionary<NSString, AnyObject>,
            context: *mut c_void,
        ) {
            // SAFETY: reading a framework constant and a property of the file the framework just handed over.
            let (saved_key, device_name) = unsafe { (ICSavedFilename, file.name()) };
            let saved_name = options
                .objectForKey(saved_key)
                .and_then(|value| value.downcast::<NSString>().ok())
                .or(device_name)
                .map(|name| name.to_string());
            let failure = error.map(|error| (error.code(), describe_error(error)));
            let token = context as usize;
            self.ivars().finish_download(
                // A null context is accepted in case the framework does not hand the token back.
                |download| download.token == token || context.is_null(),
                |download| match (failure, saved_name) {
                    (Some((DOWNLOAD_CANCELED, _)), _) => Err(PhoneError::Cancelled),
                    (Some((_, message)), name) => Err(PhoneError::Download {
                        name: name.unwrap_or_default(),
                        message,
                    }),
                    (None, Some(name)) => Ok(download.directory.join(name)),
                    (None, None) => Err(PhoneError::Download {
                        name: String::new(),
                        message: "the device did not say where the file was saved".to_string(),
                    }),
                },
            );
        }

        #[unsafe(method(didReceiveDownloadProgressForFile:downloadedBytes:maxBytes:))]
        fn did_receive_download_progress(&self, _file: &ICCameraFile, downloaded: libc::off_t, _max: libc::off_t) {
            self.ivars().download_progress(u64::try_from(downloaded).unwrap_or(0));
        }
    }
);

impl Delegate {
    pub(super) fn new(mtm: MainThreadMarker, shared: Arc<Shared>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(shared);
        // SAFETY: `init` of NSObject is the designated initializer of the superclass and takes no arguments.
        unsafe { msg_send![super(this), init] }
    }
}
