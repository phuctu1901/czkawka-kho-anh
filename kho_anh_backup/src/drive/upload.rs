//! Resumable uploads: one session URI per object, chunked `PUT`s, resume from the offset the
//! server confirms.

use std::{
    io::{self, Cursor, Read, Seek, SeekFrom},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use serde_json::json;
use ureq::{Body, SendBody, http::Response};

use super::{
    DriveFile,
    client::{DriveClient, FILE_FIELDS, properties_json, read_json},
    http::{error_from_response, network_error, retry_after},
};
use crate::{
    error::{BackupError, Result, is_retryable_status},
    throttle::Throttle,
};

const PIECE_BYTES: usize = 64 * 1024;
/// Slowest link a chunk is still expected to finish on before the request is abandoned and resumed.
const MIN_EXPECTED_BYTES_PER_SEC: u64 = 32 * 1024;
const SEND_TIMEOUT_SLACK: Duration = Duration::from_secs(120);

/// What to create on Drive.
#[derive(Clone, Copy, Debug)]
pub struct UploadRequest<'a> {
    pub name: &'a str,
    pub parent: &'a str,
    /// Exact size of the content in bytes.
    pub total: u64,
    /// Private `appProperties` visible only to this OAuth client.
    pub properties: &'a [(&'a str, &'a str)],
}

/// Where an upload session stands according to Drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadStatus {
    Incomplete { next_offset: u64 },
    Complete(DriveFile),
}

/// Progress of one upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadEvent {
    /// Bytes handed to the network since the last event; may be sent again after a failure.
    Sent(u64),
    /// Drive confirmed everything before this offset. Persist it; `Sent` counting restarts here.
    Committed(u64),
}

/// Reads one chunk from the source, paced by the throttle and abortable.
struct ChunkReader<'a, S> {
    source: &'a mut S,
    remaining: u64,
    throttle: &'a Throttle,
    stop: &'a AtomicBool,
    on_event: &'a mut dyn FnMut(UploadEvent),
}

impl<S: Read> Read for ChunkReader<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(io::Error::other("stopped"));
        }
        let wanted = self
            .throttle
            .piece_size(PIECE_BYTES)
            .min(buf.len())
            .min(self.remaining.min(usize::MAX as u64) as usize);
        let Some(piece) = buf.get_mut(..wanted) else {
            return Ok(0);
        };
        let read = self.source.read(piece)?;
        if read > 0 {
            if !self.throttle.consume(read as u64, self.stop) {
                return Err(io::Error::other("stopped"));
            }
            self.remaining -= read as u64;
            (self.on_event)(UploadEvent::Sent(read as u64));
        }
        Ok(read)
    }
}

/// Next byte Drive expects, from the `Range: bytes=0-N` header of a 308 answer.
fn next_offset(response: &Response<Body>) -> Result<u64> {
    let Some(range) = response.headers().get("range") else {
        return Ok(0);
    };
    range
        .to_str()
        .ok()
        .and_then(|text| text.trim().strip_prefix("bytes=0-"))
        .and_then(|last| last.parse::<u64>().ok())
        .map(|last| last + 1)
        .ok_or_else(|| BackupError::Protocol(format!("unreadable Range header {range:?}")))
}

impl DriveClient {
    /// Opens a resumable session and returns its URI. Nothing exists on Drive until the last byte
    /// is uploaded. The URI is valid for one week and is all that is needed to resume.
    pub fn start_upload(&self, request: &UploadRequest<'_>, stop: &AtomicBool) -> Result<String> {
        let url = format!("{}/files", self.endpoints.upload_base);
        let mut metadata = serde_json::Map::new();
        metadata.insert("name".to_owned(), json!(request.name));
        metadata.insert("parents".to_owned(), json!([request.parent]));
        if !request.properties.is_empty() {
            metadata.insert("appProperties".to_owned(), properties_json(request.properties));
        }
        let total = request.total.to_string();
        let response = self.execute(stop, &[], |agent, bearer| {
            agent
                .post(&url)
                .query("uploadType", "resumable")
                .query("fields", FILE_FIELDS)
                .header("Authorization", bearer)
                .header("X-Upload-Content-Type", "application/octet-stream")
                .header("X-Upload-Content-Length", &total)
                .send_json(&metadata)
        })?;
        response
            .headers()
            .get("location")
            .and_then(|location| location.to_str().ok())
            .map(str::to_owned)
            .ok_or_else(|| BackupError::Protocol("resumable session without a Location header".to_owned()))
    }

