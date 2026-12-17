//! Stand-in for platforms without `ImageCaptureCore`: the same names, every call answers "not supported".

use std::{
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, mpsc::Receiver},
    time::Duration,
};

use crate::{DeviceItem, PhoneDevice, PhoneError, PhoneSource};

pub enum ImageCaptureSource {}

impl ImageCaptureSource {
    pub fn start() -> Result<Self, PhoneError> {
        Err(PhoneError::Unsupported)
    }

    pub fn subscribe(&self) -> Receiver<Vec<PhoneDevice>> {
        match *self {}
    }

    pub fn wait_for_initial_scan(&self, _: Duration) -> bool {
        match *self {}
    }
}

impl PhoneSource for ImageCaptureSource {
    fn devices(&self) -> Result<Vec<PhoneDevice>, PhoneError> {
        match *self {}
    }

    fn list_items(&self, _: &str, _: &AtomicBool) -> Result<Vec<DeviceItem>, PhoneError> {
        match *self {}
    }

    fn download(
        &self,
        _: &str,
        _: &DeviceItem,
        _: &Path,
        _: &AtomicBool,
        _: &mut dyn FnMut(u64),
    ) -> Result<PathBuf, PhoneError> {
        match *self {}
    }
}

/// Nothing to run on this platform.
pub fn run_main_loop() {}
