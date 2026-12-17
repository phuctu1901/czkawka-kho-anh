//! Thumbnails, previews and face crops: decoding (ImageIO/AVFoundation on macOS, imagia elsewhere or as
//! fallback), resizing, JPEG encoding and the on-disk cache.

#[cfg(target_os = "macos")]
mod apple_image;
#[cfg(target_os = "macos")]
mod apple_video;
pub mod cache;
mod fallback;
#[cfg(test)]
mod tests;

use std::path::Path;

pub use cache::MediaCache;
use imagia::{ColorType, Encode, Image, Subsampling, ops::Filter};

use crate::{db::AssetFile, model::AssetKind};

pub const THUMB_SHORT_SIDE: u32 = 360;
pub const PREVIEW_LONG_SIDE: u32 = 2048;
pub const FACE_SIDE: u32 = 160;
/// Keeps panoramas from producing huge timeline thumbnails.
const THUMB_MAX_LONG_SIDE: u32 = 1440;
/// Decode bound when the picture size is not known yet.
const UNKNOWN_SIZE_BOUND: u32 = 1440;
/// Space around a face box, as a multiple of its longer side.
const FACE_MARGIN: f32 = 1.6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Variant {
    Thumb,
    Preview,
}

impl Variant {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Thumb => "thumb",
            Self::Preview => "preview",
        }
    }

    const fn quality(self) -> u8 {
        match self {
            Self::Thumb => 80,
            Self::Preview => 85,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RenderError {
    /// The file is not there (drive unplugged, moved); says nothing about the file itself.
    Missing,
    /// The file exists but no decoder could read it.
    Undecodable,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub duration_ms: Option<i64>,
    pub created: Option<CreationDate>,
    pub location: Option<(f64, f64)>,
}

/// Capture time as stored in the container: text (local with offset, or UTC with `Z`) or an absolute time.
#[derive(Clone, Debug, PartialEq)]
pub enum CreationDate {
    Text(String),
    UnixSeconds(f64),
}

pub fn video_info(path: &Path) -> Option<VideoInfo> {
    #[cfg(target_os = "macos")]
    if let Some(info) = apple_video::info(path) {
        return Some(info);
    }
    fallback::probe_video(path)
}

pub struct Rendered {
    pub jpeg: Vec<u8>,
    /// Upright size of the original, when the decoder reported it.
    pub source_size: Option<(u32, u32)>,
}

/// Output size for a picture of `width` x `height`; never enlarges.
pub fn target_size(width: u32, height: u32, variant: Variant) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (width, height);
    }
    let (short, long) = (width.min(height) as f64, width.max(height) as f64);
    let scale = match variant {
        Variant::Thumb => (f64::from(THUMB_SHORT_SIDE) / short).min(f64::from(THUMB_MAX_LONG_SIDE) / long),
        Variant::Preview => f64::from(PREVIEW_LONG_SIDE) / long,
    }
    .min(1.0);
    let side = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
    (side(width), side(height))
}

/// Long-side bound to ask a decoder for.
fn decode_bound(file: &AssetFile, variant: Variant) -> u32 {
    if file.width == 0 || file.height == 0 {
        return match variant {
            Variant::Thumb => UNKNOWN_SIZE_BOUND,
            Variant::Preview => PREVIEW_LONG_SIDE,
        };
    }
    let (w, h) = target_size(file.width, file.height, variant);
    w.max(h)
}

pub fn render(file: &AssetFile, variant: Variant) -> Result<Rendered, RenderError> {
    let path = Path::new(&file.path);
    if !path.is_file() {
        return Err(RenderError::Missing);
    }
    let bound = decode_bound(file, variant);
    let (image, source_size) = match file.kind {
        AssetKind::Image => decode_image(path, Some(bound))?,
        AssetKind::Video => (decode_video_frame(path, bound)?, None),
    };
    let (width, height) = target_size(image.width(), image.height(), variant);
    let image = fit(image, width, height)?;
    let jpeg = encode_jpeg(&image, variant.quality())?;
    Ok(Rendered { jpeg, source_size })
}

/// Upright picture, `max_pixels` on the long side (`None` = full size), and the original size when known.
fn decode_image(path: &Path, max_pixels: Option<u32>) -> Result<(Image, Option<(u32, u32)>), RenderError> {
    #[cfg(target_os = "macos")]
    if let Some(image) = apple_image::decode(path, max_pixels) {
        return Ok((image, None));
    }
    fallback::decode_image(path, max_pixels).ok_or(RenderError::Undecodable)
}

