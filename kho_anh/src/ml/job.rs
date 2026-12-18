//! The AI job: download missing models, embed and detect faces in every new asset, then group faces into people.

use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use imagia::Image;
use kho_anh_ml::{
    Backend, Clip, DEFAULT_MAX_DISTANCE, DEFAULT_MIN_FACES, DetectedFace, FaceAnalyzer, RgbImage, cluster_faces,
};
use rayon::prelude::*;

use super::lock;
use crate::{
    db::{FaceRecord, MlJob, MlResult, ThumbState},
    error::KhoResult,
    library::Library,
    media::{self, RenderError},
    model::AssetKind,
};

/// Long side of the picture handed to the models; enough for CLIP (224 px) and for faces in group photos.
const ANALYSIS_LONG_SIDE: u32 = 1440;
/// Assets decoded together: bounds memory (about 4.5 MB per decoded picture, two batches alive) and keeps the
/// models busy.
const BATCH: usize = 16;
/// Below this many pending assets the CPU finishes before `CoreML` has even loaded its image model (about 50 s
/// per app start, minutes the first time); both give the same embeddings.
const COREML_MIN_ASSETS: usize = 500;
/// Faces are grouped while the job runs so people appear progressively, at most this often...
const CLUSTER_INTERVAL: Duration = Duration::from_secs(10);
/// ...and spending at most a quarter of the time on it (clustering is quadratic in the unassigned faces).
const CLUSTER_TIME_SHARE: u32 = 3;

/// A decoded picture ready for the models.
struct Decoded<'a> {
    job: &'a MlJob,
    image: Image,
    /// Upright width of the full-size picture, to scale face boxes back; 0 when unknown.
    full_width: u32,
}

impl Decoded<'_> {
    fn view(&self) -> Option<RgbImage<'_>> {
        Some(RgbImage {
            width: self.image.width(),
            height: self.image.height(),
            data: self.image.as_u8()?,
        })
    }
}

impl Library {
    /// Starts the AI job in the background. A running job took its work list when it started, so a start asked
    /// for meanwhile (new pictures were indexed) makes it run once more when it finishes.
    pub fn start_ml(self: &Arc<Self>) {
        if self.ml.running.swap(true, Ordering::AcqRel) {
            self.ml.rerun.store(true, Ordering::Release);
            return;
        }
        // The job reads files by the paths the index has now; it starts again after the next scan.
        if self.cleanup.organizing() {
            self.ml.running.store(false, Ordering::Release);
            log::info!("AI job not started: the library is being organized");
            return;
        }
        self.ml.stop.store(false, Ordering::Release);
        self.ml.notify(&self.db, true);
        let library = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("kho-ml".to_string()).spawn(move || {
            let _activity = crate::activity::Activity::begin("Analysing photos on this Mac");
            if let Err(e) = library.run_ml() {
                log::error!("AI job failed: {e}");
            }
            library.ml.release_models();
            library.ml.running.store(false, Ordering::Release);
            library.ml.notify(&library.db, true);
            if library.ml.rerun.swap(false, Ordering::AcqRel) && !library.ml.stopping() {
                library.start_ml();
            }
        });
        if let Err(e) = spawned {
            log::error!("Cannot start the AI thread: {e}");
            self.ml.running.store(false, Ordering::Release);
        }
    }

