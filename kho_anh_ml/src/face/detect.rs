//! SCRFD (insightface `det_10g`) output decoding and non-maximum suppression, as in Immich.

/// Input side of the detector, Immich's `FACE_DETECTION_SIZE`.
pub(crate) const DETECTION_SIZE: u32 = 640;
const STRIDES: [u32; 3] = [8, 16, 32];
const ANCHORS_PER_CELL: usize = 2;
/// `IoU` above which the lower-scored box is dropped.
const NMS_THRESHOLD: f32 = 0.4;

/// A face candidate in detector-input (letterboxed) coordinates.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Candidate {
    pub bbox: [f32; 4],
    pub score: f32,
    pub landmarks: [[f32; 2]; 5],
}

/// Decodes the nine detector heads: scores for strides 8/16/32, then box distances, then landmark offsets.
///
/// Each head is flat `[cells * 2, k]` with anchors laid out row-major, two anchors per cell.
pub(crate) fn decode(heads: &[Vec<f32>], size: u32, min_score: f32) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    for (level, &stride) in STRIDES.iter().enumerate() {
        let (Some(scores), Some(boxes), Some(points)) = (
            heads.get(level),
            heads.get(level + STRIDES.len()),
            heads.get(level + 2 * STRIDES.len()),
        ) else {
            continue;
        };
        let cells = (size / stride) as usize;
        let stride = stride as f32;
        let anchors = scores
            .iter()
            .zip(boxes.as_chunks::<4>().0)
            .zip(points.as_chunks::<10>().0);
        for (anchor, ((&score, distance), offsets)) in anchors.enumerate().take(cells * cells * ANCHORS_PER_CELL) {
            if score < min_score {
                continue;
            }
            let cell = anchor / ANCHORS_PER_CELL;
            let (cx, cy) = ((cell % cells) as f32 * stride, (cell / cells) as f32 * stride);
            let [left, top, right, bottom] = distance.map(|d| d * stride);
            let [x0, y0, x1, y1, x2, y2, x3, y3, x4, y4] = offsets.map(|o| o * stride);
            let landmarks = [[x0, y0], [x1, y1], [x2, y2], [x3, y3], [x4, y4]].map(|[dx, dy]| [cx + dx, cy + dy]);
            candidates.push(Candidate {
                bbox: [cx - left, cy - top, cx + right, cy + bottom],
                score,
                landmarks,
            });
        }
    }
    candidates
}

/// Greedy NMS keeping the highest scores; boxes are `[x1, y1, x2, y2]`, `IoU` as in `OpenCV`'s `NMSBoxes`.
pub(crate) fn nms(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Candidate> = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if kept
            .iter()
            .all(|other| iou(&candidate.bbox, &other.bbox) <= NMS_THRESHOLD)
        {
            kept.push(candidate);
        }
    }
    kept
}

fn iou(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let width = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
    let height = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let intersection = width * height;
    let area = |r: &[f32; 4]| (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0);
    let union = area(a) + area(b) - intersection;
    if union <= 0.0 { 0.0 } else { intersection / union }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(bbox: [f32; 4], score: f32) -> Candidate {
        Candidate {
            bbox,
            score,
            landmarks: [[0.0; 2]; 5],
        }
    }

    #[test]
    fn iou_of_known_boxes() {
        assert_eq!(iou(&[0.0, 0.0, 10.0, 10.0], &[0.0, 0.0, 10.0, 10.0]), 1.0);
        assert_eq!(iou(&[0.0, 0.0, 10.0, 10.0], &[20.0, 20.0, 30.0, 30.0]), 0.0);
        assert!((iou(&[0.0, 0.0, 10.0, 10.0], &[5.0, 0.0, 15.0, 10.0]) - 1.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn nms_drops_overlaps_and_keeps_order() {
        let kept = nms(vec![
            candidate([0.0, 0.0, 10.0, 10.0], 0.8),
            candidate([1.0, 1.0, 11.0, 11.0], 0.9),
            candidate([50.0, 50.0, 60.0, 60.0], 0.75),
            candidate([5.0, 0.0, 15.0, 10.0], 0.85),
        ]);
        let scores: Vec<f32> = kept.iter().map(|c| c.score).collect();
        // 0.8 overlaps 0.9 (IoU 0.68); 0.85 overlaps 0.9 by 0.29 only, so it stays.
        assert_eq!(scores, [0.9, 0.85, 0.75]);
    }

    #[test]
    fn decode_places_anchor_and_scales_by_stride() {
        let size = 64;
        let mut heads: Vec<Vec<f32>> = Vec::new();
        for stride in STRIDES {
            let anchors = (size / stride) as usize * (size / stride) as usize * ANCHORS_PER_CELL;
            heads.push(vec![0.0; anchors]);
        }
        for stride in STRIDES {
            heads.push(vec![
                1.0;
                (size / stride) as usize
                    * (size / stride) as usize
                    * ANCHORS_PER_CELL
                    * 4
            ]);
        }
        for stride in STRIDES {
            heads.push(vec![
                0.5;
                (size / stride) as usize
                    * (size / stride) as usize
                    * ANCHORS_PER_CELL
                    * 10
            ]);
        }
        // Stride 16 level: 4x4 cells; second anchor of cell (x=2, y=1) is anchor index (1 * 4 + 2) * 2 + 1 = 13.
        heads[1][13] = 0.95;
        let found = decode(&heads, size, 0.7);
        assert_eq!(found.len(), 1);
        let face = &found[0];
        assert_eq!(face.score, 0.95);
        assert_eq!(face.bbox, [32.0 - 16.0, 16.0 - 16.0, 32.0 + 16.0, 16.0 + 16.0]);
        assert_eq!(face.landmarks[0], [32.0 + 8.0, 16.0 + 8.0]);
    }
}
