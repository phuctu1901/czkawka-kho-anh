//! Pixel operations shared by the models: resizing, letterboxing, affine warping and tensor layout.

use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
    images::{Image, ImageRef},
};

use crate::{RgbImage, error::MlError};

/// Resizes to exactly `width x height` ignoring the aspect ratio (`open_clip`'s `squash` mode).
///
/// Pillow-style convolution, so downscaling is antialiased like `PIL.Image.resize`.
pub(crate) fn resize(image: RgbImage<'_>, width: u32, height: u32, filter: FilterType) -> Result<Vec<u8>, MlError> {
    image.validate()?;
    let source = ImageRef::new(image.width, image.height, image.data, PixelType::U8x3)
        .map_err(|e| MlError::InvalidImage(e.to_string()))?;
    let mut target = Image::new(width, height, PixelType::U8x3);
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(filter));
    Resizer::new()
        .resize(&source, &mut target, &options)
        .map_err(|e| MlError::InvalidImage(e.to_string()))?;
    Ok(target.into_vec())
}

/// HWC `u8` pixels to a CHW `f32` tensor with `(value * scale - mean) / std` per channel, appended to `out`.
pub(crate) fn to_chw(pixels: &[u8], scale: f32, mean: [f32; 3], std: [f32; 3], out: &mut Vec<f32>) {
    for channel in 0..3 {
        let (m, s) = (
            mean.get(channel).copied().unwrap_or(0.0),
            std.get(channel).copied().unwrap_or(1.0),
        );
        out.extend(
            pixels
                .iter()
                .skip(channel)
                .step_by(3)
                .map(|&value| (f32::from(value) * scale - m) / s),
        );
    }
}

/// Fits the image into a `size x size` black canvas anchored top-left, keeping the aspect ratio.
/// Returns the canvas and the factor that maps canvas coordinates back to image coordinates.
pub(crate) fn letterbox(image: RgbImage<'_>, size: u32) -> Result<(Vec<u8>, f32), MlError> {
    let (width, height) = letterbox_dims(image.width, image.height, size);
    let resized = resize(image, width, height, FilterType::Bilinear)?;
    let mut canvas = vec![0_u8; size as usize * size as usize * 3];
    let row = width as usize * 3;
    for (target, source) in canvas
        .chunks_exact_mut(size as usize * 3)
        .zip(resized.chunks_exact(row))
    {
        if let Some(prefix) = target.get_mut(..row) {
            prefix.copy_from_slice(source);
        }
    }
    Ok((canvas, image.height as f32 / height as f32))
}

/// Size of the image inside the letterbox, as Immich computes it (longer side fills `size`, the other truncates).
pub(crate) fn letterbox_dims(width: u32, height: u32, size: u32) -> (u32, u32) {
    if height > width {
        ((size as u64 * width as u64 / height as u64).max(1) as u32, size)
    } else {
        (size, (size as u64 * height as u64 / width as u64).max(1) as u32)
    }
}

/// A 2x3 affine matrix mapping source to destination coordinates: `[a, b, tx, c, d, ty]`.
pub(crate) type Affine = [f32; 6];

/// `cv2.warpAffine` equivalent: bilinear sampling, black outside the source.
pub(crate) fn warp_affine(image: RgbImage<'_>, matrix: &Affine, size: u32) -> Vec<u8> {
    let inverse = invert_affine(matrix);
    let mut out = vec![0_u8; size as usize * size as usize * 3];
    let [m00, m01, m02, m10, m11, m12] = inverse;
    for (index, pixel) in out.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let (col, row) = ((index % size as usize) as f32, (index / size as usize) as f32);
        sample_bilinear(image, m00 * col + m01 * row + m02, m10 * col + m11 * row + m12, pixel);
    }
    out
}

fn invert_affine(&[a, b, tx, c, d, ty]: &Affine) -> Affine {
    let det = a * d - b * c;
    if det == 0.0 {
        return [0.0; 6];
    }
    let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
    [ia, ib, -(ia * tx + ib * ty), ic, id, -(ic * tx + id * ty)]
}