fn decode_video_frame(path: &Path, bound: u32) -> Result<Image, RenderError> {
    #[cfg(target_os = "macos")]
    if let Some(image) = apple_video::frame(path, bound) {
        return Ok(image);
    }
    fallback::video_frame(path, bound).ok_or(RenderError::Undecodable)
}

/// Upright 8-bit RGB picture of an asset for the AI (a poster frame for videos), long side at most `long_side`,
/// with the upright size of the source when the decoder knows it.
pub fn decode_rgb(file: &AssetFile, long_side: u32) -> Result<(Image, Option<(u32, u32)>), RenderError> {
    let path = Path::new(&file.path);
    if !path.is_file() {
        return Err(RenderError::Missing);
    }
    let (image, source_size) = match file.kind {
        AssetKind::Image => decode_image(path, Some(long_side))?,
        AssetKind::Video => (decode_video_frame(path, long_side)?, None),
    };
    let image = displayable(image)?;
    let image = if image.color() == ColorType::Rgb {
        image
    } else {
        image.to_color(ColorType::Rgb)
    };
    Ok((image, source_size))
}

/// Upright size of an image file read from its header (macOS) or `None` when that needs a full decode.
pub fn image_dimensions(path: &Path) -> Option<(u32, u32)> {
    #[cfg(target_os = "macos")]
    {
        apple_image::dimensions(path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        None
    }
}

/// 8-bit RGB or gray, as JPEG needs.
fn displayable(image: Image) -> Result<Image, RenderError> {
    if image.bits() == 8 && matches!(image.color(), ColorType::Rgb | ColorType::Gray) {
        return Ok(image);
    }
    let (width, height) = (image.width(), image.height());
    Image::from_u8(width, height, ColorType::Rgba, image.into_rgba8())
        .map(|rgba| rgba.to_color(ColorType::Rgb))
        .map_err(|_| RenderError::Undecodable)
}

fn fit(image: Image, width: u32, height: u32) -> Result<Image, RenderError> {
    let image = displayable(image)?;
    if image.width() <= width + 1 && image.height() <= height + 1 {
        return Ok(image);
    }
    Ok(image.resize(width, height, Filter::Lanczos3).unwrap_or(image))
}

fn encode_jpeg(image: &Image, quality: u8) -> Result<Vec<u8>, RenderError> {
    image
        .encode(Encode::Jpeg {
            quality,
            subsampling: Subsampling::S420,
        })
        .map_err(|_| RenderError::Undecodable)
}

/// Square crop around a face box given in pixels of the upright full-size picture.
pub fn render_face(file: &AssetFile, bbox: [f32; 4]) -> Result<Vec<u8>, RenderError> {
    let path = Path::new(&file.path);
    if !path.is_file() {
        return Err(RenderError::Missing);
    }
    let (image, _) = decode_image(path, None)?;
    let image = displayable(image)?;
    let (x, y, side) = face_square(bbox, file.width, image.width(), image.height()).ok_or(RenderError::Undecodable)?;
    let crop = image.crop(x, y, side, side).map_err(|_| RenderError::Undecodable)?;
    let face = if side > FACE_SIDE {
        crop.resize(FACE_SIDE, FACE_SIDE, Filter::Lanczos3).unwrap_or(crop)
    } else {
        crop
    };
    encode_jpeg(&face, 85)
}

/// Top-left corner and side of the crop, in pixels of the decoded image (which may differ from the original size).
fn face_square(bbox: [f32; 4], original_width: u32, width: u32, height: u32) -> Option<(u32, u32, u32)> {
    if width == 0 || height == 0 || bbox.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let [x1, y1, x2, y2] = bbox;
    let scale = if original_width > 0 {
        width as f32 / original_width as f32
    } else {
        1.0
    };
    let (cx, cy) = (f32::midpoint(x1, x2) * scale, f32::midpoint(y1, y2) * scale);
    let box_side = (x2 - x1).abs().max((y2 - y1).abs()) * scale * FACE_MARGIN;
    let side = (box_side.round() as u32).clamp(1, width.min(height));
    let half = side as f32 / 2.0;
    let left = (cx - half).clamp(0.0, (width - side) as f32).round() as u32;
    let top = (cy - half).clamp(0.0, (height - side) as f32).round() as u32;
    Some((left, top, side))
}
