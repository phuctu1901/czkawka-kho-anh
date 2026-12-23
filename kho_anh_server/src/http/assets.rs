//! Asset endpoints besides the upload itself: "do you have these checksums", one asset's details, the metadata
//! the phone attaches (its iCloud ids), and albums.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{auth::Auth, upload::parse_checksum, wire};
use crate::{
    db::{AlbumAdd, AssetRow},
    error::ApiError,
    state::AppState,
};

#[derive(Deserialize)]
pub(crate) struct BulkCheckBody {
    assets: Vec<BulkCheckItem>,
}

#[derive(Deserialize)]
struct BulkCheckItem {
    id: String,
    checksum: String,
}

/// The Immich CLI and immich-go ask this before sending bytes.
pub(crate) async fn bulk_upload_check(
    State(state): State<Arc<AppState>>,
    Json(body): Json<BulkCheckBody>,
) -> Result<Json<Value>, ApiError> {
    let mut results = Vec::with_capacity(body.assets.len());
    for item in body.assets {
        let existing = match parse_checksum(&item.checksum) {
            Some(sha1) => state.store.asset_by_sha1(&sha1)?,
            None => None,
        };
        results.push(match existing {
            Some(asset) => json!({
                "id": item.id, "action": "reject", "reason": "duplicate", "assetId": asset.id, "isTrashed": false,
            }),
            None => json!({ "id": item.id, "action": "accept" }),
        });
    }
    Ok(Json(json!({ "results": results })))
}

fn known_asset(state: &AppState, id: &str) -> Result<AssetRow, ApiError> {
    state
        .store
        .asset_by_id(id)?
        .ok_or_else(|| ApiError::bad_request("Not found or no asset.read access"))
}

pub(crate) async fn asset_info(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(wire::asset_response(&known_asset(&state, &id)?, &auth.owner)))
}

fn metadata_json(asset_id: &str, key: &str, value: &str, updated_at: &str, with_asset: bool) -> Value {
    let mut item = json!({
        "key": key,
        "value": serde_json::from_str::<Value>(value).unwrap_or(Value::Null),
        "updatedAt": updated_at,
    });
    if with_asset && let Some(object) = item.as_object_mut() {
        object.insert("assetId".to_string(), Value::String(asset_id.to_string()));
    }
    item
}

pub(crate) async fn asset_metadata(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    known_asset(&state, &id)?;
    let items = state.store.metadata_of(&id)?;
    Ok(Json(Value::Array(
        items
            .iter()
            .map(|(_, asset_id, key, value, updated_at)| metadata_json(asset_id, key, value, updated_at, false))
            .collect(),
    )))
}

#[derive(Deserialize)]
pub(crate) struct MetadataItems<T> {
    items: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BulkMetadataItem {
    asset_id: String,
    key: String,
    value: Value,
}

/// `PUT /assets/metadata`: the iOS app stores each photo's iCloud id here and reads it back through the sync
/// stream; without the round trip it would send all of them again on every launch.
pub(crate) async fn upsert_bulk_metadata(
    State(state): State<Arc<AppState>>,
    Json(body): Json<MetadataItems<BulkMetadataItem>>,
) -> Result<Json<Value>, ApiError> {
    let mut stored = Vec::with_capacity(body.items.len());
    for item in body.items {
        let value = item.value.to_string();
        if let Some(updated_at) = state.store.upsert_metadata(&item.asset_id, &item.key, &value)? {
            stored.push(metadata_json(&item.asset_id, &item.key, &value, &updated_at, true));
        }
    }
    Ok(Json(Value::Array(stored)))
}

#[derive(Deserialize)]
pub(crate) struct MetadataItem {
    key: String,
    value: Value,
}

pub(crate) async fn upsert_asset_metadata(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<MetadataItems<MetadataItem>>,
) -> Result<Json<Value>, ApiError> {
    known_asset(&state, &id)?;
    for item in body.items {
        state.store.upsert_metadata(&id, &item.key, &item.value.to_string())?;
    }
    asset_metadata(State(state), Path(id)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StackBody {
    asset_ids: Vec<String>,
}

/// The app stacks a re-uploaded edit on its original. Stacks are not kept; the answer has the right shape so
/// the app moves on.
pub(crate) async fn create_stack(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    Json(body): Json<StackBody>,
) -> Result<Response, ApiError> {
    let assets = body
        .asset_ids
        .iter()
        .map(|id| known_asset(&state, id))
        .collect::<Result<Vec<_>, _>>()?;
    let primary = assets
        .first()
        .ok_or_else(|| ApiError::bad_request("assetIds must not be empty"))?;
    let value = json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "primaryAssetId": primary.id,
        "assets": assets.iter().map(|asset| wire::asset_response(asset, &auth.owner)).collect::<Vec<_>>(),
    });
    Ok((StatusCode::CREATED, Json(value)).into_response())
}

/// Deleting from the phone must never remove files on the Mac.
pub(crate) async fn refuse_delete() -> ApiError {
    ApiError::bad_request("Deleting is not supported by this server")
}

pub(crate) async fn albums(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
) -> Result<Json<Value>, ApiError> {
    let albums = state.store.albums_after(0)?;
    Ok(Json(Value::Array(
        albums
            .iter()
            .map(|album| wire::album_response(album, &auth.owner))
            .collect(),
    )))
}

pub(crate) async fn album_statistics(State(state): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    let count = state.store.albums_after(0)?.len();
    Ok(Json(json!({ "owned": count, "shared": 0, "notShared": count })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateAlbumBody {
    album_name: String,
    description: Option<String>,
    #[serde(default)]
    asset_ids: Vec<String>,
}

pub(crate) async fn create_album(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    Json(body): Json<CreateAlbumBody>,
) -> Result<Response, ApiError> {
    let album = state
        .store
        .create_album(&body.album_name, body.description.as_deref().unwrap_or_default())?;
    state.store.add_album_assets(&album.id, &body.asset_ids)?;
    let album = state.store.album_by_id(&album.id)?.unwrap_or(album);
    Ok((StatusCode::CREATED, Json(wire::album_response(&album, &auth.owner))).into_response())
}

pub(crate) async fn album_info(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let album = state
        .store
        .album_by_id(&id)?
        .ok_or_else(|| ApiError::bad_request("Album not found"))?;
    Ok(Json(wire::album_response(&album, &auth.owner)))
}

#[derive(Deserialize)]
pub(crate) struct IdsBody {
    ids: Vec<String>,
}

pub(crate) async fn add_album_assets(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<IdsBody>,
) -> Result<Json<Value>, ApiError> {
    state
        .store
        .album_by_id(&id)?
        .ok_or_else(|| ApiError::bad_request("Album not found"))?;
    let results = state.store.add_album_assets(&id, &body.ids)?;
    Ok(Json(Value::Array(
        body.ids
            .iter()
            .zip(results)
            .map(|(asset_id, result)| match result {
                AlbumAdd::Added => json!({ "id": asset_id, "success": true }),
                AlbumAdd::Duplicate => json!({ "id": asset_id, "success": false, "error": "duplicate" }),
                AlbumAdd::NotFound => json!({ "id": asset_id, "success": false, "error": "not_found" }),
            })
            .collect(),
    )))
}
