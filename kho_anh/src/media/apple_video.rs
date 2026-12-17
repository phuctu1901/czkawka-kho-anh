//! `AVFoundation`: video size, duration, capture date, location and a poster frame.

use std::path::Path;

use imagia::Image;
use objc2::rc::Retained;
use objc2_av_foundation::{
    AVAssetImageGenerator, AVMediaTypeVideo, AVMetadataCommonKeyLocation, AVMetadataItem, AVURLAsset,
};
use objc2_core_foundation::CGSize;
use objc2_core_media::CMTime;
use objc2_foundation::{NSString, NSURL};

use super::{CreationDate, VideoInfo, apple_image::image_from_cg};

fn asset(path: &Path) -> Option<Retained<AVURLAsset>> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
    // SAFETY: `url` is a valid file URL; no options are passed.
    Some(unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) })
}

#[expect(
    deprecated,
    reason = "the synchronous accessors are simpler on background threads and still supported"
)]
pub fn info(path: &Path) -> Option<VideoInfo> {
    objc2::rc::autoreleasepool(|_| {
        let asset = asset(path)?;
        // SAFETY: reading an immutable AVFoundation constant.
        let video_type = unsafe { AVMediaTypeVideo }?;
        // SAFETY: `asset` is live; these calls block until the properties are loaded.
        let track = unsafe { asset.tracksWithMediaType(video_type) }.firstObject()?;
        // SAFETY: `track` is a live track of `asset`.
        let (size, transform) = unsafe { (track.naturalSize(), track.preferredTransform()) };
        let rotated = transform.b.abs() > 0.5 || transform.c.abs() > 0.5;
        let (width, height) = (size.width.abs().round() as u32, size.height.abs().round() as u32);
        // SAFETY: `asset` is live.
        let duration = unsafe { asset.duration() };
        Some(VideoInfo {
            width: if rotated { height } else { width },
            height: if rotated { width } else { height },
            duration_ms: duration_ms(duration),
            // SAFETY: `asset` is live.
            created: unsafe { asset.creationDate() }.and_then(|item| creation_date(&item)),
            location: location(&asset),
        })
    })
}

fn duration_ms(time: CMTime) -> Option<i64> {
    (time.timescale > 0 && time.value >= 0).then(|| time.value.saturating_mul(1000) / i64::from(time.timescale))
}

fn creation_date(item: &AVMetadataItem) -> Option<CreationDate> {
    // SAFETY: `item` is a live metadata item.
    if let Some(text) = unsafe { item.stringValue() } {
        return Some(CreationDate::Text(text.to_string()));
    }
    // SAFETY: `item` is a live metadata item.
    unsafe { item.dateValue() }.map(|date| CreationDate::UnixSeconds(date.timeIntervalSince1970()))
}

fn location(asset: &AVURLAsset) -> Option<(f64, f64)> {
    // SAFETY: reading an immutable AVFoundation constant.
    let location_key = unsafe { AVMetadataCommonKeyLocation }?;
    // SAFETY: `asset` is live.
    let items = unsafe { asset.commonMetadata() };
    items.iter().find_map(|item| {
        // SAFETY: `item` is a live metadata item.
        let key = unsafe { item.commonKey() }?;
        if !key.isEqualToString(location_key) {
            return None;
        }
        // SAFETY: `item` is a live metadata item.
        parse_iso6709(&unsafe { item.stringValue() }?.to_string())
    })
}

/// `+10.7769+106.7009+005.000/` (ISO 6709, as written by phones) to latitude and longitude.
pub fn parse_iso6709(text: &str) -> Option<(f64, f64)> {
    let mut starts = text
        .char_indices()
        .filter(|(_, c)| matches!(c, '+' | '-'))
        .map(|(i, _)| i);
    let lat_start = starts.next()?;
    let lon_start = starts.next()?;
    let end = starts.next().or_else(|| text.find('/')).unwrap_or(text.len());
    let lat: f64 = text.get(lat_start..lon_start)?.parse().ok()?;
    let lon: f64 = text.get(lon_start..end)?.parse().ok()?;
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
}

/// Upright frame about one second in (or the middle of a shorter clip), long side at most `max_pixels`.
#[expect(
    deprecated,
    reason = "the synchronous frame grab is simpler on background threads and still supported"
)]
pub fn frame(path: &Path, max_pixels: u32) -> Option<Image> {
    objc2::rc::autoreleasepool(|_| {
        let asset = asset(path)?;
        // SAFETY: `asset` is live.
        let generator = unsafe { AVAssetImageGenerator::assetImageGeneratorWithAsset(&asset) };
        let side = f64::from(max_pixels);
        // SAFETY: `generator` is live and configured before use.
        unsafe {
            generator.setAppliesPreferredTrackTransform(true);
            generator.setMaximumSize(CGSize::new(side, side));
        }
        // SAFETY: `asset` is live.
        let duration = duration_ms(unsafe { asset.duration() }).unwrap_or(0);
        let at_ms = if duration > 2000 { 1000 } else { duration / 2 };
        // SAFETY: plain value constructor.
        let at = unsafe { CMTime::new(at_ms, 1000) };
        // SAFETY: `generator` is live; a null actual-time pointer is allowed.
        let image = unsafe { generator.copyCGImageAtTime_actualTime_error(at, std::ptr::null_mut()) }.ok()?;
        image_from_cg(&image)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso6709_location() {
        assert_eq!(parse_iso6709("+10.7769+106.7009+005.000/"), Some((10.7769, 106.7009)));
        assert_eq!(parse_iso6709("-33.8688+151.2093/"), Some((-33.8688, 151.2093)));
        assert_eq!(parse_iso6709("garbage"), None);
    }
}
