//! On-device machine learning for Kho Ảnh, mirroring Immich's machine-learning service in-process.
//!
//! - Smart search: [`Clip`] embeds images and text queries (Vietnamese and English alike) into one space using
//!   Immich's `ViT-B-16-SigLIP2__webli` export; rank images by [`cosine_similarity`] to a query embedding.
//! - Faces: [`FaceAnalyzer`] runs Immich's `buffalo_l` (SCRFD detector + `ArcFace` recognizer) and
//!   [`cluster_faces`] groups the embeddings into people the way Immich does.
//!
//! Models are fetched once by [`ModelStore::download`]; nothing else touches the network.
//! All model types are `Send + Sync`: each ONNX session sits behind a mutex, so concurrent callers are safe and
//! serialized per model while image preprocessing runs in parallel outside the lock. On macOS the image models run
//! on `CoreML` by default ([`Backend`]); the CLIP text model always runs on CPU.

mod clip;
mod cluster;
mod error;
mod face;
mod manifest;
mod preprocess;
mod runtime;
mod store;

pub use clip::Clip;
pub use cluster::{DEFAULT_MAX_DISTANCE, DEFAULT_MIN_FACES, FaceAssignment, cluster_faces};
pub use error::MlError;
pub use face::{DEFAULT_MIN_SCORE, DetectedFace, FaceAnalyzer};
pub use runtime::Backend;
pub use store::{ModelFile, ModelStore};

/// A borrowed, tightly packed RGB8 image (`width * height * 3` bytes), already rotated according to EXIF.
#[derive(Debug, Clone, Copy)]
pub struct RgbImage<'a> {
    pub width: u32,
    pub height: u32,
    pub data: &'a [u8],
}

impl RgbImage<'_> {
    pub(crate) fn validate(&self) -> Result<(), MlError> {
        let expected = self.width as usize * self.height as usize * 3;
        if self.width == 0 || self.height == 0 {
            return Err(MlError::InvalidImage(format!(
                "empty image {}x{}",
                self.width, self.height
            )));
        }
        if self.data.len() != expected {
            return Err(MlError::InvalidImage(format!(
                "{}x{} RGB needs {expected} bytes, got {}",
                self.width,
                self.height,
                self.data.len()
            )));
        }
        Ok(())
    }
}

/// Cosine similarity of two vectors; `0.0` when the lengths differ or either vector is all zeros.
///
/// For the L2-normalized embeddings this crate returns it equals the dot product, and Immich's
/// "distance" is `1.0 - cosine_similarity`.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    let (dot, norm_a, norm_b) = a
        .iter()
        .zip(b)
        .fold((0.0_f32, 0.0_f32, 0.0_f32), |(dot, na, nb), (&x, &y)| {
            (dot + x * y, na + x * x, nb + y * y)
        });
    let denominator = (norm_a * norm_b).sqrt();
    if denominator == 0.0 { 0.0 } else { dot / denominator }
}

/// Scales `vector` to unit length in place; leaves an all-zero vector untouched.
pub(crate) fn l2_normalize(vector: &mut [f32]) {
    let norm = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 0.0 {
        for value in vector.iter_mut() {
            *value /= norm;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_of_parallel_orthogonal_and_opposite_vectors() {
        assert!((cosine_similarity(&[1.0, 2.0], &[2.0, 4.0]) - 1.0).abs() < 1e-6);
        assert!(cosine_similarity(&[1.0, 0.0], &[0.0, 3.0]).abs() < 1e-6);
        assert!((cosine_similarity(&[1.0, 1.0], &[-1.0, -1.0]) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn cosine_of_degenerate_inputs_is_zero() {
        assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 1.0]), 0.0);
        assert_eq!(cosine_similarity(&[], &[]), 0.0);
    }

    #[test]
    fn l2_normalize_gives_unit_length() {
        let mut v = [3.0, 4.0];
        l2_normalize(&mut v);
        assert_eq!(v, [0.6, 0.8]);
        let mut zero = [0.0, 0.0];
        l2_normalize(&mut zero);
        assert_eq!(zero, [0.0, 0.0]);
    }

    #[test]
    fn models_can_be_shared_across_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Clip>();
        assert_send_sync::<FaceAnalyzer>();
        assert_send_sync::<ModelStore>();
    }

    #[test]
    fn rgb_image_validation() {
        let data = [0_u8; 12];
        RgbImage {
            width: 2,
            height: 2,
            data: &data,
        }
        .validate()
        .unwrap();
        assert!(
            RgbImage {
                width: 3,
                height: 2,
                data: &data
            }
            .validate()
            .is_err()
        );
        assert!(
            RgbImage {
                width: 0,
                height: 0,
                data: &[]
            }
            .validate()
            .is_err()
        );
    }
}
