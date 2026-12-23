//! The HTTP surface: which path goes where, and the limits every request passes through.

mod account;
mod assets;
mod auth;
mod commit;
mod discovery;
mod socket;
mod stubs;
mod sync;
mod upload;
mod wire;

use std::sync::Arc;

use axum::{
    Router,
    extract::{DefaultBodyLimit, OriginalUri, Request, State},
    http::Method,
    middleware::{self, Next},
    response::Response,
    routing::{delete, get, post, put},
};
use log::{debug, error};

use crate::{error::ApiError, state::AppState};

/// Runs database and file work off the async threads.
pub(crate) async fn blocking<T, E, F>(work: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    E: Into<ApiError> + Send + 'static,
    F: FnOnce() -> Result<T, E> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(Into::into),
        Err(join_error) => {
            error!("A request task failed: {join_error}");
            Err(ApiError::internal())
        }
    }
}

/// Bounds the time to an answer. Uploads are exempt (they have an idle timeout instead); streamed bodies and
/// websockets start after the answer and are not affected.
async fn time_limit(State(state): State<Arc<AppState>>, request: Request, next: Next) -> Result<Response, ApiError> {
    tokio::time::timeout(state.limits.request_timeout, next.run(request))
        .await
        .map_err(|_| ApiError::new(axum::http::StatusCode::REQUEST_TIMEOUT, "Request timed out"))
}

/// Paths only: queries can carry keys and are never logged.
async fn trace(OriginalUri(uri): OriginalUri, method: Method, request: Request, next: Next) -> Response {
    let response = next.run(request).await;
    debug!("{method} {} -> {}", uri.path(), response.status().as_u16());
    response
}

async fn unknown_api_route(
    State(state): State<Arc<AppState>>,
    OriginalUri(uri): OriginalUri,
    method: Method,
) -> ApiError {
    state.note_unknown_route(method.as_str(), uri.path());
    ApiError::not_found(format!("Cannot {method} {}", uri.path()))
}

/// Open to anyone who can reach the port: discovery, version negotiation and the login itself.
fn public_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/server/ping", get(discovery::ping))
        .route("/server/version", get(discovery::server_version))
        .route("/server/version-history", get(discovery::version_history))
        .route("/server/features", get(discovery::features))
        .route("/server/config", get(discovery::config))
        .route("/server/media-types", get(discovery::media_types))
        .route("/public/config", get(discovery::public_config))
        .route("/auth/login", post(account::login))
}

fn protected_routes(state: &Arc<AppState>) -> Router<Arc<AppState>> {
    let upload = Router::new()
        .route("/assets", post(upload::upload_asset).delete(assets::refuse_delete))
        .layer(DefaultBodyLimit::disable());
    let timed = Router::new()
        .route("/auth/logout", post(account::logout))
        .route("/auth/validateToken", post(account::validate_token))
        .route("/auth/status", get(account::auth_status))
        .route("/auth/change-password", post(account::change_password))
        .route("/users", get(account::users))
        .route("/users/me", get(account::my_user).patch(account::my_user))
        .route(
            "/users/me/preferences",
            get(account::my_preferences).patch(account::my_preferences),
        )
        .route("/users/{id}", get(account::user_by_id))
        .route("/sessions", get(account::sessions))
        .route("/sessions/{id}", delete(account::delete_session))
        .route("/api-keys", get(account::api_keys).post(account::create_api_key))
        .route("/api-keys/me", get(account::my_api_key))
        .route("/api-keys/{id}", delete(account::delete_api_key))
        .route("/server/about", get(discovery::about))
        .route("/server/storage", get(discovery::storage))
        .route("/server/statistics", get(discovery::server_statistics))
        .route("/server/version-check", get(discovery::version_check))
        .route("/assets/statistics", get(discovery::asset_statistics))
        .route("/assets/bulk-upload-check", post(assets::bulk_upload_check))
        .route("/assets/metadata", put(assets::upsert_bulk_metadata))
        .route("/assets/{id}", get(assets::asset_info))
        .route(
            "/assets/{id}/metadata",
            get(assets::asset_metadata).put(assets::upsert_asset_metadata),
        )
        .route("/albums", get(assets::albums).post(assets::create_album))
        .route("/albums/statistics", get(assets::album_statistics))
        .route("/albums/{id}", get(assets::album_info))
        .route("/albums/{id}/assets", put(assets::add_album_assets))
        .route("/sync/stream", post(sync::stream_changes))
        .route(
            "/sync/ack",
            get(sync::get_acks).post(sync::send_ack).delete(sync::delete_acks),
        )
        .route("/socket.io", get(socket::socket_io))
        .route("/socket.io/", get(socket::socket_io))
        .merge(stubs::routes())
        .fallback(unknown_api_route)
        .method_not_allowed_fallback(unknown_api_route)
        .layer(middleware::from_fn_with_state(Arc::clone(state), time_limit));
    timed
        .merge(upload)
        .layer(middleware::from_fn_with_state(Arc::clone(state), auth::require_auth))
}

pub(crate) fn router(state: Arc<AppState>) -> Router {
    let api = public_routes()
        .layer(middleware::from_fn_with_state(Arc::clone(&state), time_limit))
        .merge(protected_routes(&state));
    Router::new()
        .route("/.well-known/immich", get(discovery::well_known))
        .nest("/api", api)
        .fallback(unknown_api_route)
        .method_not_allowed_fallback(unknown_api_route)
        .layer(DefaultBodyLimit::max(state.limits.max_json_bytes))
        .layer(middleware::from_fn(trace))
        .with_state(state)
}
