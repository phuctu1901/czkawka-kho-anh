//! Face alignment: similarity transform from detected landmarks to the `ArcFace` template.

use crate::preprocess::Affine;

/// Side of the aligned face crop `ArcFace` expects.
pub(crate) const ALIGNED_SIZE: u32 = 112;

/// Canonical `ArcFace` landmark positions in a 112x112 crop: eyes, nose tip, mouth corners.
pub(crate) const ARCFACE_TEMPLATE: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

/// Least-squares similarity transform (rotation, uniform scale, translation) mapping `src` onto `dst`.
///
/// Same result as Umeyama's method used by insightface/Immich: in 2D the optimal scaled rotation has the closed
/// form `[[a, -b], [b, a]]`, which is never a reflection.
pub(crate) fn similarity_transform(src: &[[f32; 2]; 5], dst: &[[f32; 2]; 5]) -> Affine {
    let mean = |points: &[[f32; 2]; 5]| {
        let (sx, sy) = points.iter().fold((0.0, 0.0), |(sx, sy), [x, y]| (sx + x, sy + y));
        [sx / 5.0, sy / 5.0]
    };
    let ([smx, smy], [dmx, dmy]) = (mean(src), mean(dst));
    let (mut dot, mut cross, mut norm) = (0.0_f32, 0.0_f32, 0.0_f32);
    for ([sx, sy], [dx, dy]) in src.iter().zip(dst) {
        let (x, y, u, v) = (sx - smx, sy - smy, dx - dmx, dy - dmy);
        dot += x * u + y * v;
        cross += x * v - y * u;
        norm += x * x + y * y;
    }
    if norm == 0.0 {
        return [1.0, 0.0, dmx - smx, 0.0, 1.0, dmy - smy];
    }
    let (a, b) = (dot / norm, cross / norm);
    [a, -b, dmx - (a * smx - b * smy), b, a, dmy - (b * smx + a * smy)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(m: &Affine, [x, y]: [f32; 2]) -> [f32; 2] {
        [m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5]]
    }

    #[test]
    fn recovers_a_known_similarity() {
        // Rotate 30 degrees, scale 2.5, translate (100, -40).
        let (angle, scale) = (30.0_f32.to_radians(), 2.5_f32);
        let truth = [
            scale * angle.cos(),
            -scale * angle.sin(),
            100.0,
            scale * angle.sin(),
            scale * angle.cos(),
            -40.0,
        ];
        let src = ARCFACE_TEMPLATE;
        let dst = src.map(|p| apply(&truth, p));
        let found = similarity_transform(&src, &dst);
        assert!(
            found.iter().zip(truth).all(|(a, b)| (a - b).abs() < 1e-3),
            "{found:?} vs {truth:?}"
        );
    }

    #[test]
    fn template_maps_to_itself() {
        let m = similarity_transform(&ARCFACE_TEMPLATE, &ARCFACE_TEMPLATE);
        let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        assert!(m.iter().zip(identity).all(|(a, b)| (a - b).abs() < 1e-4), "{m:?}");
    }

    #[test]
    fn landmarks_land_near_template() {
        // A face twice the template size, shifted: the fitted transform must bring the landmarks back.
        let src = ARCFACE_TEMPLATE.map(|[x, y]| [x * 2.0 + 300.0, y * 2.0 + 120.0]);
        let m = similarity_transform(&src, &ARCFACE_TEMPLATE);
        for (point, target) in src.iter().zip(ARCFACE_TEMPLATE) {
            let [x, y] = apply(&m, *point);
            assert!((x - target[0]).abs() < 1e-3 && (y - target[1]).abs() < 1e-3);
        }
    }
}
