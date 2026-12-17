//! `ImageIO` decoding: hardware HEVC decode for HEIC and cheap header reads for every format macOS knows.

use std::path::Path;

use imagia::{ColorType, Image};
use objc2_core_foundation::{
    CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_image_io::{
    CGImageSource, kCGImagePropertyOrientation, kCGImagePropertyPixelHeight, kCGImagePropertyPixelWidth,
    kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
    kCGImageSourceShouldCache, kCGImageSourceThumbnailMaxPixelSize,
};

fn open(path: &Path) -> Option<CFRetained<CGImageSource>> {
    let url = CFURL::from_file_path(path)?;
    // SAFETY: `url` is a valid file URL and no options dictionary is passed.
    let source = unsafe { CGImageSource::with_url(&url, None) }?;
    // SAFETY: `source` is a live image source.
    (unsafe { source.count() } > 0).then_some(source)
}

fn number(dict: &CFDictionary<CFString, CFType>, key: &CFString) -> Option<i64> {
    dict.get(key)?.downcast::<CFNumber>().ok()?.as_i64()
}

/// Pixel size after the EXIF orientation is applied, read from the header only.
pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    objc2::rc::autoreleasepool(|_| {
        let source = open(path)?;
        // SAFETY: `source` is live and has at least one image.
        let index = unsafe { source.primary_image_index() };
        // SAFETY: the index comes from the source itself; no options dictionary is passed.
        let properties = unsafe { source.properties_at_index(index, None) }?;
        // SAFETY: ImageIO property dictionaries map CFString keys to CF values.
        let properties = unsafe { properties.cast_unchecked::<CFString, CFType>() };
        // SAFETY: reading immutable ImageIO constants.
        let (width_key, height_key, orientation_key) = unsafe {
            (
                kCGImagePropertyPixelWidth,
                kCGImagePropertyPixelHeight,
                kCGImagePropertyOrientation,
            )
        };
        let width = u32::try_from(number(properties, width_key)?).ok()?;
        let height = u32::try_from(number(properties, height_key)?).ok()?;
        let swaps_sides = matches!(number(properties, orientation_key), Some(5..=8));
        Some(if swaps_sides { (height, width) } else { (width, height) })
    })
}

/// Upright picture whose long side is at most `max_pixels` (`None` = full size), decoded by `ImageIO`.
pub fn decode(path: &Path, max_pixels: Option<u32>) -> Option<Image> {
    objc2::rc::autoreleasepool(|_| {
        let source = open(path)?;
        let image = upright_image(&source, max_pixels)?;
        image_from_cg(&image)
    })
}

fn upright_image(source: &CGImageSource, max_pixels: Option<u32>) -> Option<CFRetained<CGImage>> {
    // SAFETY: reading immutable ImageIO constants.
    let (always, transform, cache, max_size) = unsafe {
        (
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceShouldCache,
            kCGImageSourceThumbnailMaxPixelSize,
        )
    };
    let max_number = max_pixels.map(|max| CFNumber::new_i64(i64::from(max)));
    let mut keys: Vec<&CFString> = vec![always, transform, cache];
    let mut values: Vec<&CFType> = vec![CFBoolean::new(true), CFBoolean::new(true), CFBoolean::new(false)];
    if let Some(max_number) = &max_number {
        keys.push(max_size);
        values.push(max_number);
    }
    let options = CFDictionary::from_slices(&keys, &values);
    // SAFETY: `source` is live.
    let index = unsafe { source.primary_image_index() };
    // SAFETY: the options dictionary maps CFString keys to the CFBoolean/CFNumber values ImageIO expects.
    unsafe { source.thumbnail_at_index(index, Some(options.as_opaque())) }
}

/// Renders a Core Graphics image into 8-bit sRGB samples (wide-gamut and 16-bit sources are converted).
pub fn image_from_cg(image: &CGImage) -> Option<Image> {
    let width = CGImage::width(Some(image));
    let height = CGImage::height(Some(image));
    if width == 0 || height == 0 {
        return None;
    }
    let bytes_per_row = width.checked_mul(4)?;
    let mut rgbx = vec![0_u8; bytes_per_row.checked_mul(height)?];
    // SAFETY: reading an immutable Core Graphics constant.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    {
        // SAFETY: `rgbx` holds `height` rows of `bytes_per_row` bytes and outlives the context, which is dropped
        // at the end of this block before the buffer is read.
        let context = unsafe {
            CGBitmapContextCreate(
                rgbx.as_mut_ptr().cast(),
                width,
                height,
                8,
                bytes_per_row,
                Some(&space),
                CGImageAlphaInfo::NoneSkipLast.0,
            )
        }?;
        let rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width as f64, height as f64));
        CGContext::draw_image(Some(&context), rect, Some(image));
    }
    let mut rgb = Vec::with_capacity(width * height * 3);
    for &[r, g, b, _] in rgbx.as_chunks::<4>().0 {
        rgb.extend_from_slice(&[r, g, b]);
    }
    Image::from_u8(
        u32::try_from(width).ok()?,
        u32::try_from(height).ok()?,
        ColorType::Rgb,
        rgb,
    )
    .ok()
}
