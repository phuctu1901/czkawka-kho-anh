use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

use fast_image_resize::FilterType;
use rayon::prelude::*;
use serde::Deserialize;
use tokenizers::{EncodeOptions, PaddingParams, Tokenizer, TruncationParams};

use crate::{
    Backend, ModelStore, RgbImage,
    error::MlError,
    l2_normalize,
    manifest::{
        CLIP_CONFIG, CLIP_MODEL, CLIP_PREPROCESS, CLIP_TEXTUAL, CLIP_TOKENIZER, CLIP_TOKENIZER_CONFIG, CLIP_VISUAL,
    },
    preprocess::{resize, to_chw},
    runtime::SharedSession,
};

/// `open_clip`'s default text context when the config does not set one.
const DEFAULT_CONTEXT_LENGTH: usize = 77;

/// `visual/preprocess_cfg.json` as written by Immich's `open_clip` export.
#[derive(Debug, Deserialize)]
struct PreprocessConfig {
    size: SizeValue,
    mean: [f32; 3],
    std: [f32; 3],
    interpolation: String,
    #[serde(default = "default_resize_mode")]
    resize_mode: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum SizeValue {
    Square(u32),
    Pair([u32; 2]),
}

fn default_resize_mode() -> String {
    "shortest".to_string()
}

#[derive(Debug, Deserialize)]
struct ModelConfig {
    embed_dim: usize,
    text_cfg: TextConfig,
}

#[derive(Debug, Deserialize)]
struct TextConfig {
    context_length: Option<usize>,
    tokenizer_kwargs: Option<TokenizerKwargs>,
}

#[derive(Debug, Deserialize)]
struct TokenizerKwargs {
    clean: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenizerConfig {
    pad_token: String,
}

/// Multilingual CLIP (`SigLIP` 2) for smart search: images and queries share one embedding space.
///
/// The text model always runs on CPU (fast to load, a query takes tens of milliseconds). The image model is loaded
/// on first use with the chosen [`Backend`]; with `CoreML` that first load compiles the model and can take minutes on
/// a busy machine, so search is available right after [`Clip::load`] while indexing pays the image model load.
pub struct Clip {
    visual: OnceLock<SharedSession>,
    visual_init: Mutex<()>,
    visual_path: PathBuf,
    visual_cache: PathBuf,
    backend: Backend,
    textual: SharedSession,
    text: TextTokenizer,
    image_size: u32,
    filter: FilterType,
    mean: [f32; 3],
    std: [f32; 3],
    dim: usize,
}

impl std::fmt::Debug for Clip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Clip")
            .field("model", &CLIP_MODEL)
            .field("image_size", &self.image_size)
            .finish_non_exhaustive()
    }
}

impl Clip {
    /// Loads the tokenizer and text model; the image model follows on first use with [`Backend::default`].
    pub fn load(store: &ModelStore) -> Result<Self, MlError> {
        Self::load_with(store, Backend::default())
    }

    /// Like [`Clip::load`], running the image model on `backend`.
    pub fn load_with(store: &ModelStore, backend: Backend) -> Result<Self, MlError> {
        let model_config: ModelConfig = read_json(&store.require(CLIP_MODEL, CLIP_CONFIG)?)?;
        let preprocess_path = store.require(CLIP_MODEL, CLIP_PREPROCESS)?;
        let preprocess: PreprocessConfig = read_json(&preprocess_path)?;
        let image_size = check_preprocess(&preprocess, &preprocess_path)?;
        let filter = filter_for(&preprocess.interpolation, &preprocess_path)?;

        let text = TextTokenizer::load(store, &model_config.text_cfg)?;

        // CoreML loads the 1.1 GB text model for minutes and saves only ~25 ms per query.
        let textual = SharedSession::load(
            &store.require(CLIP_MODEL, CLIP_TEXTUAL)?,
            Backend::Cpu,
            &store.coreml_cache_dir(CLIP_MODEL, "textual"),
        )?;
        Ok(Self {
            visual: OnceLock::new(),
            visual_init: Mutex::new(()),
            visual_path: store.require(CLIP_MODEL, CLIP_VISUAL)?,
            visual_cache: store.coreml_cache_dir(CLIP_MODEL, "visual"),
            backend,
            textual,
            text,
            image_size,
            filter,
            mean: preprocess.mean,
            std: preprocess.std,
            dim: model_config.embed_dim,
        })
    }

    /// L2-normalized embedding of one image.
    pub fn embed_image(&self, image: RgbImage<'_>) -> Result<Vec<f32>, MlError> {
        let tensor = self.image_tensor(image)?;
        self.run_visual(&tensor)
    }