    /// Asks Drive how much of the session it has. `SessionExpired` when the URI is gone.
    pub fn upload_status(&self, session_uri: &str, total: u64, stop: &AtomicBool) -> Result<UploadStatus> {
        let content_range = format!("bytes */{total}");
        let response = self.execute(stop, &[308, 404, 410], |agent, bearer| {
            agent
                .put(session_uri)
                .header("Authorization", bearer)
                .header("Content-Range", &content_range)
                .send_empty()
        })?;
        match response.status().as_u16() {
            308 => Ok(UploadStatus::Incomplete {
                next_offset: next_offset(&response)?,
            }),
            404 | 410 => Err(BackupError::SessionExpired),
            _ => self.completed_file(response, stop).map(UploadStatus::Complete),
        }
    }

    /// The final answer of a session. Asks for the metadata again if the checksum is missing.
    fn completed_file(&self, response: Response<Body>, stop: &AtomicBool) -> Result<DriveFile> {
        let file: DriveFile = read_json(response)?;
        if file.md5_checksum.is_some() {
            return Ok(file);
        }
        self.metadata(&file.id, stop)?
            .ok_or_else(|| BackupError::Protocol(format!("uploaded file {} disappeared", file.id)))
    }

    fn send_timeout(&self, chunk_len: u64) -> Duration {
        let rate = self.throttle.limit().map_or(MIN_EXPECTED_BYTES_PER_SEC, |limit| {
            limit.min(MIN_EXPECTED_BYTES_PER_SEC)
        });
        SEND_TIMEOUT_SLACK + Duration::from_secs(chunk_len / rate.max(1))
    }

