//! Pinned model files: Hugging Face repo, revision, size and SHA-256 of every file the crate loads.

/// One file of a Hugging Face model repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ManifestEntry {
    pub repo: &'static str,
    pub revision: &'static str,
    pub path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// Multilingual `SigLIP` 2: best Vietnamese recall per byte among Immich's exports, no language token needed.
pub(crate) const CLIP_MODEL: &str = "ViT-B-16-SigLIP2__webli";
const CLIP_REVISION: &str = "5f3fc29104ebcf51e9d893af57604badd51a3ea6";
pub(crate) const FACE_MODEL: &str = "buffalo_l";
const FACE_REVISION: &str = "d09715916a0778919a770c343533641e250b8699";

pub(crate) const CLIP_CONFIG: &str = "config.json";
pub(crate) const CLIP_PREPROCESS: &str = "visual/preprocess_cfg.json";
pub(crate) const CLIP_VISUAL: &str = "visual/model.onnx";
pub(crate) const CLIP_TOKENIZER: &str = "textual/tokenizer.json";
pub(crate) const CLIP_TOKENIZER_CONFIG: &str = "textual/tokenizer_config.json";
pub(crate) const CLIP_TEXTUAL: &str = "textual/model.onnx";
pub(crate) const FACE_DETECTION: &str = "detection/model.onnx";
pub(crate) const FACE_RECOGNITION: &str = "recognition/model.onnx";

const fn clip(path: &'static str, size: u64, sha256: &'static str) -> ManifestEntry {
    ManifestEntry {
        repo: CLIP_MODEL,
        revision: CLIP_REVISION,
        path,
        size,
        sha256,
    }
}

const fn face(path: &'static str, size: u64, sha256: &'static str) -> ManifestEntry {
    ManifestEntry {
        repo: FACE_MODEL,
        revision: FACE_REVISION,
        path,
        size,
        sha256,
    }
}

pub(crate) const MANIFEST: [ManifestEntry; 8] = [
    clip(
        CLIP_CONFIG,
        547,
        "a33af509278a65855fd6b4fd8a17ed1b1e3482ff5d438c3fc43b07d4999e01b5",
    ),
    clip(
        CLIP_PREPROCESS,
        154,
        "d78a80d49dca4e62d17f802a685d67d821f7102844cb89f65a0bb1a5d0601f43",
    ),
    clip(
        CLIP_TOKENIZER_CONFIG,
        46386,
        "958146aa289a0a39e4fcb20087a78facb157d29c7ef017374ac3ccab0549aae4",
    ),
    clip(
        CLIP_TOKENIZER,
        34362885,
        "220c63d496e0c14e63eb656c91e0215e926202e4c74b1f089e09f1920d779b04",
    ),
    clip(
        CLIP_VISUAL,
        371674292,
        "fee10c729875dd203d94f396ac3d664e301d39c977ef6d92e7f467a2a716f0b0",
    ),
    clip(
        CLIP_TEXTUAL,
        1129435819,
        "fc9991b415d7d0fac7ed540e875fd08a647c8a1abba99f12542531b004c4b68f",
    ),
    face(
        FACE_DETECTION,
        16923827,
        "5838f7fe053675b1c7a08b633df49e7af5495cee0493c7dcf6697200b85b5b91",
    ),
    face(
        FACE_RECOGNITION,
        174383860,
        "4c06341c33c2ca1f86781dab0e829f88ad5b64be9fba56e56bc9ebdefc619e43",
    ),
];

impl ManifestEntry {
    pub fn url(&self) -> String {
        format!(
            "https://huggingface.co/immich-app/{}/resolve/{}/{}",
            self.repo, self.revision, self.path
        )
    }
}
