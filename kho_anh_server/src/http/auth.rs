//! Who is calling: a session token (header, bearer, query or the cookie the phone app relies on) or an API key.

use std::sync::Arc;

use axum::{
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::Next,
    response::Response,
};

use crate::{
    DeviceInfo, SessionInfo,
    db::{Credential, Owner},
    error::ApiError,
    state::AppState,
};

pub(crate) const ACCESS_COOKIE: &str = "immich_access_token";
pub(crate) const AUTH_TYPE_COOKIE: &str = "immich_auth_type";
pub(crate) const IS_AUTHENTICATED_COOKIE: &str = "immich_is_authenticated";

/// The authenticated caller, stored in the request extensions by [`require_auth`].
#[derive(Clone, Debug)]
pub(crate) struct Auth {
    pub(crate) owner: Owner,
    pub(crate) credential: Credential,
}

impl Auth {
    /// The login session; API keys get the `403` Immich answers on session-only endpoints.
    pub(crate) fn session(&self) -> Result<&SessionInfo, ApiError> {
        match &self.credential {
            Credential::Session(session) => Ok(session),
            Credential::ApiKey(_) => Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "Sync endpoints cannot be used with API keys",
            )),
        }
    }

    pub(crate) fn device(&self) -> DeviceInfo {
        match &self.credential {
            Credential::Session(session) => session.device.clone(),
            Credential::ApiKey(key) => DeviceInfo {
                session_id: key.id.clone(),
                device_type: Some(format!("API key {}", key.name)),
                device_model: None,
                app_version: None,
            },
        }
    }
}

fn header_text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
}

pub(crate) fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|line| line.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| (key == name && !value.is_empty()).then_some(value))
}

pub(crate) fn query_value<'a>(query: Option<&'a str>, name: &str) -> Option<&'a str> {
    query?
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(key, value)| (key == name && !value.is_empty()).then_some(value))
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = header_text(headers, "authorization")?.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token.trim())
}

/// A cookie rides along with requests other sites trigger; refuse state-changing ones that say so.
fn is_cross_origin(headers: &HeaderMap, method: &Method) -> bool {
    let is_websocket = header_text(headers, "upgrade").is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) && !is_websocket {
        return false;
    }
    if let Some(site) = header_text(headers, "sec-fetch-site") {
        return site != "same-origin" && site != "none";
    }
    let Some(origin) = header_text(headers, "origin") else {
        return false;
    };
    let origin_host = origin.split_once("://").map_or(origin, |(_, host)| host);
    header_text(headers, "host") != Some(origin_host)
}

/// Device details as the Immich apps send them: `deviceType`/`deviceModel` headers and `immich-ios/4.0.1`.
pub(crate) fn device_from(headers: &HeaderMap) -> DeviceInfo {
    let user_agent = header_text(headers, "user-agent").unwrap_or_default();
    let app = user_agent.split_whitespace().find(|part| part.starts_with("immich-"));
    let clip = |text: &str| text.chars().filter(|c| !c.is_control()).take(64).collect::<String>();
    DeviceInfo {
        session_id: String::new(),
        device_type: header_text(headers, "devicetype")
            .map(clip)
            .or_else(|| app.and_then(|app| app.split_once('/')).map(|(name, _)| clip(name)))
            .or_else(|| user_agent.split('/').next().filter(|name| !name.is_empty()).map(clip)),
        device_model: header_text(headers, "devicemodel").map(clip),
        app_version: app
            .and_then(|app| app.split_once('/'))
            .map(|(_, version)| clip(version)),
    }
}

pub(crate) fn authenticate(
    state: &AppState,
    headers: &HeaderMap,
    method: &Method,
    query: Option<&str>,
) -> Result<Auth, ApiError> {
    let explicit = header_text(headers, "x-immich-user-token")
        .or_else(|| header_text(headers, "x-immich-session-token"))
        .or_else(|| query_value(query, "sessionKey"))
        .or_else(|| bearer(headers));
    let credential = if let Some(token) = explicit.or_else(|| cookie(headers, ACCESS_COOKIE)) {
        if explicit.is_none() && is_cross_origin(headers, method) {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "Cross-origin request blocked"));
        }
        let session = state.store.session_by_token(token)?;
        Credential::Session(session.ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Invalid user token"))?)
    } else if let Some(key) = header_text(headers, "x-api-key").or_else(|| query_value(query, "apiKey")) {
        let key = state.store.api_key_by_secret(key)?;
        Credential::ApiKey(key.ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Invalid API key"))?)
    } else {
        return Err(ApiError::unauthorized());
    };
    let owner = state.store.owner()?.ok_or_else(ApiError::unauthorized)?;
    Ok(Auth { owner, credential })
}

/// Middleware in front of everything that is not discovery, ping or login.
pub(crate) async fn require_auth(
    State(state): State<Arc<AppState>>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let auth = authenticate(&state, request.headers(), request.method(), request.uri().query())?;
    request.extensions_mut().insert(auth);
    Ok(next.run(request).await)
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        pairs
            .iter()
            .map(|(name, value)| (name.parse().unwrap(), HeaderValue::from_static(value)))
            .collect()
    }

    #[test]
    fn cookies_and_queries_are_parsed() {
        let map = headers(&[("cookie", "a=1; immich_access_token=tok; immich_is_authenticated=true")]);
        assert_eq!(cookie(&map, ACCESS_COOKIE), Some("tok"));
        assert_eq!(cookie(&map, "missing"), None);
        assert_eq!(query_value(Some("EIO=4&apiKey=k"), "apiKey"), Some("k"));
        assert_eq!(query_value(None, "apiKey"), None);
        assert_eq!(bearer(&headers(&[("authorization", "Bearer abc")])), Some("abc"));
        assert_eq!(bearer(&headers(&[("authorization", "Basic abc")])), None);
    }

    #[test]
    fn cross_origin_is_only_judged_for_unsafe_requests() {
        let foreign = headers(&[("origin", "http://evil.example"), ("host", "mac.local:2283")]);
        assert!(is_cross_origin(&foreign, &Method::POST));
        assert!(!is_cross_origin(&foreign, &Method::GET));
        let same = headers(&[("origin", "http://mac.local:2283"), ("host", "mac.local:2283")]);
        assert!(!is_cross_origin(&same, &Method::POST));
        assert!(!is_cross_origin(&headers(&[("host", "mac.local:2283")]), &Method::POST));
        assert!(is_cross_origin(
            &headers(&[("sec-fetch-site", "cross-site")]),
            &Method::DELETE
        ));
    }

    #[test]
    fn device_details_come_from_the_app_headers() {
        let map = headers(&[
            ("user-agent", "immich-ios/4.0.1"),
            ("devicetype", "iOS"),
            ("devicemodel", "iPhone15,2"),
        ]);
        let device = device_from(&map);
        assert_eq!(device.device_type.as_deref(), Some("iOS"));
        assert_eq!(device.device_model.as_deref(), Some("iPhone15,2"));
        assert_eq!(device.app_version.as_deref(), Some("4.0.1"));
        assert_eq!(
            device_from(&headers(&[("user-agent", "node")])).device_type.as_deref(),
            Some("node")
        );
    }
}
