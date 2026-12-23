//! `POST /api/assets`: streams the multipart body into the staging folder while hashing it, then hands the
//! verified file to [`super::commit`]. Nothing reaches the library before the whole body arrived intact.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use axum::{
    Extension, Json,
    extract::{Multipart, State, multipart::Field},
    http::{HeaderMap, StatusCode, header::CONTENT_LENGTH},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use log::{debug, warn};
use serde_json::json;
use sha1::{Digest, Sha1};
use tokio::{fs::OpenOptions, io::AsyncWriteExt, time::timeout};

use super::{auth::Auth, blocking, commit};
use crate::{DeviceInfo, LastUpload, ServerEvent, UploadOutcome, db::now_wire, error::ApiError, state::AppState};

/// What Immich answers when a user is out of quota; the phone app stops its backup run on this exact text
/// instead of trying every remaining file.
pub(crate) const NO_SPACE_MESSAGE: &str = "Quota has been exceeded!";
const FILE_FIELD: &str = "assetData";
const SIDECAR_FIELD: &str = "sidecarData";
/// Longest accepted text field; the largest real one is the `metadata` JSON of a few hundred bytes.
const MAX_FIELD_BYTES: usize = 64 * 1024;
const MAX_FIELDS: usize = 32;
const PROGRESS_STEP: u64 = 4 * 1024 * 1024;
const SPACE_CHECK_STEP: u64 = 32 * 1024 * 1024;

/// One upload from first byte to outcome: keeps the in-flight count right and always reports an end, even
/// when the connection is cut and the handler is simply dropped.
pub(crate) struct Flight {
    state: Arc<AppState>,
    pub(crate) upload_id: u64,
    pub(crate) device: DeviceInfo,
    finished: AtomicBool,
}

impl Flight {
    fn start(state: Arc<AppState>, device: DeviceInfo, expected_bytes: Option<u64>) -> Arc<Self> {
        let upload_id = state.next_upload_id();
        state.upload_started();
        state.events.emit(ServerEvent::UploadStarted {
            upload_id,
            device: device.clone(),
            expected_bytes,
        });
        Arc::new(Self {
            state,
            upload_id,
            device,
            finished: AtomicBool::new(false),
        })
    }

    pub(crate) fn finish(&self, outcome: UploadOutcome) {
        if self.finished.swap(true, Ordering::SeqCst) {
            return;
        }
        let stored = match &outcome {
            UploadOutcome::Stored(file) => Some(LastUpload {
                at: now_wire(),
                file: (**file).clone(),
            }),
            _ => None,
        };
        self.state.upload_ended(stored);
        self.state.events.emit(ServerEvent::UploadFinished {
            upload_id: self.upload_id,
            outcome,
        });
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        self.finish(UploadOutcome::Failed {
            reason: "the connection was closed before the upload finished".to_string(),
        });
    }
}

/// A file in the staging folder that disappears unless it was moved into the library.
pub(crate) struct StagedFile {
    pub(crate) path: PathBuf,
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        match std::fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => warn!("Cannot remove staged upload {:?}: {error}", self.path),
        }
    }
}

/// The file part of an upload, complete on disk.
pub(crate) struct Received {
    pub(crate) staged: StagedFile,
    /// File name of the multipart part; the `filename` field overrides it.
    pub(crate) part_name: Option<String>,
    pub(crate) size: u64,
    pub(crate) sha1: [u8; 20],
    pub(crate) blake3: String,
}

/// SHA-1 as the clients write it: 40 hex digits or 28 base64 characters.
pub(crate) fn parse_checksum(text: &str) -> Option<[u8; 20]> {
    let bytes = if text.len() == 28 {
        STANDARD.decode(text).ok()?
    } else {
        hex::decode(text).ok()?
    };
    bytes.try_into().ok()
}

fn low_disk_space(state: &AppState, free_bytes: u64) -> ApiError {
    warn!(
        "Refusing an upload: {free_bytes} bytes free, the floor is {}",
        state.free_space_floor
    );
    state.events.emit(ServerEvent::LowDiskSpace {
        free_bytes,
        floor_bytes: state.free_space_floor,
    });
    ApiError::bad_request(NO_SPACE_MESSAGE)
}

fn library_unavailable(error: &std::io::Error) -> ApiError {
    warn!("The library cannot take uploads: {error}");
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "The library is not available")
}

