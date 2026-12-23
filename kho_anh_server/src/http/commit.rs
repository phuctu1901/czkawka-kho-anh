//! The second half of an upload: check the form fields, refuse duplicates, place the file, record the asset.
//! Runs on a blocking thread and is serialized, so "is this content new" and "store it" cannot interleave.

use std::{collections::HashMap, sync::PoisonError};

use chrono::{DateTime, Utc};
use log::{error, info};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    upload::{Flight, Received},
    wire,
};
use crate::{
    ServerError, StoredFile, UploadOutcome,
    db::{AssetRow, NewAsset, parse_wire, to_wire},
    error::ApiError,
    state::AppState,
    storage::{Companion, StagedUpload, dotted_extension, sanitize_file_name},
    version::{IMAGE_EXTENSIONS, VIDEO_EXTENSIONS},
};

const VISIBILITIES: [&str; 4] = ["archive", "timeline", "hidden", "locked"];

/// The form fields of an upload, validated.
pub(crate) struct UploadFields {
    file_name: String,
    kind: &'static str,
    created_at: DateTime<Utc>,
    modified_at: DateTime<Utc>,
    duration_ms: Option<i64>,
    is_favorite: bool,
    visibility: String,
    live_photo_video_id: Option<String>,
    metadata: Vec<MetadataField>,
    /// `fileSize`, sent by the CLI.
    pub(crate) declared_size: Option<u64>,
    device_id: Option<String>,
    device_asset_id: Option<String>,
}

#[derive(Deserialize)]
struct MetadataField {
    key: String,
    value: Value,
}

pub(crate) struct Committed {
    pub(crate) asset_id: String,
    pub(crate) created: bool,
}

/// RFC 3339 as the apps send it; a time without a zone is taken as UTC, which is what they mean.
fn lenient_date(text: &str) -> Option<DateTime<Utc>> {
    parse_wire(text).or_else(|| {
        chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f")
            .ok()
            .map(|naive| naive.and_utc())
    })
}

fn required_date(fields: &HashMap<String, String>, name: &str) -> Result<DateTime<Utc>, ApiError> {
    fields
        .get(name)
        .and_then(|text| lenient_date(text.trim()))
        .ok_or_else(|| ApiError::bad_request(format!("{name} must be an ISO 8601 date-time")))
}

fn asset_kind(file_name: &str) -> Option<&'static str> {
    let extension = dotted_extension(file_name);
    if IMAGE_EXTENSIONS.contains(&extension.as_str()) {
        Some("IMAGE")
    } else if VIDEO_EXTENSIONS.contains(&extension.as_str()) {
        Some("VIDEO")
    } else {
        None
    }
}

impl UploadFields {
    pub(crate) fn parse(fields: &HashMap<String, String>, part_name: Option<&str>) -> Result<Self, ApiError> {
        let text = |name: &str| {
            fields
                .get(name)
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
        };
        let raw_name = text("filename").or(part_name).unwrap_or_default();
        let file_name = sanitize_file_name(raw_name);
        let kind = asset_kind(&file_name)
            .ok_or_else(|| ApiError::bad_request(format!("Unsupported file type {}", sanitize_file_name(raw_name))))?;
        let visibility = text("visibility").unwrap_or("timeline");
        if !VISIBILITIES.contains(&visibility) {
            return Err(ApiError::bad_request("visibility is not a known value"));
        }
        let declared_size = match text("fileSize") {
            None => None,
            Some(value) => Some(
                value
                    .parse::<u64>()
                    .map_err(|_| ApiError::bad_request("fileSize must be a whole number"))?,
            ),
        };
        // Optional extras never cost an upload: what cannot be read is left out.
        let duration_ms = text("duration")
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|duration| *duration > 0);
        let metadata = text("metadata")
            .and_then(|json| serde_json::from_str(json).ok())
            .unwrap_or_default();
        let live_photo_video_id = text("livePhotoVideoId").map(str::to_string);
        if live_photo_video_id
            .as_ref()
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_err())
        {
            return Err(ApiError::bad_request("livePhotoVideoId must be a UUID"));
        }
        Ok(Self {
            file_name,
            kind,
            created_at: required_date(fields, "fileCreatedAt")?,
            modified_at: required_date(fields, "fileModifiedAt")?,
            duration_ms,
            is_favorite: text("isFavorite") == Some("true"),
            visibility: visibility.to_string(),
            live_photo_video_id,
            metadata,
            declared_size,
            device_id: text("deviceId").map(str::to_string),
            device_asset_id: text("deviceAssetId").map(str::to_string),
        })
    }
}

