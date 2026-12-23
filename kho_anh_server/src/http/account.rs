//! Login, logout, the owner's profile, sessions and API keys.

use std::{net::SocketAddr, sync::Arc};

use axum::{
    Extension, Json,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header::SET_COOKIE},
    response::{IntoResponse, Response},
};
use log::{info, warn};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    auth::{ACCESS_COOKIE, AUTH_TYPE_COOKIE, Auth, IS_AUTHENTICATED_COOKIE, device_from},
    blocking,
    discovery::user_admin_json,
    wire,
};
use crate::{
    ServerEvent, SessionInfo,
    db::Credential,
    error::{ApiError, MIN_PASSWORD_LENGTH},
    state::AppState,
};

/// Immich keeps its login cookies for 400 days.
const COOKIE_MAX_AGE_SECONDS: u64 = 400 * 24 * 60 * 60;

#[derive(Deserialize)]
pub(crate) struct LoginBody {
    email: String,
    password: String,
}

/// `Set-Cookie` lines as the Immich server writes them; `Secure` is left out because this server is plain HTTP.
fn login_cookies(response: &mut Response, token: &str) {
    let cookies = [
        format!("{ACCESS_COOKIE}={token}; Max-Age={COOKIE_MAX_AGE_SECONDS}; Path=/; HttpOnly; SameSite=Lax"),
        format!("{AUTH_TYPE_COOKIE}=password; Max-Age={COOKIE_MAX_AGE_SECONDS}; Path=/; HttpOnly; SameSite=Lax"),
        format!("{IS_AUTHENTICATED_COOKIE}=true; Max-Age={COOKIE_MAX_AGE_SECONDS}; Path=/; SameSite=Lax"),
    ];
    for cookie in cookies {
        if let Ok(value) = HeaderValue::from_str(&cookie) {
            response.headers_mut().append(SET_COOKIE, value);
        }
    }
}

fn clear_cookies(response: &mut Response) {
    for name in [ACCESS_COOKIE, AUTH_TYPE_COOKIE, IS_AUTHENTICATED_COOKIE] {
        if let Ok(value) = HeaderValue::from_str(&format!("{name}=; Max-Age=0; Path=/; SameSite=Lax")) {
            response.headers_mut().append(SET_COOKIE, value);
        }
    }
}

pub(crate) async fn login(
    State(state): State<Arc<AppState>>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> Result<Response, ApiError> {
    let address = remote.ip();
    if state.limiter.is_locked(address) {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many failed login attempts, try again later",
        ));
    }
    let store = state.store.clone();
    let owner = blocking(move || store.verify_login(&body.email, &body.password)).await?;
    let Some(owner) = owner else {
        let locked_out = state.limiter.record_failure(address);
        warn!("Failed login attempt from {address}");
        state.events.emit(ServerEvent::LoginFailed {
            remote: address.to_string(),
            locked_out,
        });
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "Incorrect email or password"));
    };
    state.limiter.record_success(address);
    let (token, session) = state.store.create_session(device_from(&headers))?;
    info!("{} logged in from {address}", session.device.label());
    state
        .events
        .emit(ServerEvent::DeviceConnected { device: session.device });
    let body = json!({
        "accessToken": token,
        "userId": owner.id,
        "userEmail": owner.email,
        "name": owner.name,
        "isAdmin": true,
        "profileImagePath": "",
        "shouldChangePassword": false,
        "isOnboarded": true,
    });
    let mut response = (StatusCode::CREATED, Json(body)).into_response();
    login_cookies(&mut response, &token);
    Ok(response)
}

pub(crate) async fn logout(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
) -> Result<Response, ApiError> {
    if let Credential::Session(session) = &auth.credential {
        state.store.revoke_session(&session.device.session_id)?;
        state.events.emit(ServerEvent::DeviceLoggedOut {
            session_id: session.device.session_id.clone(),
        });
    }
    let body = json!({ "successful": true, "redirectUri": "/auth/login?autoLaunch=0" });
    let mut response = Json(body).into_response();
    clear_cookies(&mut response);
    Ok(response)
}

pub(crate) async fn validate_token() -> Json<Value> {
    Json(json!({ "authStatus": true }))
}

