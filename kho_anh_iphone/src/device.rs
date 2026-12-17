//! The seam between the import engine and a real phone.

use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use crate::{DeviceItem, PhoneDevice, PhoneError};

/// A source of camera devices. The engine only reads through it: there is no way to delete, rename or write
/// anything on the device.
pub trait PhoneSource: Sync {
    /// Devices connected right now; never blocks.
    fn devices(&self) -> Result<Vec<PhoneDevice>, PhoneError>;

    /// Every file on the device. Blocks until the catalog is complete, `cancel` is set, or the device stops
    /// answering.
    fn list_items(&self, device_id: &str, cancel: &AtomicBool) -> Result<Vec<DeviceItem>, PhoneError>;

    /// Copies one file into `directory` under its original name without replacing anything, and returns where it
    /// was written. `progress` receives the bytes received so far.
    fn download(
        &self,
        device_id: &str,
        item: &DeviceItem,
        directory: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<PathBuf, PhoneError>;
}
