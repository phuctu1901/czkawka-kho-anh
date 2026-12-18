//! Types shared with the frontend; field names follow `api-contract.md` (camelCase JSON).

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum AssetKind {
    Image,
    Video,
}

impl AssetKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "image" => Some(Self::Image),
            "video" => Some(Self::Video),
            _ => None,
        }
    }
}

/// Where `takenAt` came from, most trustworthy first.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum DateSource {
    Exif,
    FileName,
    FolderName,
    ModificationTime,
}

impl DateSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exif => "exif",
            Self::FileName => "fileName",
            Self::FolderName => "folderName",
            Self::ModificationTime => "modificationTime",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "exif" => Some(Self::Exif),
            "fileName" => Some(Self::FileName),
            "folderName" => Some(Self::FolderName),
            "modificationTime" => Some(Self::ModificationTime),
            _ => None,
        }
    }
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AssetSummary {
    pub id: i64,
    pub kind: AssetKind,
    pub width: u32,
    pub height: u32,
    pub taken_at: Option<String>,
    pub duration_ms: Option<i64>,
    pub favorite: bool,
    pub broken: bool,
    pub offline: bool,
    pub live_photo_video_id: Option<i64>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct AssetFilter {
    pub favorites: Option<bool>,
    pub album_id: Option<i64>,
    pub person_id: Option<i64>,
    pub trashed: Option<bool>,
    pub undated: Option<bool>,
    pub kind: Option<AssetKind>,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TimelineBucket {
    pub key: String,
    pub count: i64,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRef {
    pub id: i64,
    pub name: String,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AssetPerson {
    pub id: i64,
    pub name: Option<String>,
    pub face_id: i64,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AssetDetail {
    #[serde(flatten)]
    pub summary: AssetSummary,
    pub path: String,
    pub file_name: String,
    pub size: i64,
    pub modified_at: String,
    pub date_source: Option<DateSource>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    pub f_number: Option<f64>,
    pub exposure_time: Option<f64>,
    pub iso: Option<i64>,
    pub focal_length: Option<f64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub trashed_at: Option<String>,
    pub albums: Vec<AlbumRef>,
    pub people: Vec<AssetPerson>,
    pub backup_state: crate::backup::BackupState,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub id: i64,
    pub name: String,
    pub count: i64,
    pub cover_id: Option<i64>,
    pub updated_at: String,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub year: i32,
    pub years_ago: i32,
    pub assets: Vec<AssetSummary>,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MapPoint {
    pub id: i64,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: i64,
    pub name: Option<String>,
    pub face_count: i64,
    pub cover_face_id: i64,
    pub hidden: bool,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub enum IndexStage {
    #[default]
    Idle,
    Scanning,
    Reading,
    Thumbnails,
    Faces,
    Clip,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    pub roots: Vec<String>,
    /// Roots that cannot be reached now (drive unplugged).
    pub offline_roots: Vec<String>,
    pub running: bool,
    pub stage: IndexStage,
    pub done: u64,
    pub total: u64,
    pub asset_count: i64,
    pub last_indexed_at: Option<String>,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct MlStatus {
    pub models_ready: bool,
    pub downloading: bool,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub clip_done: i64,
    pub faces_done: i64,
    pub total: i64,
    pub running: bool,
    /// The image models are loading; the first time on `CoreML` this compiles them for minutes.
    pub preparing: bool,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct EmptyTrashResult {
    pub moved: u32,
    pub errors: Vec<String>,
}