    /// L2-normalized embeddings of several images, in input order.
    ///
    /// Immich's export has a fixed batch size of 1, so the model runs once per image; preprocessing of all images
    /// runs in parallel first.
    pub fn embed_images(&self, images: &[RgbImage<'_>]) -> Result<Vec<Vec<f32>>, MlError> {
        let tensors: Vec<Vec<f32>> = images
            .par_iter()
            .map(|&image| self.image_tensor(image))
            .collect::<Result<_, _>>()?;
        tensors.iter().map(|tensor| self.run_visual(tensor)).collect()
    }

    /// L2-normalized embedding of a search query in any language the model knows (Vietnamese, English, ...).
    pub fn embed_text(&self, query: &str) -> Result<Vec<f32>, MlError> {
        let ids = self.text.ids(query)?;
        let mut embedding = self.textual.run_i32(&[1, ids.len() as i64], &ids)?;
        l2_normalize(&mut embedding);
        Ok(embedding)
    }

    /// Embedding length (768).
    pub fn dim(&self) -> usize {
        self.dim
    }

    /// Model identifier; store it next to the embeddings and re-embed when it changes.
    #[expect(
        clippy::unused_self,
        reason = "per-instance so the API survives supporting several models"
    )]
    pub fn model_name(&self) -> &str {
        CLIP_MODEL
    }

    fn image_tensor(&self, image: RgbImage<'_>) -> Result<Vec<f32>, MlError> {
        let pixels = resize(image, self.image_size, self.image_size, self.filter)?;
        let mut tensor = Vec::with_capacity(pixels.len());
        to_chw(&pixels, 1.0 / 255.0, self.mean, self.std, &mut tensor);
        Ok(tensor)
    }

    /// Loads the image model now instead of on the first [`Clip::embed_image`]; cheap once loaded.
    pub fn load_image_model(&self) -> Result<(), MlError> {
        self.visual_session().map(drop)
    }

    fn visual_session(&self) -> Result<&SharedSession, MlError> {
        if let Some(session) = self.visual.get() {
            return Ok(session);
        }
        let _guard = self
            .visual_init
            .lock()
            .map_err(|_| MlError::Runtime("image model load panicked".to_string()))?;
        if let Some(session) = self.visual.get() {
            return Ok(session);
        }
        let session = SharedSession::load(&self.visual_path, self.backend, &self.visual_cache)?;
        Ok(self.visual.get_or_init(|| session))
    }

    fn run_visual(&self, tensor: &[f32]) -> Result<Vec<f32>, MlError> {
        let size = i64::from(self.image_size);
        let (_, mut embedding) = self.visual_session()?.run_f32(&[1, 3, size, size], tensor)?;
        l2_normalize(&mut embedding);
        Ok(embedding)
    }
}

/// Tokenization exactly as Immich's `open_clip` text encoder: cleaned text, fixed-length padding and truncation.
struct TextTokenizer {
    tokenizer: Tokenizer,
    options: EncodeOptions,
    canonicalize: bool,
}

impl TextTokenizer {
    fn load(store: &ModelStore, text_config: &TextConfig) -> Result<Self, MlError> {
        let tokenizer_config: TokenizerConfig = read_json(&store.require(CLIP_MODEL, CLIP_TOKENIZER_CONFIG)?)?;
        let tokenizer = tokenizers::from_file(store.require(CLIP_MODEL, CLIP_TOKENIZER)?)
            .map_err(|e| MlError::Tokenizer(e.to_string()))?;
        let pad_id = tokenizer.token_to_id(&tokenizer_config.pad_token).ok_or_else(|| {
            MlError::Tokenizer(format!("pad token {:?} not in vocabulary", tokenizer_config.pad_token))
        })?;
        let context_length = text_config.context_length.unwrap_or(DEFAULT_CONTEXT_LENGTH);
        let options = EncodeOptions::default()
            .with_padding(
                PaddingParams::fixed(context_length)
                    .with_pad_id(pad_id)
                    .with_pad_token(tokenizer_config.pad_token),
            )
            .with_truncation(TruncationParams::new(context_length));
        let canonicalize = text_config
            .tokenizer_kwargs
            .as_ref()
            .and_then(|kwargs| kwargs.clean.as_deref())
            .is_some_and(|clean| clean == "canonicalize");
        Ok(Self {
            tokenizer,
            options,
            canonicalize,
        })
    }