fn sample_bilinear(image: RgbImage<'_>, x: f32, y: f32, out: &mut [u8]) {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (x0, y0) = (x0 as i64, y0 as i64);
    let pixel = |px: i64, py: i64, channel: usize| -> f32 {
        if px < 0 || py < 0 || px >= i64::from(image.width) || py >= i64::from(image.height) {
            return 0.0;
        }
        let offset = (py as usize * image.width as usize + px as usize) * 3 + channel;
        image.data.get(offset).map_or(0.0, |&v| f32::from(v))
    };
    for (channel, value) in out.iter_mut().enumerate() {
        let top = pixel(x0, y0, channel) * (1.0 - fx) + pixel(x0 + 1, y0, channel) * fx;
        let bottom = pixel(x0, y0 + 1, channel) * (1.0 - fx) + pixel(x0 + 1, y0 + 1, channel) * fx;
        *value = (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterbox_dims_match_immich() {
        assert_eq!(letterbox_dims(1280, 853, 640), (640, 426));
        assert_eq!(letterbox_dims(853, 1280, 640), (426, 640));
        assert_eq!(letterbox_dims(100, 100, 640), (640, 640));
        assert_eq!(letterbox_dims(10_000, 1, 640), (640, 1));
    }

    #[test]
    fn letterbox_places_image_top_left_on_black() {
        let data = vec![200_u8; 4 * 2 * 3];
        let (canvas, scale) = letterbox(
            RgbImage {
                width: 4,
                height: 2,
                data: &data,
            },
            8,
        )
        .unwrap();
        assert_eq!(scale, 0.5);
        assert_eq!(canvas.len(), 8 * 8 * 3);
        assert!(canvas[..8 * 3].iter().all(|&v| v == 200), "first row is image");
        assert!(
            canvas[4 * 8 * 3..].iter().all(|&v| v == 0),
            "rows below the image are padding"
        );
    }

    #[test]
    fn squash_resize_keeps_flat_colour() {
        let data: Vec<u8> = [10_u8, 20, 30].repeat(50 * 30);
        let out = resize(
            RgbImage {
                width: 50,
                height: 30,
                data: &data,
            },
            7,
            7,
            FilterType::CatmullRom,
        )
        .unwrap();
        assert_eq!(out, [10_u8, 20, 30].repeat(49));
    }

    #[test]
    fn chw_normalization() {
        let mut out = Vec::new();
        to_chw(&[0, 255, 51, 255, 0, 102], 1.0 / 255.0, [0.5; 3], [0.5; 3], &mut out);
        let expected = [-1.0, 1.0, 1.0, -1.0, -0.6, -0.2];
        assert!(out.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-5), "{out:?}");
    }

    #[test]
    fn warp_identity_and_translation() {
        let data: Vec<u8> = (0..4 * 4 * 3).map(|v| v as u8).collect();
        let image = RgbImage {
            width: 4,
            height: 4,
            data: &data,
        };
        assert_eq!(warp_affine(image, &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0], 4), data);
        // Shifting the destination right by one leaves column 0 black and copies column 0 into column 1.
        let shifted = warp_affine(image, &[1.0, 0.0, 1.0, 0.0, 1.0, 0.0], 4);
        assert_eq!(&shifted[..3], &[0, 0, 0]);
        assert_eq!(&shifted[3..6], &data[..3]);
    }

    #[test]
    fn invert_affine_round_trips() {
        let matrix = [0.8, -0.6, 5.0, 0.6, 0.8, -3.0];
        let inverse = invert_affine(&matrix);
        let (x, y) = (7.0_f32, 11.0_f32);
        let (u, v) = (
            matrix[0] * x + matrix[1] * y + matrix[2],
            matrix[3] * x + matrix[4] * y + matrix[5],
        );
        let (bx, by) = (
            inverse[0] * u + inverse[1] * v + inverse[2],
            inverse[3] * u + inverse[4] * v + inverse[5],
        );
        assert!((bx - x).abs() < 1e-4 && (by - y).abs() < 1e-4);
    }
}
