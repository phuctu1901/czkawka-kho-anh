//! On-device AI state: model files, lazily loaded models, job progress and the in-memory search index.
//! The work itself (analysis job, smart search) lives in `job.rs` and `search.rs` as `Library` methods.

mod job;
mod search;
#[cfg(test)]
mod tests;

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use kho_anh_ml::{Backend, Clip, FaceAnalyzer, ModelStore};

use crate::{
    db::Db,
    error::{KhoError, KhoResult},
    model::MlStatus,
};

/// The CLIP model `kho_anh_ml` pins; checked against `Clip::model_name` when the model loads.
pub const CLIP_MODEL: &str = "ViT-B-16-SigLIP2__webli";
const STATUS_INTERVAL: Duration = Duration::from_millis(300);

pub type MlListener = Box<dyn Fn(&MlStatus) + Send + Sync>;

#[derive(Default)]
struct Download {
    active: bool,
    done: u64,
    total: u64,
}

/// Every CLIP embedding of one model, flattened, for brute-force cosine ranking.
pub struct EmbeddingIndex {
    pub ids: Vec<i64>,
    pub vectors: Vec<f32>,
    pub dim: usize,
}

pub struct MlEngine {
    store: ModelStore,
    /// Preferred backend for large runs; small runs use the CPU (see `job.rs`).
    backend: Backend,
    clip: Mutex<Option<(Backend, Arc<Clip>)>>,
    faces: Mutex<Option<(Backend, Arc<FaceAnalyzer>)>>,
    running: AtomicBool,
    /// A start was asked for while a job was running; it runs once more for what became pending meanwhile.
    rerun: AtomicBool,
    /// Image models are loading; the first `CoreML` load compiles them for minutes.
    preparing: AtomicBool,
    stop: AtomicBool,
    download: Mutex<Download>,
    last_sent: Mutex<Option<Instant>>,
    listener: Mutex<Option<MlListener>>,
    index: RwLock<Option<Arc<EmbeddingIndex>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl From<kho_anh_ml::MlError> for KhoError {
    fn from(error: kho_anh_ml::MlError) -> Self {
        Self::Message(format!("Lỗi AI: {error}"))
    }
}

impl MlEngine {
    pub fn new(models_dir: PathBuf, backend: Backend) -> Self {
        Self {
            store: ModelStore::new(models_dir),
            backend,
            clip: Mutex::new(None),
            faces: Mutex::new(None),
            running: AtomicBool::new(false),
            rerun: AtomicBool::new(false),
            preparing: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            download: Mutex::new(Download::default()),
            last_sent: Mutex::new(None),
            listener: Mutex::new(None),
            index: RwLock::new(None),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub fn models_ready(&self) -> bool {
        self.store.missing_files().is_empty()
    }

    pub fn set_listener(&self, listener: MlListener) {
        *lock(&self.listener) = Some(listener);
    }

    /// Asks a running job (download or analysis) to stop at its next checkpoint.
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub fn status(&self, db: &Db) -> KhoResult<MlStatus> {
        let download = lock(&self.download);
        let counts = db.ml_counts(CLIP_MODEL)?;
        Ok(MlStatus {
            models_ready: !download.active && self.models_ready(),
            downloading: download.active,
            downloaded_bytes: download.done,
            total_bytes: if download.active {
                download.total
            } else {
                ModelStore::total_size()
            },
            running: self.running.load(Ordering::Acquire),
            preparing: self.preparing.load(Ordering::Acquire),
            ..counts
        })
    }

    /// Sends the status to the listener; unless `force`, at most every 300 ms.
    fn notify(&self, db: &Db, force: bool) {
        {
            let mut last = lock(&self.last_sent);
            if !force && last.is_some_and(|at| at.elapsed() < STATUS_INTERVAL) {
                return;
            }
            *last = Some(Instant::now());
        }
        let listener = lock(&self.listener);
        if let Some(listener) = listener.as_ref() {
            match self.status(db) {
                Ok(status) => listener(&status),
                Err(e) => log::warn!("Cannot read AI status: {e}"),
            }
        }
    }

    /// The CLIP model for search: whichever is loaded, else a new one (its image side is never used by search).
    fn search_clip(&self) -> KhoResult<Arc<Clip>> {
        if let Some((_, clip)) = lock(&self.clip).as_ref() {
            return Ok(Arc::clone(clip));
        }
        self.clip(Backend::Cpu)
    }

    /// The CLIP model with its image side on `backend`; the text side always loads (about 3 s).
    fn clip(&self, backend: Backend) -> KhoResult<Arc<Clip>> {
        let mut slot = lock(&self.clip);
        if let Some((loaded, clip)) = slot.as_ref()
            && *loaded == backend
        {
            return Ok(Arc::clone(clip));
        }
        *slot = None;
        let started = Instant::now();
        let clip = Arc::new(Clip::load_with(&self.store, backend)?);
        if clip.model_name() != CLIP_MODEL {
            log::warn!("CLIP model is {}, the app expects {CLIP_MODEL}", clip.model_name());
        }
        log::info!("CLIP text model loaded in {:?}", started.elapsed());
        *slot = Some((backend, Arc::clone(&clip)));
        Ok(clip)
    }

    fn face_analyzer(&self, backend: Backend) -> KhoResult<Arc<FaceAnalyzer>> {
        let mut slot = lock(&self.faces);
        if let Some((loaded, analyzer)) = slot.as_ref()
            && *loaded == backend
        {
            return Ok(Arc::clone(analyzer));
        }
        *slot = None;
        let analyzer = Arc::new(FaceAnalyzer::load_with(&self.store, backend)?);
        *slot = Some((backend, Arc::clone(&analyzer)));
        Ok(analyzer)
    }

    /// Frees the models after a job (about 1.7 GB); the next search reloads the text model.
    fn release_models(&self) {
        *lock(&self.clip) = None;
        *lock(&self.faces) = None;
    }

    /// Drops the in-memory search index; the next search reloads it from the database.
    pub fn forget_embeddings(&self) {
        *self.index.write().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn embedding_index(&self, db: &Db) -> KhoResult<Arc<EmbeddingIndex>> {
        if let Some(index) = self.index.read().unwrap_or_else(PoisonError::into_inner).as_ref() {
            return Ok(Arc::clone(index));
        }
        let (ids, vectors) = db.clip_vectors(CLIP_MODEL)?;
        let dim = if ids.is_empty() { 0 } else { vectors.len() / ids.len() };
        let index = Arc::new(EmbeddingIndex { ids, vectors, dim });
        *self.index.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&index));
        Ok(index)
    }
}

/// The `count` best `(asset id, score)` pairs, best first.
pub fn top_k(mut ranked: Vec<(i64, f32)>, count: usize) -> Vec<(i64, f32)> {
    let by_score = |a: &(i64, f32), b: &(i64, f32)| b.1.total_cmp(&a.1);
    if count < ranked.len() {
        ranked.select_nth_unstable_by(count, by_score);
        ranked.truncate(count);
    }
    ranked.sort_unstable_by(by_score);
    ranked
}
