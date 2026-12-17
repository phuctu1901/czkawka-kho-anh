//! Google Drive v3 over plain HTTPS: OAuth for installed apps, metadata calls, resumable upload,
//! ranged download. Base URLs are injectable so tests run against a local fake.

mod auth;
mod client;
mod download;
mod http;
mod upload;

use std::time::Duration;

pub use auth::{Authenticator, OAuthClient, PendingSignIn, SCOPE_DRIVE_FILE};
pub use client::{Account, DriveClient, DriveFile};
pub(crate) use upload::verify_md5;
pub use upload::{UploadEvent, UploadRequest, UploadStatus};

/// Base URLs of the Google services used. `Endpoints::google()` in production.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    pub auth_url: String,
    pub token_url: String,
    pub revoke_url: String,
    /// Metadata and download base, without trailing slash.
    pub api_base: String,
    /// Upload base, without trailing slash.
    pub upload_base: String,
}

impl Endpoints {
    pub fn google() -> Self {
        Self {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".to_owned(),
            token_url: "https://oauth2.googleapis.com/token".to_owned(),
            revoke_url: "https://oauth2.googleapis.com/revoke".to_owned(),
            api_base: "https://www.googleapis.com/drive/v3".to_owned(),
            upload_base: "https://www.googleapis.com/upload/drive/v3".to_owned(),
        }
    }

    /// Endpoints of a server that mimics Google under one base URL (tests).
    pub fn with_base(base: &str) -> Self {
        let base = base.trim_end_matches('/');
        Self {
            auth_url: format!("{base}/o/oauth2/v2/auth"),
            token_url: format!("{base}/token"),
            revoke_url: format!("{base}/revoke"),
            api_base: format!("{base}/drive/v3"),
            upload_base: format!("{base}/upload/drive/v3"),
        }
    }
}

impl Default for Endpoints {
    fn default() -> Self {
        Self::google()
    }
}

/// Exponential backoff with jitter for 403 rate limits, 429, 5xx and transport errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Attempts per request before the error is returned.
    pub max_attempts: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 8,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(64),
        }
    }
}

impl RetryPolicy {
    /// Delay before retry number `attempt` (0 based): half to all of the capped exponential step.
    pub(crate) fn delay(&self, attempt: u32) -> Duration {
        let step = self
            .base_delay
            .saturating_mul(1_u32 << attempt.min(16))
            .min(self.max_delay);
        step.mul_f64(rand::random_range(0.5..=1.0))
    }
}