    /// The whole AI job on the calling thread.
    ///
    /// Models load and run on this thread, not on the utility-priority pool: `CoreML` compiles and runs many
    /// times slower at utility `QoS`. Only decoding uses the background pool.
    pub fn run_ml(&self) -> KhoResult<()> {
        self.download_models()?;
        if self.ml.stopping() {
            return Ok(());
        }
        let model = super::CLIP_MODEL;
        let jobs = self.db.ml_pending(model)?;
        if jobs.is_empty() {
            return self.cluster_faces();
        }
        // `KHO_ANH_ML_BACKEND=cpu|coreml` forces one backend, for measurements.
        let backend = match std::env::var("KHO_ANH_ML_BACKEND").as_deref() {
            Ok("cpu") => Backend::Cpu,
            Ok("coreml") => Backend::CoreMl,
            _ if jobs.len() >= COREML_MIN_ASSETS => self.ml.backend,
            _ => Backend::Cpu,
        };
        let (clip, faces) = self.load_models(backend)?;
        let started = Instant::now();
        log::info!("AI: {} assets to analyse on {backend:?}", jobs.len());
        let mut last_cluster = Instant::now();
        let mut cluster_cost = Duration::ZERO;
        // The next batch decodes while the models run on the current one; at most two batches are in memory.
        let mut chunks = jobs.chunks(BATCH);
        let mut current = chunks.next().map(|chunk| self.decode_batch(chunk));
        while let Some(ready) = current.take() {
            if self.ml.stopping() {
                log::info!("AI job stopped");
                return Ok(());
            }
            let next_chunk = chunks.next();
            let (next, results) = std::thread::scope(|scope| {
                let decoding = next_chunk.map(|chunk| scope.spawn(|| self.decode_batch(chunk)));
                let results = infer(&ready, &clip, &faces);
                let next = decoding.map(|handle| {
                    handle.join().unwrap_or_else(|_| {
                        log::error!("Decoding a batch for the AI panicked");
                        Vec::new()
                    })
                });
                (next, results)
            });
            drop(ready);
            self.db.store_ml_results(model, &results)?;
            self.ml.forget_embeddings();
            if last_cluster.elapsed() >= CLUSTER_INTERVAL.max(cluster_cost * CLUSTER_TIME_SHARE) {
                let clustering = Instant::now();
                self.cluster_faces()?;
                cluster_cost = clustering.elapsed();
                last_cluster = Instant::now();
            }
            self.ml.notify(&self.db, false);
            current = next;
        }
        let seconds = started.elapsed().as_secs_f64();
        log::info!(
            "AI analysed {} assets in {seconds:.1} s ({:.2} assets/s)",
            jobs.len(),
            jobs.len() as f64 / seconds
        );
        self.cluster_faces()
    }

    /// Loads both image models now, reporting `preparing` while `CoreML` compiles them.
    fn load_models(&self, backend: Backend) -> KhoResult<(Arc<Clip>, Arc<kho_anh_ml::FaceAnalyzer>)> {
        self.ml.preparing.store(true, Ordering::Release);
        self.ml.notify(&self.db, true);
        let started = Instant::now();
        let loaded = (|| {
            let clip = self.ml.clip(backend)?;
            clip.load_image_model()?;
            let faces = self.ml.face_analyzer(backend)?;
            Ok((clip, faces))
        })();
        self.ml.preparing.store(false, Ordering::Release);
        self.ml.notify(&self.db, true);
        log::info!("AI image models ready on {backend:?} in {:?}", started.elapsed());
        loaded
    }

    fn download_models(&self) -> KhoResult<()> {
        if self.ml.models_ready() {
            return Ok(());
        }
        *lock(&self.ml.download) = super::Download {
            active: true,
            done: 0,
            total: 0,
        };
        self.ml.notify(&self.db, true);
        let progress = |done: u64, total: u64| {
            {
                let mut download = lock(&self.ml.download);
                download.done = done;
                download.total = total;
            }
            self.ml.notify(&self.db, false);
        };
        let result = self.ml.store.download(&progress, &self.ml.stop);
        lock(&self.ml.download).active = false;
        match result {
            Err(kho_anh_ml::MlError::Cancelled) => Ok(()),
            other => Ok(other?),
        }
    }

