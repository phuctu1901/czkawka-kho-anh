//! The files of one device session, as the main thread collects them from `didAddItems`.

use std::{collections::HashMap, ptr};

use objc2::{Message, rc::Retained};
use objc2_image_capture_core::ICCameraFile;

use super::convert::item_from_file;
use crate::{DeviceItem, ItemKind};

#[derive(Default)]
pub(super) struct Catalog {
    pub(super) files: HashMap<u64, Retained<ICCameraFile>>,
    /// Object address to item id, so a file reached twice (as an item and as a sidecar) is listed once.
    ids: HashMap<usize, u64>,
    pub(super) items: Vec<DeviceItem>,
    pub(super) complete: bool,
}

impl Catalog {
    fn register(&mut self, next_id: &mut u64, file: &ICCameraFile) -> u64 {
        let address = ptr::from_ref(file) as usize;
        if let Some(id) = self.ids.get(&address) {
            return *id;
        }
        let id = *next_id;
        *next_id += 1;
        self.ids.insert(address, id);
        self.files.insert(id, file.retain());
        self.items.push(item_from_file(id, file));
        id
    }

    fn item_mut(&mut self, id: u64) -> Option<&mut DeviceItem> {
        self.items.iter_mut().rev().find(|item| item.id == id)
    }

    /// Lists the file and the companions the device attaches to it (the video of a Live Photo, `.AAE`, RAW).
    pub(super) fn add(&mut self, next_id: &mut u64, file: &ICCameraFile) {
        let id = self.register(next_id, file);
        // SAFETY: plain property reads on a live file object, on the main thread.
        let (sidecars, raw) = unsafe { (file.sidecarFiles(), file.pairedRawImage()) };
        for sidecar in sidecars.iter().flat_map(|sidecars| sidecars.iter()) {
            let Some(sidecar) = sidecar.downcast_ref::<ICCameraFile>() else {
                continue;
            };
            let sidecar_id = self.register(next_id, sidecar);
            if sidecar_id != id
                && let Some(item) = self.item_mut(sidecar_id)
            {
                item.sidecar_of = Some(id);
            }
        }
        if let Some(raw) = raw {
            let raw_id = self.register(next_id, &raw);
            if raw_id != id
                && let Some(item) = self.item_mut(id)
            {
                item.paired_raw = Some(raw_id);
            }
        }
    }

    pub(super) fn remove(&mut self, file: &ICCameraFile) {
        if let Some(id) = self.ids.remove(&(ptr::from_ref(file) as usize)) {
            self.files.remove(&id);
            self.items.retain(|item| item.id != id);
        }
    }

    pub(super) fn media_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| matches!(item.kind, ItemKind::Image | ItemKind::Video))
            .count()
    }
}
