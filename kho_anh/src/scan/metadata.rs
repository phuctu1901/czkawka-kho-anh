//! Reads what the index stores about one file: size after orientation, capture date, camera, exposure, GPS.

use std::{
    fs::File,
    io::Read,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
};

use imagia::{Exif, Value};

use super::dates;
use crate::{
    media::{self, VideoInfo},
    model::{AssetKind, DateSource},
};

/// EXIF sits in the first segments of a JPEG and near the start of most other files.
const HEADER_BYTES: u64 = 512 * 1024;
const MAX_FULL_READ: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileMeta {
    pub width: u32,
    pub height: u32,
    pub taken_at: Option<String>,
    pub date_source: Option<DateSource>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    pub f_number: Option<f64>,
    pub exposure: Option<f64>,
    pub iso: Option<i64>,
    pub focal: Option<f64>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub duration_ms: Option<i64>,
}

pub fn read(path: &Path, kind: AssetKind, size: u64, relative_folder: &Path, mtime_nanos: i64) -> FileMeta {
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let (mut meta, metadata_date) = match kind {
        AssetKind::Image => read_image(path, size),
        AssetKind::Video => read_video(path),
    };
    if let Some((taken_at, source)) = dates::resolve(metadata_date, file_name, relative_folder, mtime_nanos) {
        meta.taken_at = Some(taken_at);
        meta.date_source = Some(source);
    }
    meta
}

fn read_bytes(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(limit).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn parse_exif(bytes: &[u8]) -> Option<Exif> {
    catch_unwind(AssertUnwindSafe(|| imagia::read_exif(bytes).ok().flatten()))
        .ok()
        .flatten()
}

/// EXIF from the file header, or from the whole file when the header holds none (HEIC may keep it further in).
fn read_exif(path: &Path, size: u64) -> (Option<Exif>, Option<Vec<u8>>) {
    let Some(header) = read_bytes(path, HEADER_BYTES) else {
        return (None, None);
    };
    if let Some(exif) = parse_exif(&header) {
        return (Some(exif), Some(header));
    }
    if size <= HEADER_BYTES || size > MAX_FULL_READ {
        return (None, Some(header));
    }
    let whole = read_bytes(path, MAX_FULL_READ);
    (whole.as_deref().and_then(parse_exif), whole.or(Some(header)))
}

fn read_image(path: &Path, size: u64) -> (FileMeta, Option<String>) {
    let (exif, bytes) = read_exif(path, size);
    let (width, height) = media::image_dimensions(path)
        .or_else(|| bytes.as_deref().and_then(|b| jpeg_dimensions(b, exif.as_ref())))
        .unwrap_or((0, 0));
    let mut meta = FileMeta {
        width,
        height,
        ..FileMeta::default()
    };
    let Some(exif) = exif else {
        return (meta, None);
    };
    meta.make = clean_text(exif.make());
    meta.model = clean_text(exif.model());
    meta.lens = match exif.get("LensModel") {
        Some(Value::Ascii(text)) => clean_text(Some(text)),
        _ => None,
    };
    meta.f_number = exif.f_number().filter(|v| v.is_finite() && *v > 0.0);
    meta.exposure = exif.exposure_time().filter(|v| v.is_finite() && *v > 0.0);
    meta.iso = exif.iso().map(i64::from).filter(|v| *v > 0);
    meta.focal = exif.focal_length().filter(|v| v.is_finite() && *v > 0.0);
    if let Some((lat, lon)) = exif.gps_position().filter(|p| valid_position(*p)) {
        meta.lat = Some(lat);
        meta.lon = Some(lon);
    }
    let date = exif.date_time_original().and_then(|text| dates::from_exif_text(&text));
    (meta, date)
}

/// Header-only size for JPEG when the platform has no image reader; other formats are measured when thumbnailed.
fn jpeg_dimensions(bytes: &[u8], exif: Option<&Exif>) -> Option<(u32, u32)> {
    if imagia::Format::detect(bytes) != Some(imagia::Format::Jpeg) {
        return None;
    }
    let info = catch_unwind(AssertUnwindSafe(|| imagia::info(bytes).ok()))
        .ok()
        .flatten()?;
    let swaps = matches!(exif.and_then(Exif::orientation), Some(5..=8));
    Some(if swaps {
        (info.height, info.width)
    } else {
        (info.width, info.height)
    })
}

fn read_video(path: &Path) -> (FileMeta, Option<String>) {
    let Some(info) = media::video_info(path) else {
        return (FileMeta::default(), None);
    };
    let VideoInfo {
        width,
        height,
        duration_ms,
        created,
        location,
    } = info;
    let date = created.as_ref().and_then(dates::from_creation_date);
    let (lat, lon) = location.filter(|p| valid_position(*p)).unzip();
    (
        FileMeta {
            width,
            height,
            lat,
            lon,
            duration_ms,
            ..FileMeta::default()
        },
        date,
    )
}

fn clean_text(text: Option<String>) -> Option<String> {
    let text = text?;
    let trimmed = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Cameras without a fix often write 0,0.
fn valid_position((lat, lon): (f64, f64)) -> bool {
    lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
        && (lat.abs() > 1e-6 || lon.abs() > 1e-6)
}
