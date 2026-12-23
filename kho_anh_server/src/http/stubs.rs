//! Valid, empty answers for what a photo browser would ask and this upload-only server does not have.
//! `docs/PROTOCOL.md` lists them.

use std::sync::Arc;

use axum::{
    Json, Router,
    http::StatusCode,
    routing::{MethodRouter, get, post},
};
use serde_json::{Value, json};

use crate::{error::ApiError, state::AppState};

fn empty_list() -> MethodRouter<Arc<AppState>> {
    get(|| async { Json(json!([])) })
}

fn fixed(value: fn() -> Value) -> MethodRouter<Arc<AppState>> {
    get(move || async move { Json(value()) })
}

fn posted(value: fn() -> Value) -> MethodRouter<Arc<AppState>> {
    post(move || async move { Json(value()) })
}

fn not_there(what: &'static str) -> MethodRouter<Arc<AppState>> {
    get(move || async move { ApiError::not_found(what) })
}

fn no_content() -> StatusCode {
    StatusCode::NO_CONTENT
}

fn empty_search() -> Value {
    json!({
        "albums": { "total": 0, "count": 0, "items": [], "facets": [] },
        "assets": { "total": 0, "count": 0, "items": [], "facets": [], "nextPage": null, "nextCursor": null },
    })
}

fn empty_people() -> Value {
    json!({ "people": [], "total": 0, "hidden": 0, "hasNextPage": false })
}

/// `TimeBucketAssetResponseDto` is column-oriented: an empty bucket is every column empty.
fn empty_bucket() -> Value {
    json!({
        "id": [], "ownerId": [], "ratio": [], "isFavorite": [], "visibility": [], "isTrashed": [], "isImage": [],
        "thumbhash": [], "fileCreatedAt": [], "createdAt": [], "localOffsetHours": [], "duration": [],
        "projectionType": [], "livePhotoVideoId": [], "city": [], "country": [],
    })
}

/// Routes with a canned answer; they sit behind the same authentication as the real ones.
pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/timeline/buckets", empty_list())
        .route("/timeline/bucket", fixed(empty_bucket))
        .route("/memories", empty_list())
        .route("/partners", empty_list())
        .route("/shared-links", empty_list())
        .route("/stacks", empty_list().post(super::assets::create_stack))
        .route("/tags", empty_list())
        .route("/notifications", empty_list())
        .route("/activities", empty_list())
        .route("/duplicates", empty_list())
        .route("/faces", empty_list())
        .route("/libraries", empty_list())
        .route("/passkeys", empty_list())
        .route("/map/markers", empty_list())
        .route("/people", fixed(empty_people))
        .route("/search/explore", empty_list())
        .route("/search/cities", empty_list())
        .route("/search/suggestions", empty_list())
        .route("/search/person", empty_list())
        .route("/search/places", empty_list())
        .route("/search/metadata", posted(empty_search))
        .route("/search/smart", posted(empty_search))
        .route("/search/random", posted(|| json!([])))
        .route("/search/large-assets", posted(|| json!([])))
        .route("/view/folder", empty_list())
        .route("/view/folder/unique-paths", empty_list())
        .route("/users/me/onboarding", fixed(|| json!({ "isOnboarded": true })))
        .route("/users/me/license", not_there("License not found"))
        .route("/server/license", not_there("License not found"))
        .route("/users/{id}/profile-image", not_there("Profile image not found"))
        .route("/people/{id}/thumbnail", not_there("Thumbnail not found"))
        .route("/assets/{id}/thumbnail", not_there("Thumbnail not found"))
        .route(
            "/assets/{id}/original",
            not_there("Viewing files is not supported by this server"),
        )
        .route(
            "/assets/{id}/video/playback",
            not_there("Viewing files is not supported by this server"),
        )
        .route("/trash/empty", posted(|| json!({ "count": 0 })))
        .route("/trash/restore", posted(|| json!({ "count": 0 })))
        .route("/trash/restore/assets", posted(|| json!({ "count": 0 })))
        .route("/auth/session/lock", post(|| async { no_content() }))
}
