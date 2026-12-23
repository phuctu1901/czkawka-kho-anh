//! Library errors, and the error body the Immich clients expect from the HTTP API.

use std::{io, net::SocketAddr, path::PathBuf};

use axum::{
    Json,
    http::{HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use log::error;
use serde_json::json;

/// Shortest password [`crate::Store::set_owner`] accepts.
pub const MIN_PASSWORD_LENGTH: usize = 8;

/// What the library API can fail with.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("cannot use {path:?}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("the database was written by a newer version (schema {0})")]
    SchemaTooNew(i64),
    #[error("cannot listen on {addr}: {source}")]
    Bind { addr: SocketAddr, source: io::Error },
    #[error("cannot start the server runtime: {0}")]
    Runtime(io::Error),
    #[error("password hashing failed: {0}")]
    PasswordHash(String),
    #[error("{0:?} is not an e-mail address")]
    InvalidEmail(String),
    #[error("the password needs at least {MIN_PASSWORD_LENGTH} characters")]
    WeakPassword,
    #[error("no owner account is set")]
    NoOwner,
    #[error("stored data is invalid: {0}")]
    Corrupt(String),
}

impl ServerError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

/// An HTTP failure in Immich's shape: `{"message": ...}` plus an `X-Correlation-ID` header.
#[derive(Debug)]
pub(crate) struct ApiError {
    pub(crate) status: StatusCode,
    pub(crate) message: String,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub(crate) fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub(crate) fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "Authentication required")
    }

    pub(crate) fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }

    pub(crate) fn internal() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(json!({ "message": self.message }))).into_response();
        if let Ok(id) = HeaderValue::from_str(&uuid::Uuid::new_v4().simple().to_string()) {
            response.headers_mut().insert("x-correlation-id", id);
        }
        response
    }
}

impl From<ServerError> for ApiError {
    fn from(source: ServerError) -> Self {
        error!("Request failed: {source}");
        Self::internal()
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(source: rusqlite::Error) -> Self {
        ServerError::from(source).into()
    }
}
