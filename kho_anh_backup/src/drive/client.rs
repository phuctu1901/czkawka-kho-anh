//! Authenticated Drive calls with retry, and the metadata operations the backup needs.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use serde::{Deserialize, Deserializer};
use serde_json::json;
use ureq::{Agent, Body, http::Response};

use super::{
    Authenticator, Endpoints, RetryPolicy,
    http::{error_from_response, network_error, new_agent, retry_after},
};
use crate::{
    error::{BackupError, Result, is_retryable_status},
    throttle::{Throttle, sleep_until},
};

const FOLDER_MIME_TYPE: &str = "application/vnd.google-apps.folder";
pub(crate) const FILE_FIELDS: &str = "id,name,size,md5Checksum,trashed,createdTime";
const DEFAULT_CHUNK_BYTES: u64 = 8 * 1024 * 1024;
const CHUNK_GRANULARITY: u64 = 256 * 1024;
const LIST_PAGE_SIZE: &str = "1000";

/// File metadata as far as this crate needs it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveFile {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Drive sends int64 values as JSON strings.
    #[serde(default, deserialize_with = "optional_u64")]
    pub size: Option<u64>,
    #[serde(default)]
    pub md5_checksum: Option<String>,
    #[serde(default)]
    pub trashed: bool,
    #[serde(default)]
    pub created_time: Option<String>,
}

/// The signed-in account and its storage, from `about.get`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub email: String,
    pub used_bytes: Option<u64>,
    /// `None` for unlimited storage.
    pub limit_bytes: Option<u64>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StringOrNumber {
    Text(String),
    Number(u64),
}