    /// Uploads `source` (exactly `total` bytes) into an existing session, starting wherever Drive
    /// says the session stands, so it serves both a fresh session and a resume after a restart.
    ///
    /// Network failures are retried by asking Drive for the confirmed offset. Returns the created
    /// file with its `md5Checksum`; `SessionExpired` means the caller must open a new session.
    pub fn resume_upload<S: Read + Seek>(
        &self,
        session_uri: &str,
        source: &mut S,
        total: u64,
        on_event: &mut dyn FnMut(UploadEvent),
        stop: &AtomicBool,
    ) -> Result<DriveFile> {
        let mut offset = match self.upload_status(session_uri, total, stop)? {
            UploadStatus::Complete(file) => return Ok(file),
            UploadStatus::Incomplete { next_offset } => next_offset,
        };
        on_event(UploadEvent::Committed(offset));
        let mut failures = 0;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(BackupError::Stopped);
            }
            if offset >= total {
                return Err(BackupError::Protocol(format!(
                    "Drive holds {offset} of {total} bytes but did not finish the upload"
                )));
            }
            let (error, hint) = match self.send_chunk(session_uri, source, offset, total, on_event, stop)? {
                ChunkOutcome::Complete(file) => return Ok(file),
                ChunkOutcome::Advanced(next) if next > offset => {
                    offset = next;
                    failures = 0;
                    on_event(UploadEvent::Committed(offset));
                    continue;
                }
                ChunkOutcome::Advanced(_) => (
                    BackupError::Protocol("Drive made no progress on an upload chunk".to_owned()),
                    None,
                ),
                ChunkOutcome::Retry(error, hint) => (error, hint),
            };
            self.back_off(failures, hint, error, stop)?;
            failures += 1;
            offset = match self.upload_status(session_uri, total, stop)? {
                UploadStatus::Complete(file) => return Ok(file),
                UploadStatus::Incomplete { next_offset } => next_offset,
            };
            on_event(UploadEvent::Committed(offset));
        }
    }

    fn send_chunk<S: Read + Seek>(
        &self,
        session_uri: &str,
        source: &mut S,
        offset: u64,
        total: u64,
        on_event: &mut dyn FnMut(UploadEvent),
        stop: &AtomicBool,
    ) -> Result<ChunkOutcome> {
        let chunk_len = self.chunk_bytes.min(total - offset);
        source
            .seek(SeekFrom::Start(offset))
            .map_err(BackupError::io("seek in the upload source"))?;
        let mut reader = ChunkReader {
            source,
            remaining: chunk_len,
            throttle: &self.throttle,
            stop,
            on_event,
        };
        let token = match self.auth.access_token() {
            Ok(token) => token,
            Err(error @ BackupError::Network(_)) => return Ok(ChunkOutcome::Retry(error, None)),
            Err(error) => return Err(error),
        };
        let sent = self
            .agent
            .put(session_uri)
            .config()
            .timeout_send_body(Some(self.send_timeout(chunk_len)))
            .build()
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Length", chunk_len.to_string())
            .header(
                "Content-Range",
                format!("bytes {offset}-{}/{total}", offset + chunk_len - 1),
            )
            .send(SendBody::from_reader(&mut reader));
        let response = match sent {
            Ok(response) => response,
            Err(_) if stop.load(Ordering::Relaxed) => return Err(BackupError::Stopped),
            Err(error) => return Ok(ChunkOutcome::Retry(network_error(&error), None)),
        };
        match response.status().as_u16() {
            200 | 201 => self.completed_file(response, stop).map(ChunkOutcome::Complete),
            308 => next_offset(&response).map(ChunkOutcome::Advanced),
            404 | 410 => Err(BackupError::SessionExpired),
            401 => {
                self.auth.invalidate_access_token();
                Ok(ChunkOutcome::Retry(error_from_response(response), None))
            }
            _ => {
                let hint = retry_after(&response);
                match error_from_response(response) {
                    error @ BackupError::Http { .. } if matches!(&error, BackupError::Http { status, reason, .. } if is_retryable_status(*status, reason.as_deref())) => {
                        Ok(ChunkOutcome::Retry(error, hint))
                    }
                    error => Err(error),
                }
            }
        }
    }

    /// Uploads a small in-memory document in one go and checks Drive's MD5 against `expected_md5`.
    pub fn upload_bytes(
        &self,
        request: &UploadRequest<'_>,
        bytes: &[u8],
        expected_md5: &str,
        stop: &AtomicBool,
    ) -> Result<DriveFile> {
        let session_uri = self.start_upload(request, stop)?;
        let file = self.resume_upload(&session_uri, &mut Cursor::new(bytes), request.total, &mut |_| {}, stop)?;
        verify_md5(&file, expected_md5, request.name)?;
        Ok(file)
    }
}

enum ChunkOutcome {
    Complete(DriveFile),
    /// Drive answered 308; the value is the next offset it expects.
    Advanced(u64),
    Retry(BackupError, Option<Duration>),
}

/// Compares Drive's checksum of the stored bytes with the one computed locally.
pub(crate) fn verify_md5(file: &DriveFile, expected_md5: &str, what: &str) -> Result<()> {
    let actual = file.md5_checksum.as_deref().unwrap_or_default();
    if actual.eq_ignore_ascii_case(expected_md5) {
        return Ok(());
    }
    Err(BackupError::ChecksumMismatch {
        what: what.to_owned(),
        expected: expected_md5.to_owned(),
        actual: actual.to_owned(),
    })
}
