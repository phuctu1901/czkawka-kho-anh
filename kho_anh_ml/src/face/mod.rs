mod align;
mod detect;

use align::{ALIGNED_SIZE, ARCFACE_TEMPLATE, similarity_transform};
use detect::{Candidate, DETECTION_SIZE, decode, nms};

use crate::{
    Backend, ModelStore, RgbImage,
    error::MlError,
    l2_normalize,
    manifest::{FACE_DETECTION, FACE_MODEL, FACE_RECOGNITION},
    preprocess::{letterbox, to_chw, warp_affine},
    runtime::SharedSession,
};

/// Immich's default minimum detection score.
pub const DEFAULT_MIN_SCORE: f32 = 0.7;
/// Faces per recognition run; bounds memory for crowded photos.
const RECOGNITION_BATCH: usize = 16;

/// One detected face.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedFace {
    /// `[x1, y1, x2, y2]` in input image pixels, clamped to the image.
    pub bbox: [f32; 4],
    /// Detector confidence in `[min_score, 1]`.
    pub score: f32,
    /// Left eye, right eye, nose tip, left and right mouth corner, in input image pixels.
    pub landmarks: [[f32; 2]; 5],
    /// 512-d `ArcFace` embedding, L2-normalized.
    pub embedding: Vec<f32>,
}

/// Face detection (SCRFD 10G) + recognition (`ArcFace` R50) from Immich's `buffalo_l`.
#[derive(Debug)]
pub struct FaceAnalyzer {
    detector: SharedSession,
    recognizer: SharedSession,
    min_score: f32,
}

impl FaceAnalyzer {
    /// Loads both face models with the recommended backend ([`Backend::default`]).
    pub fn load(store: &ModelStore) -> Result<Self, MlError> {
        Self::load_with(store, Backend::default())
    }

    pub fn load_with(store: &ModelStore, backend: Backend) -> Result<Self, MlError> {
        let detector = SharedSession::load(
            &store.require(FACE_MODEL, FACE_DETECTION)?,
            backend,
            &store.coreml_cache_dir(FACE_MODEL, "detection"),
        )?;
        let recognizer = SharedSession::load(
            &store.require(FACE_MODEL, FACE_RECOGNITION)?,
            backend,
            &store.coreml_cache_dir(FACE_MODEL, "recognition"),
        )?;
        Ok(Self {
            detector,
            recognizer,
            min_score: DEFAULT_MIN_SCORE,
        })
    }

    /// Changes the minimum detection score (Immich's "min detection score", default 0.7).
    pub fn with_min_score(mut self, min_score: f32) -> Self {
        self.min_score = min_score;
        self
    }

    /// Detects every face and computes its embedding.
    pub fn analyze(&self, image: RgbImage<'_>) -> Result<Vec<DetectedFace>, MlError> {
        let candidates = self.detect(image)?;
        let mut faces = Vec::with_capacity(candidates.len());
        for chunk in candidates.chunks(RECOGNITION_BATCH) {
            let embeddings = self.embed(image, chunk)?;
            faces.extend(chunk.iter().zip(embeddings).map(|(candidate, embedding)| DetectedFace {
                bbox: clamp_box(candidate.bbox, image),
                score: candidate.score,
                landmarks: candidate.landmarks,
                embedding,
            }));
        }
        Ok(faces)
    }

    fn detect(&self, image: RgbImage<'_>) -> Result<Vec<Candidate>, MlError> {
        let (canvas, scale) = letterbox(image, DETECTION_SIZE)?;
        let mut tensor = Vec::with_capacity(canvas.len());
        to_chw(&canvas, 1.0, [127.5; 3], [128.0; 3], &mut tensor);
        let size = i64::from(DETECTION_SIZE);
        let heads = self.detector.run_all_f32(&[1, 3, size, size], &tensor)?;
        let candidates = decode(&heads, DETECTION_SIZE, self.min_score)
            .into_iter()
            .map(|candidate| Candidate {
                bbox: candidate.bbox.map(|v| v * scale),
                score: candidate.score,
                landmarks: candidate.landmarks.map(|[x, y]| [x * scale, y * scale]),
            });
        Ok(nms(candidates.collect()))
    }

    fn embed(&self, image: RgbImage<'_>, faces: &[Candidate]) -> Result<Vec<Vec<f32>>, MlError> {
        let side = ALIGNED_SIZE as usize;
        let mut tensor = Vec::with_capacity(faces.len() * 3 * side * side);
        for face in faces {
            let matrix = similarity_transform(&face.landmarks, &ARCFACE_TEMPLATE);
            let crop = warp_affine(image, &matrix, ALIGNED_SIZE);
            to_chw(&crop, 1.0, [127.5; 3], [127.5; 3], &mut tensor);
        }
        let shape = [faces.len() as i64, 3, side as i64, side as i64];
        let (out_shape, data) = self.recognizer.run_f32(&shape, &tensor)?;
        let dim = out_shape.last().copied().unwrap_or(0) as usize;
        if dim == 0 || data.len() != dim * faces.len() {
            return Err(MlError::Runtime(format!(
                "unexpected recognition output shape {out_shape:?}"
            )));
        }
        Ok(data
            .chunks_exact(dim)
            .map(|chunk| {
                let mut embedding = chunk.to_vec();
                l2_normalize(&mut embedding);
                embedding
            })
            .collect())
    }
}

fn clamp_box([x1, y1, x2, y2]: [f32; 4], image: RgbImage<'_>) -> [f32; 4] {
    let (width, height) = (image.width as f32, image.height as f32);
    [
        x1.clamp(0.0, width),
        y1.clamp(0.0, height),
        x2.clamp(0.0, width),
        y2.clamp(0.0, height),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_are_clamped_to_the_image() {
        let data = [0_u8; 10 * 20 * 3];
        let image = RgbImage {
            width: 10,
            height: 20,
            data: &data,
        };
        assert_eq!(clamp_box([-3.0, 5.0, 12.0, 25.0], image), [0.0, 5.0, 10.0, 20.0]);
    }
}
