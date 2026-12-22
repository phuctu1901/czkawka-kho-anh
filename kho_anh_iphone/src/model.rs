//! Plain data shared by the device layer, the planner and the engine. The serialized shapes follow the app's API
//! contract (camelCase).

use serde::Serialize;

use crate::Failure;

/// A camera device seen by the browser (`PhoneDevice` of the API contract).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneDevice {
    pub id: String,
    pub name: String,
    /// Passcode locked, or this Mac is not trusted yet; nothing can be read until that changes.
    pub locked: bool,
    /// The session is open and the whole catalog was received.
    pub ready: bool,
    /// Number of files on the device, known once `ready`.
    pub item_count: Option<usize>,
    /// The phone syncs with iCloud Photos, so some originals may not be stored on it.
    pub icloud_photos_enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemKind {
    Image,
    Video,
    /// Edit instructions and similar companions (`.AAE`, `.XMP`).
    Sidecar,
    Other,
}

const IMAGE_EXTENSIONS: &[&str] = &[
    "heic", "heif", "jpg", "jpeg", "png", "gif", "dng", "tif", "tiff", "webp", "avif", "bmp", "raw", "cr2", "cr3",
    "nef", "arw", "raf", "orf", "rw2",
];
const VIDEO_EXTENSIONS: &[&str] = &["mov", "mp4", "m4v", "avi", "3gp", "mts", "m2ts"];
const SIDECAR_EXTENSIONS: &[&str] = &["aae", "xmp", "thm"];

impl ItemKind {
    pub fn from_name(name: &str) -> Self {
        let extension = split_name(name).1.to_ascii_lowercase();
        let extension = extension.as_str();
        if IMAGE_EXTENSIONS.contains(&extension) {
            Self::Image
        } else if VIDEO_EXTENSIONS.contains(&extension) {
            Self::Video
        } else if SIDECAR_EXTENSIONS.contains(&extension) {
            Self::Sidecar
        } else {
            Self::Other
        }
    }
}

/// `("IMG_0001", "HEIC")`; the extension is empty when there is none.
pub(crate) fn split_name(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, extension),
        _ => (name, ""),
    }
}

/// One file on the device, metadata only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceItem {
    /// Handle valid while the device stays connected; pass the item back to download it.
    pub id: u64,
    pub name: String,
    pub size: u64,
    /// Capture time in seconds since 1970, the best the device reports.
    pub created: Option<i64>,
    pub modified: Option<i64>,
    pub uti: Option<String>,
    /// Folder on the device, e.g. `DCIM/100APPLE`.
    pub folder: String,
    pub kind: ItemKind,
    /// Id of the file this one is a sidecar of, as reported by the device.
    pub sidecar_of: Option<u64>,
    /// Id of the RAW file paired with this image, as reported by the device.
    pub paired_raw: Option<u64>,
}

/// Summary of what an import would do (`ImportPlan` of the API contract).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPlan {
    pub device_id: String,
    /// Media files on the device that were considered.
    pub total: usize,
    pub new_items: usize,
    pub new_bytes: u64,
    pub already_in_library: usize,
    pub destination: String,
    pub free_bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportStage {
    #[default]
    Idle,
    Listing,
    Copying,
    Verifying,
    /// Never set by this crate; the app uses it while it adds the placed files to its index.
    Indexing,
}

/// Progress of a run (`ImportStatus` of the API contract).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportStatus {
    pub running: bool,
    pub stage: ImportStage,
    /// New files finished: placed, dropped as duplicates or failed.
    pub done: usize,
    pub total: usize,
    pub done_bytes: u64,
    pub total_bytes: u64,
    /// Serialized as their English text; the app words them for the user from `kind` and `file`.
    pub errors: Vec<Failure>,
    pub last_import_id: Option<u64>,
}

/// One past import read from its journal (`ImportRecord` of the API contract).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportRecord {
    pub id: u64,
    pub device_name: String,
    /// Local wall-clock time, `YYYY-MM-DDTHH:MM:SS`.
    pub started_at: String,
    pub file_count: usize,
    pub bytes: u64,
    pub undone: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_follow_the_extension() {
        assert_eq!(ItemKind::from_name("IMG_0001.HEIC"), ItemKind::Image);
        assert_eq!(ItemKind::from_name("IMG_0001.mov"), ItemKind::Video);
        assert_eq!(ItemKind::from_name("IMG_0001.AAE"), ItemKind::Sidecar);
        assert_eq!(ItemKind::from_name("notes.txt"), ItemKind::Other);
        assert_eq!(ItemKind::from_name("README"), ItemKind::Other);
    }

    #[test]
    fn names_split_at_the_last_dot() {
        assert_eq!(split_name("IMG_0001.HEIC"), ("IMG_0001", "HEIC"));
        assert_eq!(split_name("a.b.jpg"), ("a.b", "jpg"));
        assert_eq!(split_name(".hidden"), (".hidden", ""));
        assert_eq!(split_name("plain"), ("plain", ""));
    }

    #[test]
    fn status_serializes_like_the_contract() {
        let status = ImportStatus {
            running: true,
            stage: ImportStage::Copying,
            last_import_id: Some(7),
            ..ImportStatus::default()
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["stage"], "copying");
        assert_eq!(json["doneBytes"], 0);
        assert_eq!(json["lastImportId"], 7);
    }
}