fn optional_u64<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Option<u64>, D::Error> {
    Ok(match Option::<StringOrNumber>::deserialize(deserializer)? {
        Some(StringOrNumber::Text(text)) => text.parse().ok(),
        Some(StringOrNumber::Number(number)) => Some(number),
        None => None,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AboutResponse {
    user: AboutUser,
    #[serde(default)]
    storage_quota: StorageQuota,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AboutUser {
    email_address: String,
}

#[derive(Default, Deserialize)]
struct StorageQuota {
    #[serde(default, deserialize_with = "optional_u64")]
    limit: Option<u64>,
    #[serde(default, deserialize_with = "optional_u64")]
    usage: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileList {
    #[serde(default)]
    files: Vec<DriveFile>,
    #[serde(default)]
    next_page_token: Option<String>,
}

/// Escapes a value for a single-quoted string in a Drive `q` expression.
fn query_literal(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

pub(crate) fn properties_json(properties: &[(&str, &str)]) -> serde_json::Value {
    properties
        .iter()
        .map(|(key, value)| ((*key).to_owned(), json!(value)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned>(mut response: Response<Body>) -> Result<T> {
    response
        .body_mut()
        .read_json()
        .map_err(|error| BackupError::Protocol(error.to_string()))
}

/// Drive client for one signed-in account. Cheap to share behind an `Arc`.
pub struct DriveClient {
    pub(crate) auth: Arc<Authenticator>,
    pub(crate) endpoints: Endpoints,
    pub(crate) agent: Agent,
    pub(crate) retry: RetryPolicy,
    pub(crate) throttle: Arc<Throttle>,
    pub(crate) chunk_bytes: u64,
}

impl DriveClient {
    pub fn new(auth: Arc<Authenticator>) -> Self {
        Self {
            endpoints: auth.endpoints().clone(),
            auth,
            agent: new_agent(),
            retry: RetryPolicy::default(),
            throttle: Arc::new(Throttle::default()),
            chunk_bytes: DEFAULT_CHUNK_BYTES,
        }
    }

    #[must_use]
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// Size of one resumable-upload request, rounded down to Drive's 256 KiB granularity.
    #[must_use]
    pub fn with_chunk_bytes(mut self, chunk_bytes: u64) -> Self {
        self.chunk_bytes = (chunk_bytes / CHUNK_GRANULARITY).max(1) * CHUNK_GRANULARITY;
        self
    }

    /// The bandwidth limit shared by uploads and downloads; change it while transfers run.
    pub fn throttle(&self) -> &Arc<Throttle> {
        &self.throttle
    }

    pub fn authenticator(&self) -> &Arc<Authenticator> {
        &self.auth
    }

    /// Waits before retry `attempt`, or gives up with `error` once attempts are used up.
    pub(crate) fn back_off(
        &self,
        attempt: u32,
        server_hint: Option<std::time::Duration>,
        error: BackupError,
        stop: &AtomicBool,
    ) -> Result<()> {
        if attempt + 1 >= self.retry.max_attempts {
            return Err(error);
        }
        let hinted = server_hint.map_or_else(Default::default, |hint| hint.min(self.retry.max_delay));
        let delay = self.retry.delay(attempt).max(hinted);
        log::debug!("retrying in {delay:?} after: {error}");
        if sleep_until(Instant::now() + delay, stop) {
            Ok(())
        } else {
            Err(BackupError::Stopped)
        }
    }

    /// Sends a request built by `send` (given the bearer token) until it succeeds, retrying rate
    /// limits, 5xx and transport errors with backoff and refreshing the token once on 401.
    /// Statuses in `accept` are returned to the caller like 2xx.
    pub(crate) fn execute(
        &self,
        stop: &AtomicBool,
        accept: &[u16],
        mut send: impl FnMut(&Agent, &str) -> std::result::Result<Response<Body>, ureq::Error>,
    ) -> Result<Response<Body>> {
        let mut attempt = 0;
        let mut token_refreshed = false;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(BackupError::Stopped);
            }
            let (error, hint) = match self.auth.access_token() {
                Err(error @ BackupError::Network(_)) => (error, None),
                Err(error) => return Err(error),
                Ok(token) => match send(&self.agent, &format!("Bearer {token}")) {
                    Err(_) if stop.load(Ordering::Relaxed) => return Err(BackupError::Stopped),
                    Err(error) => (network_error(&error), None),
                    Ok(response) => {
                        let status = response.status().as_u16();
                        if response.status().is_success() || accept.contains(&status) {
                            return Ok(response);
                        }
                        if status == 401 && !token_refreshed {
                            token_refreshed = true;
                            self.auth.invalidate_access_token();
                            continue;
                        }
                        let hint = retry_after(&response);
                        let error = error_from_response(response);
                        match &error {
                            BackupError::Http { status, reason, .. }
                                if is_retryable_status(*status, reason.as_deref()) => {}
                            _ => return Err(error),
                        }
                        (error, hint)
                    }
                },
            };
            self.back_off(attempt, hint, error, stop)?;
            attempt += 1;
        }
    }

    fn api_url(&self, path: &str) -> String {
        format!("{}/{path}", self.endpoints.api_base)
    }

    /// Account e-mail and storage quota. Works with the `drive.file` scope.
    pub fn about(&self, stop: &AtomicBool) -> Result<Account> {
        let url = self.api_url("about");
        let response = self.execute(stop, &[], |agent, bearer| {
            agent
                .get(&url)
                .query("fields", "user(emailAddress),storageQuota(limit,usage)")
                .header("Authorization", bearer)
                .call()
        })?;
        let about: AboutResponse = read_json(response)?;
        Ok(Account {
            email: about.user.email_address,
            used_bytes: about.storage_quota.usage,
            limit_bytes: about.storage_quota.limit,
        })
    }

    /// Every non-trashed file matching `query`, following pagination.
    fn list(&self, query: &str, stop: &AtomicBool) -> Result<Vec<DriveFile>> {
        let url = self.api_url("files");
        let fields = format!("nextPageToken,files({FILE_FIELDS})");
        let query = format!("{query} and trashed = false");
        let mut files = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let response = self.execute(stop, &[], |agent, bearer| {
                let mut request = agent
                    .get(&url)
                    .query("q", &query)
                    .query("fields", &fields)
                    .query("pageSize", LIST_PAGE_SIZE)
                    .query("spaces", "drive")
                    .header("Authorization", bearer);
                if let Some(token) = &page_token {
                    request = request.query("pageToken", token);
                }
                request.call()
            })?;
            let page: FileList = read_json(response)?;
            files.extend(page.files);
            page_token = page.next_page_token;
            if page_token.is_none() {
                return Ok(files);
            }
        }
    }

    /// Children of `parent` with exactly this name.
    pub fn find_child(&self, parent: &str, name: &str, stop: &AtomicBool) -> Result<Vec<DriveFile>> {
        self.list(
            &format!(
                "name = {} and {} in parents",
                query_literal(name),
                query_literal(parent)
            ),
            stop,
        )
    }

    pub fn list_children(&self, parent: &str, stop: &AtomicBool) -> Result<Vec<DriveFile>> {
        self.list(&format!("{} in parents", query_literal(parent)), stop)
    }

    /// Files this app created that carry the given private `appProperties` entry.
    pub fn find_by_property(&self, key: &str, value: &str, stop: &AtomicBool) -> Result<Vec<DriveFile>> {
        let query = format!(
            "appProperties has {{ key = {} and value = {} }}",
            query_literal(key),
            query_literal(value)
        );
        self.list(&query, stop)
    }

    /// Creates a folder; `parent` `None` puts it in the root of My Drive.
    pub fn create_folder(
        &self,
        name: &str,
        parent: Option<&str>,
        properties: &[(&str, &str)],
        stop: &AtomicBool,
    ) -> Result<DriveFile> {
        let url = self.api_url("files");
        let mut metadata = serde_json::Map::new();
        metadata.insert("name".to_owned(), json!(name));
        metadata.insert("mimeType".to_owned(), json!(FOLDER_MIME_TYPE));
        if let Some(parent) = parent {
            metadata.insert("parents".to_owned(), json!([parent]));
        }
        if !properties.is_empty() {
            metadata.insert("appProperties".to_owned(), properties_json(properties));
        }
        let response = self.execute(stop, &[], |agent, bearer| {
            agent
                .post(&url)
                .query("fields", FILE_FIELDS)
                .header("Authorization", bearer)
                .send_json(&metadata)
        })?;
        read_json(response)
    }

    /// Metadata of one file, `None` when it does not exist (or is invisible to this app).
    pub fn metadata(&self, file_id: &str, stop: &AtomicBool) -> Result<Option<DriveFile>> {
        let url = self.api_url(&format!("files/{file_id}"));
        let response = self.execute(stop, &[404], |agent, bearer| {
            agent
                .get(&url)
                .query("fields", FILE_FIELDS)
                .header("Authorization", bearer)
                .call()
        })?;
        if response.status().as_u16() == 404 {
            return Ok(None);
        }
        read_json(response).map(Some)
    }

    /// Permanently deletes a file, skipping the trash. Deleting a missing file succeeds.
    pub fn delete(&self, file_id: &str, stop: &AtomicBool) -> Result<()> {
        let url = self.api_url(&format!("files/{file_id}"));
        self.execute(stop, &[404], |agent, bearer| {
            agent.delete(&url).header("Authorization", bearer).call()
        })?;
        Ok(())
    }

    /// Moves a file to the Drive trash, where it stays recoverable for 30 days.
    pub fn trash(&self, file_id: &str, stop: &AtomicBool) -> Result<()> {
        let url = self.api_url(&format!("files/{file_id}"));
        self.execute(stop, &[404], |agent, bearer| {
            agent
                .patch(&url)
                .query("fields", "id")
                .header("Authorization", bearer)
                .send_json(json!({ "trashed": true }))
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_literals_are_escaped() {
        assert_eq!(query_literal("plain"), "'plain'");
        assert_eq!(query_literal("it's"), "'it\\'s'");
        assert_eq!(query_literal("a\\b"), "'a\\\\b'");
    }

    #[test]
    fn drive_file_accepts_string_sizes() {
        let file: DriveFile =
            serde_json::from_str(r#"{"id":"1","name":"n","size":"5368709120","md5Checksum":"abc","trashed":false}"#)
                .unwrap();
        assert_eq!(file.size, Some(5_368_709_120));
        assert_eq!(file.md5_checksum.as_deref(), Some("abc"));
        let folder: DriveFile = serde_json::from_str(r#"{"id":"2"}"#).unwrap();
        assert_eq!((folder.size, folder.md5_checksum, folder.trashed), (None, None, false));
    }

    #[test]
    fn retry_delay_grows_and_is_capped() {
        let policy = RetryPolicy {
            max_attempts: 5,
            base_delay: std::time::Duration::from_millis(100),
            max_delay: std::time::Duration::from_millis(450),
        };
        for (attempt, low, high) in [
            (0, 50, 100),
            (1, 100, 200),
            (2, 200, 400),
            (3, 225, 450),
            (30, 225, 450),
        ] {
            let delay = policy.delay(attempt).as_millis();
            assert!((low..=high).contains(&delay), "attempt {attempt}: {delay} ms");
        }
    }
}
