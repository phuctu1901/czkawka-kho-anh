//! What the app asks before and right after login: where the API is, which version it speaks, what it offers.

use std::sync::Arc;

use axum::{Extension, Json, extract::State};
use serde_json::{Value, json};

use super::{auth::Auth, wire};
use crate::{
    error::ApiError,
    state::AppState,
    storage::volume_bytes,
    version::{self, IMAGE_EXTENSIONS, SIDECAR_EXTENSIONS, VIDEO_EXTENSIONS},
};

const MAP_LIGHT_STYLE: &str = "https://tiles.immich.cloud/v1/style/light.json";
const MAP_DARK_STYLE: &str = "https://tiles.immich.cloud/v1/style/dark.json";
const OAUTH_BUTTON_TEXT: &str = "Login with OAuth";

pub(crate) async fn well_known() -> Json<Value> {
    Json(json!({ "api": { "endpoint": "/api" } }))
}

pub(crate) async fn ping() -> Json<Value> {
    Json(json!({ "res": "pong" }))
}

pub(crate) async fn server_version() -> Json<Value> {
    Json(version::version_json())
}

pub(crate) async fn version_history() -> Json<Value> {
    Json(json!([]))
}

/// Only password login is on; everything a photo browser would need is off.
pub(crate) async fn features() -> Json<Value> {
    Json(json!({
        "smartSearch": false,
        "facialRecognition": false,
        "duplicateDetection": false,
        "map": false,
        "reverseGeocoding": false,
        "importFaces": false,
        "sidecar": false,
        "search": false,
        "trash": false,
        "oauth": false,
        "oauthAutoLaunch": false,
        "ocr": false,
        "passwordLogin": true,
        "configFile": false,
        "email": false,
        "realtimeTranscoding": false,
    }))
}

pub(crate) async fn config(State(state): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({
        "loginPageMessage": "",
        "trashDays": 30,
        "userDeleteDelay": 7,
        "oauthButtonText": OAUTH_BUTTON_TEXT,
        "oauthAccountManagementUrl": "",
        "isInitialized": state.store.owner()?.is_some(),
        "isOnboarded": true,
        "externalDomain": "",
        "publicUsers": false,
        "mapDarkStyleUrl": MAP_DARK_STYLE,
        "mapLightStyleUrl": MAP_LIGHT_STYLE,
        "maintenanceMode": false,
        "minFaces": 3,
    })))
}

pub(crate) async fn public_config() -> Json<Value> {
    Json(json!({
        "ffmpeg": { "realtime": { "enabled": false } },
        "map": { "enabled": false, "lightStyle": MAP_LIGHT_STYLE, "darkStyle": MAP_DARK_STYLE },
        "oauth": { "enabled": false, "autoLaunch": false, "buttonText": OAUTH_BUTTON_TEXT },
        "passkey": { "enabled": false },
        "passwordLogin": { "enabled": true },
        "server": { "loginPageMessage": "" },
    }))
}

pub(crate) async fn media_types() -> Json<Value> {
    Json(json!({ "image": IMAGE_EXTENSIONS, "video": VIDEO_EXTENSIONS, "sidecar": SIDECAR_EXTENSIONS }))
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in UNITS.iter().skip(1) {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    if unit == "B" {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {unit}")
    }
}

/// Space of the volume the library is on, so the app's "server storage" bar tells the truth.
pub(crate) async fn storage(State(state): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    let (available, total) = volume_bytes(state.sink.root()).unwrap_or((0, 0));
    let used = total.saturating_sub(available);
    let percentage = if total == 0 {
        0.0
    } else {
        ((used as f64 / total as f64) * 10_000.0).round() / 100.0
    };
    Ok(Json(json!({
        "diskAvailable": human_size(available),
        "diskAvailableRaw": available,
        "diskSize": human_size(total),
        "diskSizeRaw": total,
        "diskUse": human_size(used),
        "diskUseRaw": used,
        "diskUsagePercentage": percentage,
    })))
}

pub(crate) async fn about() -> Json<Value> {
    let version = version::version_text();
    Json(json!({
        "version": version,
        "versionUrl": format!("https://github.com/immich-app/immich/releases/tag/{version}"),
        "licensed": false,
        "build": "kho-anh-server",
        "repository": "immich-app/immich",
    }))
}

pub(crate) async fn version_check() -> Json<Value> {
    Json(json!({ "checkedAt": null, "releaseVersion": null }))
}

pub(crate) async fn asset_statistics(State(state): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    let (images, videos, _) = state.store.asset_totals()?;
    Ok(Json(
        json!({ "images": images, "videos": videos, "total": images + videos }),
    ))
}

pub(crate) async fn server_statistics(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
) -> Result<Json<Value>, ApiError> {
    let (images, videos, bytes) = state.store.asset_totals()?;
    Ok(Json(json!({
        "photos": images,
        "videos": videos,
        "usage": bytes,
        "usagePhotos": 0,
        "usageVideos": 0,
        "usageByUser": [{
            "userId": auth.owner.id,
            "userName": auth.owner.name,
            "photos": images,
            "videos": videos,
            "usage": bytes,
            "usagePhotos": 0,
            "usageVideos": 0,
            "quotaSizeInBytes": null,
        }],
    })))
}

pub(crate) fn user_admin_json(state: &AppState, auth: &Auth) -> Result<Value, ApiError> {
    let (_, _, bytes) = state.store.asset_totals()?;
    Ok(wire::user_admin(&auth.owner, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_the_immich_server() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1536), "1.5 KiB");
        assert_eq!(human_size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }
}
