//! The Immich release this server imitates. `docs/PROTOCOL.md` explains how to bump it.

use serde_json::{Value, json};

/// Tag of github.com/immich-app/immich the wire protocol was traced from.
pub const IMMICH_TAG: &str = "v4.0.1";
/// `major, minor, patch` reported by `/api/server/version`; the phone app compares it with its own version.
pub const IMMICH_VERSION: (u32, u32, u32) = (4, 0, 1);
/// Highest `ServerFeatureLevel` this server honors: 4 is album pinning; 5 would promise resumable `/uploads`.
pub const FEATURE_LEVEL: u32 = 4;

/// Extensions the Immich server of [`IMMICH_TAG`] accepts as images, lowercase with the dot.
pub const IMAGE_EXTENSIONS: &[&str] = &[
    ".3fr", ".ari", ".arw", ".cap", ".cin", ".cr2", ".cr3", ".crw", ".dcr", ".dng", ".erf", ".fff", ".iiq", ".k25",
    ".kdc", ".mrw", ".nef", ".nrw", ".orf", ".ori", ".pef", ".psd", ".raf", ".raw", ".rw2", ".rwl", ".sr2", ".srf",
    ".srw", ".x3f", ".avif", ".bmp", ".gif", ".jfif", ".jpeg", ".jpg", ".png", ".webp", ".heic", ".heif", ".hif",
    ".insp", ".jp2", ".jpe", ".jxl", ".mpo", ".svg", ".tif", ".tiff",
];
/// Extensions accepted as videos.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    ".3gp", ".3gpp", ".avi", ".flv", ".insv", ".m2t", ".m2ts", ".m4v", ".mkv", ".mov", ".mp4", ".mpe", ".mpeg", ".mpg",
    ".mts", ".mxf", ".ts", ".vob", ".webm", ".wmv",
];
/// Sidecars are accepted on the wire and not stored.
pub const SIDECAR_EXTENSIONS: &[&str] = &[".xmp"];

pub(crate) fn version_json() -> Value {
    let (major, minor, patch) = IMMICH_VERSION;
    json!({ "major": major, "minor": minor, "patch": patch, "prerelease": null, "featureLevel": FEATURE_LEVEL })
}

pub(crate) fn version_text() -> String {
    let (major, minor, patch) = IMMICH_VERSION;
    format!("v{major}.{minor}.{patch}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_and_version_agree() {
        assert_eq!(version_text(), IMMICH_TAG);
        assert_eq!(version_json()["major"], 4);
    }
}