    /// Decodes a batch in parallel on the low-priority pool; files that cannot be decoded are marked like a
    /// failed thumbnail so they are not tried again.
    fn decode_batch<'a>(&self, chunk: &'a [MlJob]) -> Vec<Decoded<'a>> {
        let decoded: Vec<(&MlJob, Result<(Image, Option<(u32, u32)>), RenderError>)> = self.background.install(|| {
            chunk
                .par_iter()
                .map(|job| {
                    self.priority.yield_to_interactive();
                    (job, media::decode_rgb(&job.file, ANALYSIS_LONG_SIDE))
                })
                .collect()
        });
        let mut ready = Vec::with_capacity(decoded.len());
        for (job, image) in decoded {
            match image {
                Ok((image, source_size)) => {
                    let full_width = source_size.map_or(job.file.width, |(width, _)| width);
                    ready.push(Decoded { job, image, full_width });
                }
                Err(RenderError::Undecodable) => {
                    let broken = job.file.kind == AssetKind::Image;
                    if let Err(e) = self.db.set_thumb_state(job.file.id, ThumbState::Failed, broken, None) {
                        log::warn!("Cannot mark {} as unreadable: {e}", job.file.path);
                    }
                }
                Err(RenderError::Missing) => log::debug!("AI skips {} (file not reachable now)", job.file.path),
            }
        }
        ready
    }

    /// Groups faces nobody owns yet: near an existing person they join it, dense groups become new people, the rest
    /// waits for the next run.
    pub fn cluster_faces(&self) -> KhoResult<()> {
        let unassigned = self.db.unassigned_faces()?;
        if unassigned.is_empty() {
            return Ok(());
        }
        let started = Instant::now();
        let people = self.db.people_centroids()?;
        let (scores, embeddings): (Vec<(i64, f32)>, Vec<Vec<f32>>) = unassigned
            .into_iter()
            .map(|(id, score, embedding)| ((id, score), embedding))
            .unzip();
        let assignments = self
            .background
            .install(|| cluster_faces(&embeddings, &people, DEFAULT_MAX_DISTANCE, DEFAULT_MIN_FACES));
        let created = self.db.apply_face_assignments(&scores, &assignments)?;
        log::info!(
            "Clustered {} faces in {:?}: {created} new people",
            scores.len(),
            started.elapsed()
        );
        self.ml.notify(&self.db, true);
        Ok(())
    }
}

/// Runs CLIP and face detection on a decoded batch.
fn infer(ready: &[Decoded<'_>], clip: &Clip, faces: &FaceAnalyzer) -> Vec<MlResult> {
    // The two models have their own sessions, so CLIP and face detection overlap.
    let (embeddings, detected): (_, Vec<Option<Vec<FaceRecord>>>) = rayon::join(
        || embed(clip, ready),
        || ready.par_iter().map(|decoded| detect(faces, decoded)).collect(),
    );
    ready
        .iter()
        .zip(embeddings)
        .zip(detected)
        .map(|((decoded, clip), faces)| MlResult {
            asset_id: decoded.job.file.id,
            clip,
            faces,
        })
        .collect()
}

/// CLIP embeddings for the pictures that need one, in order (`None` for the others or on failure).
fn embed(clip: &Clip, ready: &[Decoded<'_>]) -> Vec<Option<Vec<f32>>> {
    let wanted: Vec<(usize, RgbImage<'_>)> = ready
        .iter()
        .enumerate()
        .filter(|(_, decoded)| decoded.job.needs_clip)
        .filter_map(|(i, decoded)| Some((i, decoded.view()?)))
        .collect();
    let mut out = vec![None; ready.len()];
    if wanted.is_empty() {
        return out;
    }
    let views: Vec<RgbImage<'_>> = wanted.iter().map(|(_, view)| *view).collect();
    match clip.embed_images(&views) {
        Ok(embeddings) => {
            for ((i, _), embedding) in wanted.iter().zip(embeddings) {
                if let Some(slot) = out.get_mut(*i) {
                    *slot = Some(embedding);
                }
            }
        }
        Err(e) => log::warn!("CLIP failed on a batch: {e}"),
    }
    out
}

/// Faces of one picture in full-size upright pixels; videos are marked done without detection because face crops
/// are cut from still pictures.
fn detect(analyzer: &FaceAnalyzer, decoded: &Decoded<'_>) -> Option<Vec<FaceRecord>> {
    let job = decoded.job;
    if !job.needs_faces {
        return None;
    }
    if job.file.kind == AssetKind::Video {
        return Some(Vec::new());
    }
    let found = match analyzer.analyze(decoded.view()?) {
        Ok(found) => found,
        Err(e) => {
            log::warn!("Face detection failed on {}: {e}", job.file.path);
            return None;
        }
    };
    let scale = if decoded.full_width > 0 {
        decoded.full_width as f32 / decoded.image.width() as f32
    } else {
        1.0
    };
    Some(found.into_iter().map(|face| to_record(face, scale)).collect())
}

fn to_record(face: DetectedFace, scale: f32) -> FaceRecord {
    FaceRecord {
        bbox: face.bbox.map(|v| v * scale),
        score: face.score,
        embedding: face.embedding,
    }
}