fn check_space(state: &AppState, incoming_bytes: u64) -> Result<(), ApiError> {
    let free = state.sink.free_bytes().map_err(|e| library_unavailable(&e))?;
    if free < state.free_space_floor.saturating_add(incoming_bytes) {
        return Err(low_disk_space(state, free));
    }
    Ok(())
}

fn multipart_error(error: &axum::extract::multipart::MultipartError) -> ApiError {
    ApiError::new(error.status(), format!("Upload failed: {}", error.body_text()))
}

fn idle_timeout() -> ApiError {
    ApiError::new(StatusCode::REQUEST_TIMEOUT, "Upload stalled")
}

async fn receive_file(
    state: &AppState,
    flight: &Flight,
    field: &mut Field<'_>,
    staging: &Path,
    expected_bytes: Option<u64>,
) -> Result<Received, ApiError> {
    let part_name = field.file_name().map(str::to_string);
    let staged = StagedFile {
        path: staging.join(format!("{}.part", uuid::Uuid::new_v4().simple())),
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staged.path)
        .await
        .map_err(|e| library_unavailable(&e))?;
    let (mut sha1, mut blake3) = (Sha1::new(), blake3::Hasher::new());
    let (mut size, mut reported, mut space_checked) = (0u64, 0u64, 0u64);
    loop {
        let chunk = timeout(state.limits.upload_idle_timeout, field.chunk())
            .await
            .map_err(|_| idle_timeout())?
            .map_err(|e| multipart_error(&e))?;
        let Some(chunk) = chunk else {
            break;
        };
        size += chunk.len() as u64;
        if size > state.limits.max_upload_bytes {
            return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "File is too large"));
        }
        if size - space_checked >= SPACE_CHECK_STEP {
            space_checked = size;
            check_space(state, 0)?;
        }
        sha1.update(&chunk);
        blake3.update(&chunk);
        file.write_all(&chunk).await.map_err(|e| library_unavailable(&e))?;
        if size - reported >= PROGRESS_STEP {
            reported = size;
            state.events.emit(ServerEvent::UploadProgress {
                upload_id: flight.upload_id,
                file_name: part_name.clone(),
                received_bytes: size,
                expected_bytes,
            });
        }
    }
    file.flush().await.map_err(|e| library_unavailable(&e))?;
    drop(file);
    Ok(Received {
        staged,
        part_name,
        size,
        sha1: sha1.finalize().into(),
        blake3: blake3.finalize().to_hex().to_string(),
    })
}

async fn drain(state: &AppState, field: &mut Field<'_>) -> Result<(), ApiError> {
    while timeout(state.limits.upload_idle_timeout, field.chunk())
        .await
        .map_err(|_| idle_timeout())?
        .map_err(|e| multipart_error(&e))?
        .is_some()
    {}
    Ok(())
}

