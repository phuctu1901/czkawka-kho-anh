//! Shared HTTP plumbing: the agent, Drive error bodies, retry classification.

use std::{sync::Arc, time::Duration};

use serde::Deserialize;
use ureq::{
    Agent, Body,
    http::Response,
    tls::{TlsConfig, TlsProvider},
};

use crate::error::BackupError;

const USER_AGENT: &str = concat!("kho-anh-backup/", env!("CARGO_PKG_VERSION"));
const ERROR_BODY_LIMIT: u64 = 64 * 1024;

/// One agent per client: keeps connections alive, never follows redirects (Drive answers 308 for
/// "resume incomplete"), returns every status as a response.
pub(crate) fn new_agent() -> Agent {
    #[expect(
        deprecated,
        reason = "ring keeps the build free of the aws-lc C toolchain; its only gap is post-quantum key exchange"
    )]
    let crypto = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(crypto))
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .user_agent(USER_AGENT)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_resolve(Some(Duration::from_secs(20)))
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(120)))
        .timeout_per_read(Some(Duration::from_secs(120)))
        .build()
        .into()
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

/// Drive API errors are objects; OAuth token errors are a string plus `error_description`.
#[derive(Deserialize)]
#[serde(untagged)]
enum ErrorBody {
    Api {
        #[serde(default)]
        message: String,
        #[serde(default)]
        errors: Vec<ErrorItem>,
    },
    OAuth(String),
}

#[derive(Deserialize)]
struct ErrorItem {
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
struct OAuthDescription {
    #[serde(default)]
    error_description: String,
}

/// Reads an error response into `BackupError::Http`, or `QuotaExceeded` for a full Drive.
pub(crate) fn error_from_response(mut response: Response<Body>) -> BackupError {
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(ERROR_BODY_LIMIT)
        .read_to_string()
        .unwrap_or_default();
    let (reason, message) = match serde_json::from_str::<ErrorEnvelope>(&text) {
        Ok(ErrorEnvelope {
            error: ErrorBody::Api { message, errors },
        }) => (errors.into_iter().next().map(|item| item.reason), message),
        Ok(ErrorEnvelope {
            error: ErrorBody::OAuth(code),
        }) => {
            let description = serde_json::from_str::<OAuthDescription>(&text)
                .map_or_else(|_| String::new(), |body| body.error_description);
            (Some(code), description)
        }
        Err(_) => (None, text.chars().take(200).collect()),
    };
    if status == 403
        && matches!(
            reason.as_deref(),
            Some("storageQuotaExceeded" | "teamDriveFileLimitExceeded")
        )
    {
        return BackupError::QuotaExceeded;
    }
    BackupError::Http {
        status,
        reason,
        message,
    }
}

pub(crate) fn network_error(error: &ureq::Error) -> BackupError {
    BackupError::Network(error.to_string())
}

/// `Retry-After` in seconds, when the server sent one.
pub(crate) fn retry_after(response: &Response<Body>) -> Option<Duration> {
    let seconds: u64 = response
        .headers()
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds))
}
