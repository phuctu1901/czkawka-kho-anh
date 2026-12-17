//! `kho://localhost/<kind>/<id>`: thumbnails, previews, face crops and original files (with HTTP ranges so
//! `<video>` can seek).

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use tauri::http::{HeaderValue, Method, Request, Response, StatusCode, header};

use crate::{
    library::{Library, NotFound},
    media::Variant,
    tiles,
};

/// Largest body sent for one range request; players ask for the rest as they go.
const MAX_RANGE_CHUNK: u64 = 8 * 1024 * 1024;
/// Larger files are only sent in ranges, never whole.
const MAX_WHOLE_FILE: u64 = 256 * 1024 * 1024;

pub fn handle(library: &Library, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    if request.method() != Method::GET && request.method() != Method::HEAD {
        return status(StatusCode::METHOD_NOT_ALLOWED);
    }
    let parts: Vec<&str> = request.uri().path().trim_matches('/').split('/').collect();
    let range = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok());
    let id = |text: &str| text.parse::<i64>().ok();
    let mut response = match parts.as_slice() {
        ["thumb", item] => id(item).map_or_else(not_found, |id| jpeg(library.rendition(id, Variant::Thumb))),
        ["preview", item] => id(item).map_or_else(not_found, |id| jpeg(library.rendition(id, Variant::Preview))),
        ["face", item] => id(item).map_or_else(not_found, |id| jpeg(library.face(id))),
        ["original", item] => id(item).map_or_else(not_found, |id| original(library, id, range)),
        ["tile", z, x, y] => {
            tiles::parse_tile_path(z, x, y).map_or_else(not_found, |(z, x, y)| png(library.tiles.tile(z, x, y)))
        }
        _ => not_found(),
    };
    if request.method() == Method::HEAD {
        response.body_mut().clear();
    }
    response
}

fn builder(code: StatusCode) -> tauri::http::response::Builder {
    Response::builder()
        .status(code)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    *response.status_mut() = code;
    response
        .headers_mut()
        .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    response
}

fn not_found() -> Response<Vec<u8>> {
    status(StatusCode::NOT_FOUND)
}

fn png(result: Result<Vec<u8>, NotFound>) -> Response<Vec<u8>> {
    match result {
        Ok(bytes) => builder(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CACHE_CONTROL, "max-age=604800")
            .body(bytes)
            .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR)),
        Err(NotFound) => not_found(),
    }
}

fn jpeg(result: Result<Vec<u8>, NotFound>) -> Response<Vec<u8>> {
    match result {
        Ok(bytes) => builder(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/jpeg")
            .header(header::CACHE_CONTROL, "max-age=3600")
            .body(bytes)
            .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR)),
        Err(NotFound) => status(StatusCode::NOT_FOUND),
    }
}

pub fn content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_default(str::to_ascii_lowercase);
    match ext.as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" | "heics" => "image/heic",
        "heif" | "heifs" | "hif" => "image/heif",
        "avif" => "image/avif",
        "tif" | "tiff" => "image/tiff",
        "bmp" => "image/bmp",
        "jxl" => "image/jxl",
        "dng" => "image/x-adobe-dng",
        "mov" | "qt" => "video/quicktime",
        "mp4" | "m4v" => "video/mp4",
        "3gp" => "video/3gpp",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mpg" | "mpeg" => "video/mpeg",
        "m2ts" | "mts" => "video/mp2t",
        _ => "application/octet-stream",
    }
}

/// Inclusive byte range asked for by a `Range` header, clamped to the file and to [`MAX_RANGE_CHUNK`].
/// `None` means unsatisfiable (416); only the first range of a multi-range request is honoured.
pub fn parse_range(header: &str, size: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let (start, end) = spec.split(',').next()?.trim().split_once('-')?;
    let last = size.checked_sub(1)?;
    let (start, end) = match (start.trim(), end.trim()) {
        ("", suffix) => {
            let suffix: u64 = suffix.parse().ok().filter(|s| *s > 0)?;
            (size.saturating_sub(suffix), last)
        }
        (start, "") => (start.parse().ok()?, last),
        (start, end) => (start.parse().ok()?, end.parse::<u64>().ok()?.min(last)),
    };
    (start <= end).then(|| (start, end.min(start + MAX_RANGE_CHUNK - 1)))
}

fn original(library: &Library, id: i64, range: Option<&str>) -> Response<Vec<u8>> {
    let Ok(file) = library.db.asset_file(id) else {
        return status(StatusCode::NOT_FOUND);
    };
    library.priority.interactive();
    let path = Path::new(&file.path);
    let Ok(mut handle) = File::open(path) else {
        return status(StatusCode::NOT_FOUND);
    };
    let size = handle.metadata().map_or(0, |m| m.len());
    let mime = content_type(path);
    let range = match range.map(|header| parse_range(header, size)) {
        Some(Some(range)) => Some(range),
        Some(None) => {
            return builder(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                .body(Vec::new())
                .unwrap_or_else(|_| status(StatusCode::RANGE_NOT_SATISFIABLE));
        }
        None if size > MAX_WHOLE_FILE => Some((0, MAX_RANGE_CHUNK - 1)),
        None => None,
    };
    let (start, end) = range.unwrap_or((0, size.saturating_sub(1)));
    let length = if size == 0 { 0 } else { end - start + 1 };
    let mut body = Vec::with_capacity(length as usize);
    let read = handle
        .seek(SeekFrom::Start(start))
        .and_then(|_| handle.by_ref().take(length).read_to_end(&mut body));
    if let Err(e) = read {
        log::warn!("Cannot read {}: {e}", file.path);
        return status(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let response = match range {
        Some(_) => {
            builder(StatusCode::PARTIAL_CONTENT).header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"))
        }
        None => builder(StatusCode::OK),
    };
    response
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, body.len())
        .body(body)
        .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR))
}