fn sink_failed(error: &crate::SinkError) -> ApiError {
    error!("Cannot place an upload: {error}");
    ApiError::internal()
}

fn stored_file(
    state: &AppState,
    flight: &Flight,
    row: &AssetRow,
    companion_moved: Option<(String, String)>,
) -> StoredFile {
    let root = state.sink.root();
    StoredFile {
        asset_id: row.id.clone(),
        path: row.relative_path.as_ref().map(|relative| root.join(relative)),
        original_file_name: row.original_file_name.clone(),
        size: row.size,
        sha1: hex::encode(&row.sha1),
        blake3: row.blake3.clone(),
        file_created_at: row.file_created_at.clone(),
        live_photo_video_id: row.live_photo_video_id.clone(),
        companion_moved: companion_moved.map(|(from, to)| (root.join(from), root.join(to))),
        device: flight.device.clone(),
    }
}

/// Tells open apps about the new asset the way Immich does once its metadata job is done.
fn announce(state: &AppState, row: &AssetRow, owner_id: &str) {
    if row.visibility != "timeline" && row.visibility != "archive" {
        return;
    }
    let payload =
        json!(["AssetUploadReadyV2", { "asset": wire::sync_asset(row, owner_id), "exif": wire::sync_exif(row) }]);
    // No app connected is fine.
    drop(state.hub.send(format!("42{payload}").into()));
}

fn store_metadata(state: &AppState, asset_id: &str, metadata: &[MetadataField]) -> Result<(), ServerError> {
    for item in metadata {
        state
            .store
            .upsert_metadata(asset_id, &item.key, &item.value.to_string())?;
    }
    Ok(())
}

fn companion_of(state: &AppState, fields: &UploadFields) -> Result<Option<(AssetRow, Option<Companion>)>, ApiError> {
    let Some(video_id) = &fields.live_photo_video_id else {
        return Ok(None);
    };
    let video = state
        .store
        .asset_by_id(video_id)?
        .ok_or_else(|| ApiError::bad_request("Live photo video not found"))?;
    let companion = video.relative_path.clone().map(|relative_path| Companion {
        relative_path,
        original_name: video.original_file_name.clone(),
    });
    Ok(Some((video, companion)))
}

