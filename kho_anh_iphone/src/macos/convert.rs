//! `ImageCaptureCore` objects to plain data. Main thread only, like everything that touches those objects.

use objc2::rc::Retained;
use objc2_foundation::{NSDate, NSError, NSString};
use objc2_image_capture_core::{ICCameraFile, ICDevice};

use crate::{DeviceItem, ItemKind};

fn text(value: Option<Retained<NSString>>) -> Option<String> {
    value.map(|value| value.to_string()).filter(|value| !value.is_empty())
}

fn unix_seconds(date: Option<Retained<NSDate>>) -> Option<i64> {
    let seconds = date?.timeIntervalSince1970();
    seconds.is_finite().then_some(seconds.floor() as i64)
}

/// Stable while the device stays connected, and across reconnects when the device has a UUID.
pub(super) fn device_id(device: &ICDevice) -> String {
    // SAFETY: plain property reads on a live device object, on the main thread.
    let (uuid, location) = unsafe { (device.UUIDString(), device.usbLocationID()) };
    text(uuid).unwrap_or_else(|| format!("usb-{location:08x}"))
}

pub(super) fn device_name(device: &ICDevice) -> String {
    // SAFETY: plain property read on a live device object, on the main thread.
    text(unsafe { device.name() }).unwrap_or_else(|| "iPhone".to_string())
}

pub(super) fn describe_error(error: &NSError) -> String {
    format!("{} ({} {})", error.localizedDescription(), error.domain(), error.code())
}

/// `DCIM/100APPLE` for a file in that folder.
fn folder_path(file: &ICCameraFile) -> String {
    let mut names = Vec::new();
    // SAFETY: plain property reads on live item objects, on the main thread.
    let mut folder = unsafe { file.parentFolder() };
    while let Some(current) = folder {
        // SAFETY: as above.
        let (name, parent) = unsafe { (current.name(), current.parentFolder()) };
        names.extend(text(name));
        folder = parent;
    }
    names.reverse();
    names.join("/")
}

pub(super) fn item_from_file(id: u64, file: &ICCameraFile) -> DeviceItem {
    // SAFETY: plain property reads on a live file object, on the main thread.
    let (name, size, uti, created, modified) = unsafe {
        (
            text(file.name()).or_else(|| text(file.originalFilename())),
            file.fileSize(),
            text(file.UTI()),
            unix_seconds(file.exifCreationDate())
                .or_else(|| unix_seconds(file.creationDate()))
                .or_else(|| unix_seconds(file.fileCreationDate())),
            unix_seconds(file.modificationDate()).or_else(|| unix_seconds(file.fileModificationDate())),
        )
    };
    let name = name.unwrap_or_default();
    DeviceItem {
        id,
        kind: ItemKind::from_name(&name),
        name,
        size: u64::try_from(size).unwrap_or(0),
        created,
        modified,
        uti,
        folder: folder_path(file),
        sidecar_of: None,
        paired_raw: None,
    }
}