async fn read_text(state: &AppState, field: &mut Field<'_>) -> Result<String, ApiError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = timeout(state.limits.upload_idle_timeout, field.chunk())
        .await
        .map_err(|_| idle_timeout())?
        .map_err(|e| multipart_error(&e))?
    {
        if bytes.len() + chunk.len() > MAX_FIELD_BYTES {
            return Err(ApiError::bad_request("Form field is too long"));
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|_| ApiError::bad_request("Form field is not UTF-8"))
}

/// Reads every part: text fields into a map, the file into the staging folder.
async fn receive(
    state: &AppState,
    flight: &Flight,
    multipart: &mut Multipart,
    expected_bytes: Option<u64>,
) -> Result<(HashMap<String, String>, Received), ApiError> {
    let staging = state.sink.staging_dir().map_err(|e| library_unavailable(&e))?;
    let mut fields = HashMap::new();
    let mut received = None;
    loop {
        let field = timeout(state.limits.upload_idle_timeout, multipart.next_field())
            .await
            .map_err(|_| idle_timeout())?
            .map_err(|e| multipart_error(&e))?;
        let Some(mut field) = field else {
            break;
        };
        let name = field.name().unwrap_or_default().to_string();
        match name.as_str() {
            FILE_FIELD if received.is_some() => return Err(ApiError::bad_request("Only one file per upload")),
            FILE_FIELD => received = Some(receive_file(state, flight, &mut field, &staging, expected_bytes).await?),
            SIDECAR_FIELD => {
                debug!("Ignoring the sidecar of upload {}", flight.upload_id);
                drain(state, &mut field).await?;
            }
            _ if fields.len() >= MAX_FIELDS => return Err(ApiError::bad_request("Too many form fields")),
            _ => {
                let text = read_text(state, &mut field).await?;
                fields.insert(name, text);
            }
        }
    }
    let received = received.ok_or_else(|| ApiError::bad_request("Field \"assetData\" is required"))?;
    if received.size == 0 {
        return Err(ApiError::bad_request("File is empty"));
    }
    Ok((fields, received))
}

fn duplicate_response(asset_id: &str) -> Response {
    (StatusCode::OK, Json(json!({ "id": asset_id, "status": "duplicate" }))).into_response()
}

async fn handle(
    state: &Arc<AppState>,
    flight: &Arc<Flight>,
    headers: &HeaderMap,
    multipart: &mut Multipart,
    expected_bytes: Option<u64>,
) -> Result<Response, ApiError> {
    let announced = match headers.get("x-immich-checksum").and_then(|value| value.to_str().ok()) {
        Some(text) => Some(parse_checksum(text).ok_or_else(|| ApiError::bad_request("Invalid x-immich-checksum"))?),
        None => None,
    };
    // A known checksum is answered before a single body byte is read.
    if let Some(sha1) = announced
        && let Some(existing) = state.store.asset_by_sha1(&sha1)?
    {
        flight.finish(UploadOutcome::Duplicate {
            asset_id: existing.id.clone(),
        });
        return Ok(duplicate_response(&existing.id));
    }
    check_space(state, expected_bytes.unwrap_or(0))?;
    let (fields, received) = receive(state, flight, multipart, expected_bytes).await?;
    if announced.is_some_and(|sha1| sha1 != received.sha1) {
        return Err(ApiError::bad_request(
            "Checksum mismatch: the file was damaged in transit",
        ));
    }
    let fields = commit::UploadFields::parse(&fields, received.part_name.as_deref())?;
    if fields.declared_size.is_some_and(|size| size != received.size) {
        return Err(ApiError::bad_request("Size mismatch: the file was cut in transit"));
    }
    let (state, flight) = (Arc::clone(state), Arc::clone(flight));
    // Runs to the end even if the client goes away now: the file is whole and verified.
    let committed = blocking(move || commit::commit(&state, &flight, &received, &fields)).await?;
    let body = json!({ "id": committed.asset_id, "status": if committed.created { "created" } else { "duplicate" } });
    let status = if committed.created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(body)).into_response())
}

pub(crate) async fn upload_asset(
    State(state): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Response {
    let expected_bytes = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|text| text.parse().ok());
    let flight = Flight::start(Arc::clone(&state), auth.device(), expected_bytes);
    let response = match handle(&state, &flight, &headers, &mut multipart, expected_bytes).await {
        Ok(response) => response,
        Err(error) => {
            flight.finish(UploadOutcome::Failed {
                reason: error.message.clone(),
            });
            error.into_response()
        }
    };
    discard_rest(&state, &mut multipart).await;
    response
}

/// Reads what the client is still sending and throws it away. An answer given while the body is still
/// arriving reaches most clients as a broken connection instead; the phone must be able to read a refusal
/// (above all the "no space" one) to act on it.
async fn discard_rest(state: &AppState, multipart: &mut Multipart) {
    let mut discarded = 0u64;
    while discarded <= state.limits.max_upload_bytes {
        let Ok(Ok(Some(mut field))) = timeout(state.limits.upload_idle_timeout, multipart.next_field()).await else {
            return;
        };
        while let Ok(Ok(Some(chunk))) = timeout(state.limits.upload_idle_timeout, field.chunk()).await {
            discarded += chunk.len() as u64;
            if discarded > state.limits.max_upload_bytes {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_are_read_as_hex_or_base64() {
        let sha1: [u8; 20] = Sha1::digest(b"hello").into();
        assert_eq!(parse_checksum(&hex::encode(sha1)), Some(sha1));
        assert_eq!(parse_checksum(&hex::encode(sha1).to_uppercase()), Some(sha1));
        assert_eq!(parse_checksum(&STANDARD.encode(sha1)), Some(sha1));
        assert_eq!(parse_checksum("abcd"), None);
        assert_eq!(parse_checksum("not a checksum at all, definitely"), None);
    }
}