    fn ids(&self, query: &str) -> Result<Vec<i32>, MlError> {
        let text = clean_text(query, self.canonicalize);
        let encodings = self
            .tokenizer
            .encode(text.as_str(), &self.options)
            .wait()
            .map_err(|e| MlError::Tokenizer(e.to_string()))?;
        let encoding = encodings
            .first()
            .ok_or_else(|| MlError::Tokenizer("no encoding produced".to_string()))?;
        Ok(encoding.ids().iter().map(|&id| id as i32).collect())
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, MlError> {
    let bytes = std::fs::read(path).map_err(|e| MlError::io(path, e))?;
    serde_json::from_slice(&bytes).map_err(|e| MlError::Config {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

/// Only `squash` is implemented: it is what every Immich `SigLIP` export uses.
fn check_preprocess(config: &PreprocessConfig, path: &Path) -> Result<u32, MlError> {
    let size = match config.size {
        SizeValue::Square(size) => size,
        SizeValue::Pair([height, width]) if height == width => height,
        SizeValue::Pair(_) => 0,
    };
    if size == 0 || config.resize_mode != "squash" {
        return Err(MlError::Config {
            path: path.to_path_buf(),
            message: format!(
                "unsupported size {:?} / resize_mode {:?}",
                config.size, config.resize_mode
            ),
        });
    }
    Ok(size)
}

fn filter_for(interpolation: &str, path: &Path) -> Result<FilterType, MlError> {
    match interpolation {
        // Pillow's bicubic kernel uses a = -0.5, i.e. Catmull-Rom.
        "bicubic" => Ok(FilterType::CatmullRom),
        "bilinear" => Ok(FilterType::Bilinear),
        other => Err(MlError::Config {
            path: path.to_path_buf(),
            message: format!("unsupported interpolation {other:?}"),
        }),
    }
}

/// Immich's `clean_text`: collapse whitespace; with `canonicalize`, drop ASCII punctuation and lowercase.
fn clean_text(text: &str, canonicalize: bool) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if canonicalize {
        collapsed
            .chars()
            .filter(|c| !c.is_ascii_punctuation())
            .collect::<String>()
            .to_lowercase()
    } else {
        collapsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_text_matches_immich() {
        assert_eq!(clean_text("  Bãi   BIỂN,\tĐà Nẵng! ", true), "bãi biển đà nẵng");
        assert_eq!(clean_text("A  cat.", false), "A cat.");
        assert_eq!(clean_text("con-mèo's", true), "conmèos");
    }

    #[test]
    fn preprocess_config_parses_immich_format() {
        let json = r#"{"size": [224, 224], "mode": "RGB", "mean": [0.5, 0.5, 0.5], "std": [0.5, 0.5, 0.5],
            "interpolation": "bicubic", "resize_mode": "squash", "fill_color": 0}"#;
        let config: PreprocessConfig = serde_json::from_str(json).unwrap();
        assert_eq!(check_preprocess(&config, Path::new("x")).unwrap(), 224);
        assert_eq!(
            filter_for(&config.interpolation, Path::new("x")).unwrap(),
            FilterType::CatmullRom
        );
        let shortest: PreprocessConfig =
            serde_json::from_str(r#"{"size": 224, "mean": [0,0,0], "std": [1,1,1], "interpolation": "bicubic"}"#)
                .unwrap();
        check_preprocess(&shortest, Path::new("x")).unwrap_err();
    }

    /// Token ids produced by Python `tokenizers` 0.22 with Immich's padding and truncation settings.
    #[cfg_attr(not(kho_anh_ml_models), ignore = "set KHO_ANH_ML_MODELS to the model directory")]
    #[test]
    fn token_ids_match_python_tokenizers() {
        let store = ModelStore::new(std::env::var("KHO_ANH_ML_MODELS").unwrap_or_default());
        let model_config: ModelConfig = read_json(&store.require(CLIP_MODEL, CLIP_CONFIG).unwrap()).unwrap();
        let text = TextTokenizer::load(&store, &model_config.text_cfg).unwrap();
        let ids = text.ids("Bãi  biển!").unwrap();
        assert_eq!(ids.len(), 64);
        assert_eq!(ids[..5], [235268, 70589, 69098, 1, 0]);
        assert_eq!(
            text.ids("đám cưới ở đà nẵng").unwrap()[..7],
            [235470, 9159, 98187, 16593, 105213, 176246, 1]
        );
        let long = text.ids(&["mèo"; 100].join(" ")).unwrap();
        assert_eq!(long.len(), 64);
        assert_eq!(long[61..], [120060, 120060, 1]);
    }
}
