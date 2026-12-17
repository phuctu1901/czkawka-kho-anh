//! A phone made of byte vectors, for driving the engine without hardware.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use chrono::{Local, NaiveDateTime, TimeZone};
use kho_anh_iphone::{DeviceItem, ItemKind, PhoneDevice, PhoneError, PhoneSource, TAKEN_AT_FORMAT};

pub const DEVICE_ID: &str = "fake-phone";

pub fn unix(taken_at: &str) -> i64 {
    let local = NaiveDateTime::parse_from_str(taken_at, TAKEN_AT_FORMAT).unwrap();
    Local.from_local_datetime(&local).unwrap().timestamp()
}

#[derive(Default)]
pub struct FakePhone {
    pub locked: bool,
    files: Vec<(DeviceItem, Vec<u8>)>,
    /// Names whose download fails.
    pub broken: HashSet<String>,
    /// Names whose download delivers fewer bytes than the catalog promises.
    pub truncated: HashSet<String>,
    /// Sets the cancel flag once this many downloads were served.
    pub cancel_after: Option<usize>,
    pub downloads: AtomicUsize,
    pub downloaded_names: Mutex<Vec<String>>,
}

impl FakePhone {
    pub fn add(&mut self, folder: &str, name: &str, taken_at: &str, bytes: &[u8]) -> &mut Self {
        let id = self.files.len() as u64 + 1;
        self.files.push((
            DeviceItem {
                id,
                name: name.to_string(),
                size: bytes.len() as u64,
                created: Some(unix(taken_at)),
                modified: None,
                uti: None,
                folder: folder.to_string(),
                kind: ItemKind::from_name(name),
                sidecar_of: None,
                paired_raw: None,
            },
            bytes.to_vec(),
        ));
        self
    }

    pub fn download_count(&self) -> usize {
        self.downloads.load(Ordering::SeqCst)
    }
}

impl PhoneSource for FakePhone {
    fn devices(&self) -> Result<Vec<PhoneDevice>, PhoneError> {
        Ok(vec![PhoneDevice {
            id: DEVICE_ID.to_string(),
            name: "Test iPhone".to_string(),
            locked: self.locked,
            ready: !self.locked,
            item_count: Some(self.files.len()),
            icloud_photos_enabled: false,
        }])
    }

    fn list_items(&self, device_id: &str, _: &AtomicBool) -> Result<Vec<DeviceItem>, PhoneError> {
        assert_eq!(device_id, DEVICE_ID);
        if self.locked {
            return Err(PhoneError::Locked);
        }
        Ok(self.files.iter().map(|(item, _)| item.clone()).collect())
    }

    fn download(
        &self,
        _: &str,
        item: &DeviceItem,
        directory: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<PathBuf, PhoneError> {
        let served = self.downloads.fetch_add(1, Ordering::SeqCst) + 1;
        self.downloaded_names.lock().unwrap().push(item.name.clone());
        if self.broken.contains(&item.name) {
            return Err(PhoneError::Download {
                name: item.name.clone(),
                message: "simulated failure".to_string(),
            });
        }
        let (_, bytes) = self.files.iter().find(|(file, _)| file.id == item.id).unwrap();
        let bytes = if self.truncated.contains(&item.name) {
            &bytes[..bytes.len() / 2]
        } else {
            &bytes[..]
        };
        let path = directory.join(&item.name);
        assert!(!path.exists(), "a download must never replace a file");
        fs::write(&path, bytes).unwrap();
        progress(bytes.len() as u64 / 2);
        progress(bytes.len() as u64);
        if self.cancel_after == Some(served) {
            cancel.store(true, Ordering::SeqCst);
        }
        Ok(path)
    }
}

/// A JPEG that holds nothing but an EXIF block with `DateTimeOriginal` (`YYYY:MM:DD HH:MM:SS`).
pub fn jpeg_with_exif_date(text: &str) -> Vec<u8> {
    assert_eq!(text.len(), 19);
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II*\0");
    tiff.extend_from_slice(&8u32.to_le_bytes());
    // IFD0 at 8: one entry pointing at the EXIF IFD at 26.
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x8769u16.to_le_bytes());
    tiff.extend_from_slice(&4u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&26u32.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    // EXIF IFD: DateTimeOriginal, ASCII, 20 bytes at offset 44.
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x9003u16.to_le_bytes());
    tiff.extend_from_slice(&2u16.to_le_bytes());
    tiff.extend_from_slice(&20u32.to_le_bytes());
    tiff.extend_from_slice(&44u32.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    tiff.extend_from_slice(text.as_bytes());
    tiff.push(0);

    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
    jpeg.extend_from_slice(&u16::try_from(tiff.len() + 8).unwrap().to_be_bytes());
    jpeg.extend_from_slice(b"Exif\0\0");
    jpeg.extend_from_slice(&tiff);
    jpeg.extend_from_slice(&[0xFF, 0xD9]);
    jpeg
}
