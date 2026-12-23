//! JSON bodies in the shapes of the Immich `OpenAPI` spec (`docs/PROTOCOL.md` lists which are real).

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::Local;
use serde_json::{Value, json};

use crate::db::{AlbumRow, AssetRow, Owner, parse_wire, to_wire};

/// `UserResponseDto`.
pub(crate) fn user(owner: &Owner) -> Value {
    json!({
        "id": owner.id,
        "email": owner.email,
        "name": owner.name,
        "profileImagePath": "",
        "avatarColor": "primary",
        "profileChangedAt": owner.created_at,
    })
}

/// `UserAdminResponseDto`.
pub(crate) fn user_admin(owner: &Owner, stored_bytes: u64) -> Value {
    json!({
        "id": owner.id,
        "email": owner.email,
        "name": owner.name,
        "profileImagePath": "",
        "avatarColor": "primary",
        "profileChangedAt": owner.created_at,
        "clusterGroupId": owner.id,
        "storageLabel": null,
        "shouldChangePassword": false,
        "isAdmin": true,
        "createdAt": owner.created_at,
        "deletedAt": null,
        "updatedAt": owner.updated_at,
        "oauthId": "",
        "quotaSizeInBytes": null,
        "quotaUsageInBytes": stored_bytes,
        "status": "active",
        "license": null,
    })
}

/// `SyncAuthUserV2`; version 1 only differs by an empty string instead of `null` for `oauthId`.
pub(crate) fn sync_auth_user(owner: &Owner, stored_bytes: u64, version_one: bool) -> Value {
    json!({
        "id": owner.id,
        "email": owner.email,
        "name": owner.name,
        "avatarColor": null,
        "deletedAt": null,
        "hasProfileImage": false,
        "isAdmin": true,
        "oauthId": if version_one { json!("") } else { Value::Null },
        "pinCode": null,
        "profileChangedAt": owner.created_at,
        "quotaSizeInBytes": null,
        "quotaUsageInBytes": stored_bytes,
        "storageLabel": null,
    })
}

/// `SyncUserV1`.
pub(crate) fn sync_user(owner: &Owner) -> Value {
    json!({
        "id": owner.id,
        "email": owner.email,
        "name": owner.name,
        "avatarColor": null,
        "deletedAt": null,
        "hasProfileImage": false,
        "profileChangedAt": owner.created_at,
    })
}

/// `UserPreferencesResponseDto` with the server defaults of the traced release.
pub(crate) fn preferences() -> Value {
    json!({
        "albums": { "defaultAssetOrder": "desc" },
        "folders": { "enabled": false, "sidebarWeb": false },
        "memories": { "enabled": false, "duration": 5, "sidebarWeb": false },
        "people": { "enabled": false, "sidebarWeb": false, "minimumFaces": 3, "updateStrategy": "everyone" },
        "sharedLinks": { "enabled": false, "sidebarWeb": false },
        "ratings": { "enabled": false },
        "tags": { "enabled": false, "sidebarWeb": false },
        "emailNotifications": { "enabled": false, "albumInvite": false, "albumUpdate": false },
        "appriseNotifications": {
            "enabled": false, "albumInvite": false, "albumUpdate": false, "urls": [], "useServerConfig": false,
            "tag": "",
        },
        "download": { "archiveSize": 4_294_967_296_u64, "includeEmbeddedVideos": false },
        "purchase": { "showSupportBadge": false, "hideBuyButtonUntil": "2022-02-12T00:00:00.000Z" },
        "cast": { "gCastEnabled": false },
        "recentlyAdded": { "sidebarWeb": false },
    })
}

/// Immich's `localDateTime`: the wall-clock time where the photo was taken, written as if it were UTC. The
/// time zone of the photo is unknown here, so the server's own zone stands in.
fn local_date_time(file_created_at: Option<&str>) -> Option<String> {
    let instant = parse_wire(file_created_at?)?;
    Some(to_wire(instant.with_timezone(&Local).naive_local().and_utc()))
}

pub(crate) fn checksum_base64(row: &AssetRow) -> String {
    STANDARD.encode(&row.sha1)
}