pub(crate) async fn auth_status() -> Json<Value> {
    Json(json!({ "pinCode": false, "password": true, "isElevated": false }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChangePasswordBody {
    password: String,
    new_password: String,
}

pub(crate) async fn change_password(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    Json(body): Json<ChangePasswordBody>,
) -> Result<Json<Value>, ApiError> {
    if body.new_password.chars().count() < MIN_PASSWORD_LENGTH {
        return Err(ApiError::bad_request(format!(
            "The password needs at least {MIN_PASSWORD_LENGTH} characters"
        )));
    }
    let store = state.store.clone();
    let changed = blocking(move || store.change_password(&body.password, &body.new_password)).await?;
    if !changed {
        return Err(ApiError::bad_request("Wrong password"));
    }
    info!("The owner password was changed from a device");
    let owner = state.store.owner()?.ok_or_else(ApiError::unauthorized)?;
    user_admin_json(&state, &Auth { owner, ..auth }).map(Json)
}

pub(crate) async fn my_user(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
) -> Result<Json<Value>, ApiError> {
    user_admin_json(&state, &auth).map(Json)
}

pub(crate) async fn my_preferences() -> Json<Value> {
    Json(wire::preferences())
}

pub(crate) async fn users(Extension(auth): Extension<Auth>) -> Json<Value> {
    Json(json!([wire::user(&auth.owner)]))
}

pub(crate) async fn user_by_id(
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if id == auth.owner.id {
        Ok(Json(wire::user(&auth.owner)))
    } else {
        Err(ApiError::not_found("User not found"))
    }
}

fn session_json(session: &SessionInfo, current: bool) -> Value {
    json!({
        "id": session.device.session_id,
        "createdAt": session.created_at,
        "updatedAt": session.last_seen_at,
        "current": current,
        "deviceType": session.device.device_type,
        "deviceOS": session.device.device_model,
        "appVersion": session.device.app_version,
        "isPendingSyncReset": false,
    })
}

pub(crate) async fn sessions(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
) -> Result<Json<Value>, ApiError> {
    let current = auth.session().ok().map(|session| session.device.session_id.clone());
    let list: Vec<Value> = state
        .store
        .sessions()?
        .iter()
        .map(|session| session_json(session, Some(&session.device.session_id) == current.as_ref()))
        .collect();
    Ok(Json(Value::Array(list)))
}

pub(crate) async fn delete_session(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if state.store.revoke_session(&id)? {
        state.events.emit(ServerEvent::DeviceLoggedOut { session_id: id });
    }
    Ok(StatusCode::NO_CONTENT)
}

fn api_key_json(key: &crate::ApiKeyInfo) -> Value {
    json!({
        "id": key.id,
        "name": key.name,
        "createdAt": key.created_at,
        "updatedAt": key.created_at,
        "permissions": ["all"],
    })
}

pub(crate) async fn api_keys(State(state): State<Arc<AppState>>) -> Result<Json<Value>, ApiError> {
    Ok(Json(Value::Array(
        state.store.api_keys()?.iter().map(api_key_json).collect(),
    )))
}

pub(crate) async fn my_api_key(Extension(auth): Extension<Auth>) -> Result<Json<Value>, ApiError> {
    match &auth.credential {
        Credential::ApiKey(key) => Ok(Json(api_key_json(key))),
        Credential::Session(_) => Err(ApiError::bad_request("Not authenticated with an API key")),
    }
}

#[derive(Deserialize)]
pub(crate) struct ApiKeyBody {
    name: Option<String>,
}

pub(crate) async fn create_api_key(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    Json(body): Json<ApiKeyBody>,
) -> Result<Response, ApiError> {
    // As on Immich, a key cannot mint more keys.
    auth.session()
        .map_err(|_| ApiError::new(StatusCode::FORBIDDEN, "API keys cannot create API keys"))?;
    let key = state.store.create_api_key(body.name.as_deref().unwrap_or("API Key"))?;
    let mut value = api_key_json(&key.info);
    if let Some(object) = value.as_object_mut() {
        object.insert("apiKey".to_string(), api_key_json(&key.info));
        object.insert("secret".to_string(), Value::String(key.secret));
    }
    Ok((StatusCode::CREATED, Json(value)).into_response())
}

pub(crate) async fn delete_api_key(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.store.revoke_api_key(&id)?;
    Ok(StatusCode::NO_CONTENT)
}
