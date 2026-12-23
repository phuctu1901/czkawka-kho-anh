//! `/api/sync/*`: how the phone learns which of its photos are already here. The stream is JSON lines, each
//! `{type, data, ack}`; the app sends the last `ack` of every batch back and the next stream starts after it.

use std::{collections::HashMap, io, sync::Arc};

use axum::{
    Extension, Json,
    body::{Body, Bytes},
    extract::State,
    http::{StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
};
use futures_util::stream;
use log::warn;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::{auth::Auth, wire};
use crate::{ServerError, db::Owner, error::ApiError, state::AppState};

/// Rows fetched and sent per step.
const PAGE: usize = 1000;

/// `SyncEntityType` of the traced release; acknowledgements must name one of them.
const ENTITY_TYPES: &[&str] = &[
    "AuthUserV1",
    "AuthUserV2",
    "UserV1",
    "UserDeleteV1",
    "AssetV1",
    "AssetV2",
    "AssetDeleteV1",
    "AssetExifV1",
    "AssetEditV1",
    "AssetEditDeleteV1",
    "AssetMetadataV1",
    "AssetMetadataDeleteV1",
    "AssetOcrV1",
    "AssetOcrDeleteV1",
    "PartnerV1",
    "PartnerDeleteV1",
    "PartnerAssetV1",
    "PartnerAssetV2",
    "PartnerAssetBackfillV1",
    "PartnerAssetBackfillV2",
    "PartnerAssetDeleteV1",
    "PartnerAssetExifV1",
    "PartnerAssetExifBackfillV1",
    "PartnerStackBackfillV1",
    "PartnerStackDeleteV1",
    "PartnerStackV1",
    "AlbumV1",
    "AlbumV2",
    "AlbumV3",
    "AlbumDeleteV1",
    "AlbumUserV1",
    "AlbumUserBackfillV1",
    "AlbumUserDeleteV1",
    "AlbumAssetCreateV1",
    "AlbumAssetCreateV2",
    "AlbumAssetUpdateV1",
    "AlbumAssetUpdateV2",
    "AlbumAssetBackfillV1",
    "AlbumAssetBackfillV2",
    "AlbumAssetExifCreateV1",
    "AlbumAssetExifUpdateV1",
    "AlbumAssetExifBackfillV1",
    "AlbumToAssetV1",
    "AlbumToAssetDeleteV1",
    "AlbumToAssetBackfillV1",
    "MemoryV1",
    "MemoryV2",
    "MemoryDeleteV1",
    "MemoryToAssetV1",
    "MemoryToAssetV2",
    "MemoryToAssetDeleteV1",
    "StackV1",
    "StackDeleteV1",
    "PersonV1",
    "PersonDeleteV1",
    "AssetFaceV1",
    "AssetFaceV2",
    "AssetFaceV3",
    "AssetFaceDeleteV1",
    "UserMetadataV1",
    "UserMetadataDeleteV1",
    "SyncAckV1",
    "SyncResetV1",
    "SyncCompleteV1",
    "SyncPendingResetV1",
];

#[derive(Deserialize)]
pub(crate) struct StreamBody {
    types: Vec<String>,
    #[serde(default)]
    reset: bool,
}

/// Writes lines into the response as they are produced; fails once the client is gone.
struct Lines {
    sender: mpsc::Sender<Result<Bytes, io::Error>>,
    /// Entity type to the update sequence the session acknowledged.
    checkpoints: HashMap<String, i64>,
}

struct ClientGone;

enum StreamError {
    ClientGone,
    Server(ServerError),
}

impl From<ClientGone> for StreamError {
    fn from(_: ClientGone) -> Self {
        Self::ClientGone
    }
}

impl From<ServerError> for StreamError {
    fn from(source: ServerError) -> Self {
        Self::Server(source)
    }
}

impl Lines {
    fn after(&self, entity_type: &str) -> i64 {
        self.checkpoints.get(entity_type).copied().unwrap_or(0)
    }

    fn send(&self, entity_type: &str, update_seq: i64, data: &Value) -> Result<(), ClientGone> {
        let line = json!({ "type": entity_type, "data": data, "ack": format!("{entity_type}|{update_seq}") });
        self.sender
            .blocking_send(Ok(Bytes::from(format!("{line}\n"))))
            .map_err(|_| ClientGone)
    }
}

/// The update sequence inside an acknowledgement `Type|sequence[|extra]`.
fn ack_sequence(ack: &str) -> Option<(&str, i64)> {
    let mut parts = ack.split('|');
    let entity_type = parts.next()?;
    Some((entity_type, parts.next()?.parse().ok()?))
}

fn send_users(state: &AppState, lines: &Lines, owner: &Owner, types: &[String]) -> Result<(), StreamError> {
    let (_, _, stored_bytes) = state.store.asset_totals()?;
    for (request, entity) in [
        ("AuthUsersV1", "AuthUserV1"),
        ("AuthUsersV2", "AuthUserV2"),
        ("UsersV1", "UserV1"),
    ] {
        if !types.iter().any(|wanted| wanted == request) || lines.after(entity) >= owner.update_seq {
            continue;
        }
        let data = match entity {
            "UserV1" => wire::sync_user(owner),
            _ => wire::sync_auth_user(owner, stored_bytes, entity == "AuthUserV1"),
        };
        lines.send(entity, owner.update_seq, &data)?;
    }
    Ok(())
}

fn send_assets(state: &AppState, lines: &Lines, owner: &Owner, exif: bool) -> Result<(), StreamError> {
    let entity = if exif { "AssetExifV1" } else { "AssetV2" };
    let mut after = lines.after(entity);
    if !exif {
        let mut deleted_after = lines.after("AssetDeleteV1");
        loop {
            let deletions = state.store.deletions_after(deleted_after, PAGE)?;
            for (update_seq, asset_id) in &deletions {
                lines.send("AssetDeleteV1", *update_seq, &json!({ "assetId": asset_id }))?;
                deleted_after = *update_seq;
            }
            if deletions.len() < PAGE {
                break;
            }
        }
    }
    loop {
        let rows = state.store.assets_after(after, PAGE)?;
        for row in &rows {
            let data = if exif {
                wire::sync_exif(row)
            } else {
                wire::sync_asset(row, &owner.id)
            };
            lines.send(entity, row.update_seq, &data)?;
            after = row.update_seq;
        }
        if rows.len() < PAGE {
            return Ok(());
        }
    }
}

fn send_albums(state: &AppState, lines: &Lines, owner: &Owner, types: &[String]) -> Result<(), StreamError> {
    let wants = |request: &str| types.iter().any(|wanted| wanted == request);
    for (request, entity) in [("AlbumsV2", "AlbumV2"), ("AlbumsV3", "AlbumV3")] {
        if !wants(request) {
            continue;
        }
        for album in state.store.albums_after(lines.after(entity))? {
            lines.send(entity, album.update_seq, &wire::sync_album(&album, entity == "AlbumV3"))?;
        }
    }
    if wants("AlbumUsersV1") {
        for album in state.store.albums_after(lines.after("AlbumUserV1"))? {
            let data = json!({ "albumId": album.id, "userId": owner.id, "role": "owner" });
            lines.send("AlbumUserV1", album.update_seq, &data)?;
        }
    }
    if wants("AlbumToAssetsV1") {
        let mut after = lines.after("AlbumToAssetV1");
        loop {
            let links = state.store.album_links_after(after, PAGE)?;
            for (update_seq, album_id, asset_id) in &links {
                let data = json!({ "albumId": album_id, "assetId": asset_id });
                lines.send("AlbumToAssetV1", *update_seq, &data)?;
                after = *update_seq;
            }
            if links.len() < PAGE {
                break;
            }
        }
    }
    Ok(())
}

fn send_metadata(state: &AppState, lines: &Lines) -> Result<(), StreamError> {
    let mut after = lines.after("AssetMetadataV1");
    loop {
        let items = state.store.metadata_after(after, PAGE)?;
        for (update_seq, asset_id, key, value, _) in &items {
            let value = serde_json::from_str::<Value>(value).unwrap_or(Value::Null);
            let data = json!({ "assetId": asset_id, "key": key, "value": value });
            lines.send("AssetMetadataV1", *update_seq, &data)?;
            after = *update_seq;
        }
        if items.len() < PAGE {
            return Ok(());
        }
    }
}

/// Everything the session has not acknowledged yet, in an order that keeps references valid on the phone
/// (users, assets, albums, album links, then per-asset details), closed by `SyncCompleteV1`.
fn produce(state: &AppState, lines: &Lines, owner: &Owner, types: &[String]) -> Result<(), StreamError> {
    let wants = |request: &str| types.iter().any(|wanted| wanted == request);
    send_users(state, lines, owner, types)?;
    if wants("AssetsV2") {
        send_assets(state, lines, owner, false)?;
    }
    send_albums(state, lines, owner, types)?;
    if wants("AssetExifsV1") {
        send_assets(state, lines, owner, true)?;
    }
    if wants("AssetMetadataV1") {
        send_metadata(state, lines)?;
    }
    lines.send("SyncCompleteV1", chrono::Utc::now().timestamp_millis(), &json!({}))?;
    Ok(())
}

pub(crate) async fn stream_changes(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    Json(body): Json<StreamBody>,
) -> Result<Response, ApiError> {
    let session_id = auth.session()?.device.session_id.clone();
    if body.reset {
        state.store.delete_checkpoints(&session_id, None)?;
    }
    let checkpoints = state
        .store
        .checkpoints(&session_id)?
        .iter()
        .filter_map(|(entity_type, ack)| Some((entity_type.clone(), ack_sequence(ack)?.1)))
        .collect();
    let (sender, receiver) = mpsc::channel(16);
    let lines = Lines { sender, checkpoints };
    tokio::task::spawn_blocking(move || match produce(&state, &lines, &auth.owner, &body.types) {
        Ok(()) | Err(StreamError::ClientGone) => {}
        Err(StreamError::Server(error)) => {
            warn!("Sync stream broke off: {error}");
            // A cut body makes the app retry instead of taking a short stream for a complete one.
            drop(lines.sender.blocking_send(Err(io::Error::other("sync stream failed"))));
        }
    });
    let body = Body::from_stream(stream::unfold(receiver, |mut receiver| async {
        receiver.recv().await.map(|item| (item, receiver))
    }));
    Ok(([(CONTENT_TYPE, "application/jsonlines+json")], body).into_response())
}

#[derive(Deserialize)]
pub(crate) struct AckBody {
    acks: Vec<String>,
}

pub(crate) async fn send_ack(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    Json(body): Json<AckBody>,
) -> Result<StatusCode, ApiError> {
    let session_id = &auth.session()?.device.session_id;
    let mut checkpoints = Vec::with_capacity(body.acks.len());
    for ack in body.acks {
        let entity_type = ack.split('|').next().unwrap_or_default().to_string();
        if entity_type == "SyncResetV1" {
            state.store.delete_checkpoints(session_id, None)?;
            return Ok(StatusCode::NO_CONTENT);
        }
        if !ENTITY_TYPES.contains(&entity_type.as_str()) {
            return Err(ApiError::bad_request(format!("Invalid ack type: {entity_type}")));
        }
        checkpoints.push((entity_type, ack));
    }
    state.store.set_checkpoints(session_id, &checkpoints)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn get_acks(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
) -> Result<Json<Value>, ApiError> {
    let checkpoints = state.store.checkpoints(&auth.session()?.device.session_id)?;
    Ok(Json(Value::Array(
        checkpoints
            .iter()
            .map(|(entity_type, ack)| json!({ "type": entity_type, "ack": ack }))
            .collect(),
    )))
}

#[derive(Deserialize, Default)]
pub(crate) struct DeleteAckBody {
    types: Option<Vec<String>>,
}

/// The app's own migrations call this to have some entity types sent again.
pub(crate) async fn delete_acks(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    body: Option<Json<DeleteAckBody>>,
) -> Result<StatusCode, ApiError> {
    let types = body.and_then(|Json(body)| body.types);
    state
        .store
        .delete_checkpoints(&auth.session()?.device.session_id, types.as_deref())?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledgements_carry_type_and_sequence() {
        assert_eq!(ack_sequence("AssetV2|42"), Some(("AssetV2", 42)));
        assert_eq!(ack_sequence("AssetV2|42|extra"), Some(("AssetV2", 42)));
        assert_eq!(ack_sequence("AssetV2|0198-uuid"), None);
        assert_eq!(ack_sequence("AssetV2"), None);
        assert!(ENTITY_TYPES.contains(&"SyncCompleteV1"));
    }
}