/// `SyncAssetV2`.
pub(crate) fn sync_asset(row: &AssetRow, owner_id: &str) -> Value {
    json!({
        "id": row.id,
        "ownerId": owner_id,
        "originalFileName": row.original_file_name,
        "thumbhash": null,
        "checksum": checksum_base64(row),
        "fileCreatedAt": row.file_created_at,
        "fileModifiedAt": row.file_modified_at,
        "createdAt": row.uploaded_at,
        "localDateTime": local_date_time(row.file_created_at.as_deref()),
        "duration": row.duration_ms,
        "type": row.kind,
        "deletedAt": null,
        "isFavorite": row.is_favorite,
        "visibility": row.visibility,
        "livePhotoVideoId": row.live_photo_video_id,
        "stackId": null,
        "libraryId": null,
        "width": null,
        "height": null,
        "isEdited": false,
    })
}

/// `SyncAssetExifV1`: only what an upload tells, the server reads no EXIF.
pub(crate) fn sync_exif(row: &AssetRow) -> Value {
    json!({
        "assetId": row.id,
        "description": null,
        "exifImageWidth": null,
        "exifImageHeight": null,
        "fileSizeInByte": row.size,
        "orientation": null,
        "dateTimeOriginal": row.file_created_at,
        "modifyDate": row.file_modified_at,
        "timeZone": null,
        "latitude": null,
        "longitude": null,
        "projectionType": null,
        "city": null,
        "state": null,
        "country": null,
        "make": null,
        "model": null,
        "lensModel": null,
        "fNumber": null,
        "focalLength": null,
        "iso": null,
        "exposureTime": null,
        "profileDescription": null,
        "rating": null,
        "fps": null,
    })
}

/// `AssetResponseDto`. `originalPath` is relative so the Mac's folder layout stays private.
pub(crate) fn asset_response(row: &AssetRow, owner: &Owner) -> Value {
    let created = row.file_created_at.as_deref().unwrap_or(&row.uploaded_at);
    json!({
        "id": row.id,
        "ownerId": owner.id,
        "owner": user(owner),
        "originalFileName": row.original_file_name,
        "originalPath": row.relative_path.as_deref().unwrap_or(&row.original_file_name),
        "thumbhash": null,
        "checksum": checksum_base64(row),
        "fileCreatedAt": created,
        "fileModifiedAt": row.file_modified_at.as_deref().unwrap_or(created),
        "createdAt": row.uploaded_at,
        "updatedAt": row.uploaded_at,
        "localDateTime": local_date_time(Some(created)).unwrap_or_else(|| created.to_string()),
        "duration": row.duration_ms,
        "type": row.kind,
        "isFavorite": row.is_favorite,
        "isArchived": row.visibility == "archive",
        "isTrashed": false,
        "isOffline": false,
        "isEdited": false,
        "hasMetadata": true,
        "visibility": row.visibility,
        "livePhotoVideoId": row.live_photo_video_id,
        "libraryId": null,
        "duplicateId": null,
        "width": null,
        "height": null,
        "exifInfo": { "fileSizeInByte": row.size },
    })
}

/// `AlbumResponseDto`.
pub(crate) fn album_response(album: &AlbumRow, owner: &Owner) -> Value {
    json!({
        "id": album.id,
        "albumName": album.name,
        "description": album.description,
        "albumThumbnailAssetId": null,
        "albumUsers": [{ "role": "owner", "user": user(owner) }],
        "assetCount": album.asset_count,
        "createdAt": album.created_at,
        "updatedAt": album.updated_at,
        "hasSharedLink": false,
        "isActivityEnabled": false,
        "isPinned": false,
        "shared": false,
        "order": "desc",
    })
}

/// `SyncAlbumV3`; version 2 is the same without `isPinned`.
pub(crate) fn sync_album(album: &AlbumRow, with_pin: bool) -> Value {
    let mut value = json!({
        "id": album.id,
        "name": album.name,
        "description": album.description,
        "createdAt": album.created_at,
        "updatedAt": album.updated_at,
        "thumbnailAssetId": null,
        "isActivityEnabled": false,
        "order": "desc",
    });
    if with_pin && let Some(object) = value.as_object_mut() {
        object.insert("isPinned".to_string(), Value::Bool(false));
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_date_time_is_the_wall_clock_written_as_utc() {
        let instant = parse_wire("2024-03-05T03:00:00.000Z").unwrap();
        let wall_clock = instant.with_timezone(&Local).naive_local();
        assert_eq!(
            local_date_time(Some("2024-03-05T03:00:00.000Z")).unwrap(),
            format!("{}Z", wall_clock.format("%Y-%m-%dT%H:%M:%S%.3f"))
        );
        assert_eq!(local_date_time(None), None);
        assert_eq!(local_date_time(Some("nonsense")), None);
    }
}
