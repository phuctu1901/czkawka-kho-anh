//! What the server tells the app: events while it runs and a status snapshot on demand.

use std::{net::SocketAddr, path::PathBuf};

use serde::Serialize;

/// The client behind a session, as it described itself at login.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    /// Session id for logins, API key id for keys.
    pub session_id: String,
    /// `iOS`, `Android`, or what the user agent says.
    pub device_type: Option<String>,
    /// Hardware model, for example `iPhone15,2`.
    pub device_model: Option<String>,
    pub app_version: Option<String>,
}

impl DeviceInfo {
    /// Short label for lists and journals.
    pub fn label(&self) -> String {
        match (&self.device_model, &self.device_type) {
            (Some(model), _) => format!("{model} (Immich)"),
            (None, Some(kind)) => format!("{kind} (Immich)"),
            (None, None) => "Immich".to_string(),
        }
    }
}

/// A file that reached the library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFile {
    pub asset_id: String,
    /// Absolute path in the library; `None` when the library already had the content elsewhere.
    pub path: Option<PathBuf>,
    pub original_file_name: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha1: String,
    pub blake3: String,
    /// Client creation time, RFC 3339 UTC.
    pub file_created_at: Option<String>,
    /// Asset id of the video half when this is the photo of a Live Photo.
    pub live_photo_video_id: Option<String>,
    /// The video half of this Live Photo when placing the photo renamed it: absolute `(from, to)`.
    pub companion_moved: Option<(PathBuf, PathBuf)>,
    pub device: DeviceInfo,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UploadOutcome {
    Stored(Box<StoredFile>),
    /// The content was uploaded before; nothing was written.
    #[serde(rename_all = "camelCase")]
    Duplicate {
        asset_id: String,
    },
    /// Refused or broken off; `reason` is English, for the log.
    #[serde(rename_all = "camelCase")]
    Failed {
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ServerEvent {
    #[serde(rename_all = "camelCase")]
    Started {
        address: SocketAddr,
    },
    Stopped,
    /// A successful login.
    #[serde(rename_all = "camelCase")]
    DeviceConnected {
        device: DeviceInfo,
    },
    #[serde(rename_all = "camelCase")]
    DeviceLoggedOut {
        session_id: String,
    },
    #[serde(rename_all = "camelCase")]
    LoginFailed {
        remote: String,
        locked_out: bool,
    },
    #[serde(rename_all = "camelCase")]
    UploadStarted {
        upload_id: u64,
        device: DeviceInfo,
        /// Size of the whole request when the client announced it; a little more than the file.
        expected_bytes: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    UploadProgress {
        upload_id: u64,
        file_name: Option<String>,
        received_bytes: u64,
        expected_bytes: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    UploadFinished {
        upload_id: u64,
        outcome: UploadOutcome,
    },
    /// An upload was refused because the destination is below the floor.
    #[serde(rename_all = "camelCase")]
    LowDiskSpace {
        free_bytes: u64,
        floor_bytes: u64,
    },
}

/// A device that holds a session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStatus {
    pub device: DeviceInfo,
    /// RFC 3339 UTC.
    pub created_at: String,
    pub last_seen_at: String,
    /// The app is open right now (its websocket is connected).
    pub online: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastUpload {
    pub at: String,
    pub file: StoredFile,
}

/// Snapshot from [`crate::Handle::status`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub address: SocketAddr,
    pub started_at: String,
    pub immich_version: String,
    pub devices: Vec<DeviceStatus>,
    pub uploads_in_flight: usize,
    /// Since the server started.
    pub last_upload: Option<LastUpload>,
    /// Everything ever stored through this server.
    pub stored_files: u64,
    pub stored_bytes: u64,
}