pub(crate) fn commit(
    state: &AppState,
    flight: &Flight,
    received: &Received,
    fields: &UploadFields,
) -> Result<Committed, ApiError> {
    let _serialized = state.place_lock.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = state.store.asset_by_sha1(&received.sha1)? {
        info!("Upload {:?} is a duplicate of asset {}", fields.file_name, existing.id);
        flight.finish(UploadOutcome::Duplicate {
            asset_id: existing.id.clone(),
        });
        return Ok(Committed {
            asset_id: existing.id,
            created: false,
        });
    }
    let video = companion_of(state, fields)?;
    let mut companion_moved = None;
    let relative_path = if state.sink.has_file(&received.blake3, received.size) {
        info!(
            "Upload {:?} is already in the library; recording it only",
            fields.file_name
        );
        None
    } else {
        let staged = StagedUpload {
            staged_path: received.staged.path.clone(),
            file_name: fields.file_name.clone(),
            size: received.size,
            sha1: received.sha1,
            blake3: received.blake3.clone(),
            file_created_at: Some(fields.created_at),
            file_modified_at: Some(fields.modified_at),
            device: flight.device.clone(),
            companion: video.as_ref().and_then(|(_, companion)| companion.clone()),
        };
        let placed = state.sink.place(&staged).map_err(|e| sink_failed(&e))?;
        if let (Some((video, companion)), Some(moved)) = (&video, &placed.companion_moved_to) {
            state.store.set_asset_path(&video.id, moved)?;
            companion_moved = companion
                .as_ref()
                .map(|companion| (companion.relative_path.clone(), moved.clone()));
        }
        Some(placed.relative_path)
    };
    let row = state.store.insert_asset(NewAsset {
        sha1: received.sha1.to_vec(),
        blake3: received.blake3.clone(),
        size: received.size,
        original_file_name: fields.file_name.clone(),
        relative_path,
        kind: fields.kind.to_string(),
        file_created_at: Some(to_wire(fields.created_at)),
        file_modified_at: Some(to_wire(fields.modified_at)),
        duration_ms: fields.duration_ms,
        is_favorite: fields.is_favorite,
        visibility: fields.visibility.clone(),
        live_photo_video_id: fields.live_photo_video_id.clone(),
        device_id: fields.device_id.clone(),
        device_asset_id: fields.device_asset_id.clone(),
        session_id: Some(flight.device.session_id.clone()),
    })?;
    store_metadata(state, &row.id, &fields.metadata)?;
    info!(
        "Stored {:?} ({} bytes) as {:?}",
        row.original_file_name, row.size, row.relative_path
    );
    announce(state, &row, &state.store.owner()?.map_or_default(|owner| owner.id));
    flight.finish(UploadOutcome::Stored(Box::new(stored_file(
        state,
        flight,
        &row,
        companion_moved,
    ))));
    Ok(Committed {
        asset_id: row.id,
        created: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect()
    }

    const DATES: [(&str, &str); 2] = [
        ("fileCreatedAt", "2024-03-05T03:00:00.000Z"),
        ("fileModifiedAt", "2024-03-06T03:00:00.000Z"),
    ];

    #[test]
    fn the_filename_field_wins_and_is_sanitized() {
        let mut fields = form(&DATES);
        fields.insert("filename".into(), "../../IMG_1.HEIC".into());
        let parsed = UploadFields::parse(&fields, Some("CAP_tmp.jpg")).ok().unwrap();
        assert_eq!(parsed.file_name, "IMG_1.HEIC");
        assert_eq!(parsed.kind, "IMAGE");
        assert_eq!(parsed.visibility, "timeline");
        assert_eq!(parsed.duration_ms, None);

        let parsed = UploadFields::parse(&form(&DATES), Some("clip.MOV")).ok().unwrap();
        assert_eq!((parsed.file_name.as_str(), parsed.kind), ("clip.MOV", "VIDEO"));
    }

    #[test]
    fn bad_fields_are_refused() {
        let refused = |pairs: &[(&str, &str)], part: &str| {
            let mut fields = form(&DATES);
            fields.extend(form(pairs));
            UploadFields::parse(&fields, Some(part))
                .err()
                .map(|error| error.message)
        };
        assert_eq!(refused(&[], "run.sh").unwrap(), "Unsupported file type run.sh");
        assert!(refused(&[("visibility", "public")], "a.jpg").is_some());
        assert!(refused(&[("livePhotoVideoId", "1")], "a.jpg").is_some());
        assert!(refused(&[("fileSize", "big")], "a.jpg").is_some());
        assert!(refused(&[("duration", "soon"), ("metadata", "{")], "a.jpg").is_none());
        assert!(refused(&[("fileCreatedAt", "2024-03-05T10:00:00.123456")], "a.jpg").is_none());
        assert!(refused(&[("fileCreatedAt", "yesterday")], "a.jpg").is_some());
        assert!(refused(&[("duration", "1500"), ("isFavorite", "true")], "a.jpg").is_none());
        assert!(UploadFields::parse(&HashMap::new(), Some("a.jpg")).is_err());
    }
}
