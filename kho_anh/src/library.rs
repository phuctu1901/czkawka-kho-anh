//! The library as the app sees it: index, media cache, background indexing and the work behind commands
//! that touch files.

use std::{
    path::Path,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use kho_anh_ml::Backend;

use crate::{
    backup::BackupService,
    cleanup::Cleanup,
    db::{AssetFile, Db, ThumbJob, ThumbState},
    error::{KhoError, KhoResult},
    media::{self, MediaCache, RenderError, Variant},
    ml::MlEngine,
    model::{AssetKind, EmptyTrashResult, IndexStage, IndexStatus},
    phone::PhoneImport,
    phone_wifi::PhoneWifi,
    priority::Priority,
    scan,
    tiles::TileProxy,
    watch::{ScanDone, Watch},
};

const STATUS_INTERVAL: Duration = Duration::from_millis(200);
/// Background threads reading the library drive: a USB disk answers a few hundred reads per second.
const BACKGROUND_THREADS: usize = 3;
/// Folder walk and metadata threads when the library is already indexed, so a rescan leaves the drive to the UI.
const RESCAN_THREADS: usize = 4;

pub type StatusListener = Box<dyn Fn(&IndexStatus) + Send + Sync>;

/// The requested picture cannot be produced (unknown id, file gone, undecodable); answered with 404.
#[derive(Debug, PartialEq, Eq)]
pub struct NotFound;

pub struct Library {
    pub db: Db,
    pub cache: MediaCache,
    pub tiles: TileProxy,
    pub ml: MlEngine,
    pub priority: Priority,
    pub phone: PhoneImport,
    pub backup: BackupService,
    pub cleanup: Cleanup,
    pub watch: Watch,
    pub wifi: PhoneWifi,
    pub(crate) running: AtomicBool,
    progress: Mutex<Progress>,
    listener: Mutex<Option<StatusListener>>,
    /// Requests from the UI: as many threads as cores, default priority.
    interactive: rayon::ThreadPool,
    /// Thumbnails after indexing and AI decoding: a few threads at utility priority. The library drive, not the
    /// CPU, limits this work, and the workers also step aside for interactive requests (`priority`).
    pub(crate) background: rayon::ThreadPool,
}

#[derive(Default)]
struct Progress {
    stage: IndexStage,
    done: u64,
    total: u64,
    last_sent: Option<Instant>,
}

fn build_pool(name: &'static str, threads: usize, low_priority: bool) -> KhoResult<rayon::ThreadPool> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(move |i| format!("kho-{name}-{i}"))
        .start_handler(move |_| {
            if low_priority {
                lower_thread_priority();
            }
        })
        .build()
        .map_err(|e| KhoError::Message(e.to_string()))
}

#[cfg(target_os = "macos")]
fn lower_thread_priority() {
    // SAFETY: only changes the scheduling class of the calling thread.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
}

#[cfg(not(target_os = "macos"))]
fn lower_thread_priority() {}

impl Library {
    /// The library of the app: real AI models folder, Keychain and Google endpoints.
    pub fn open(data_dir: &Path, cache_dir: &Path) -> KhoResult<Self> {
        Self::open_with_backup(
            data_dir,
            cache_dir,
            MlEngine::new(crate::paths::models_dir(data_dir), Backend::default()),
            BackupService::for_app(data_dir, cache_dir),
        )
    }

    /// A library whose backup keeps its secrets in memory, so nothing reaches the Keychain.
    pub fn open_with(data_dir: &Path, cache_dir: &Path, ml: MlEngine) -> KhoResult<Self> {
        Self::open_with_backup(data_dir, cache_dir, ml, BackupService::detached(data_dir, cache_dir))
    }

    pub fn open_with_backup(data_dir: &Path, cache_dir: &Path, ml: MlEngine, backup: BackupService) -> KhoResult<Self> {
        let cores = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
        Ok(Self {
            db: Db::open(&data_dir.join("library.db"))?,
            cache: MediaCache::new(cache_dir),
            tiles: TileProxy::new(cache_dir).map_err(KhoError::Message)?,
            ml,
            priority: Priority::default(),
            phone: PhoneImport::default(),
            backup,
            cleanup: Cleanup::default(),
            watch: Watch::default(),
            wifi: PhoneWifi::new(data_dir),
            running: AtomicBool::new(false),
            progress: Mutex::new(Progress::default()),
            listener: Mutex::new(None),
            interactive: build_pool("render", cores, false)?,
            background: build_pool("pregen", (cores / 2).clamp(1, BACKGROUND_THREADS), true)?,
        })
    }

    pub fn set_listener(&self, listener: StatusListener) {
        *self.listener.lock().unwrap_or_else(PoisonError::into_inner) = Some(listener);
    }

    pub fn index_status(&self) -> KhoResult<IndexStatus> {
        let (stage, done, total) = {
            let progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
            (progress.stage, progress.done, progress.total)
        };
        let roots = self.db.roots()?;
        let watch = self.watch.status();
        Ok(IndexStatus {
            offline_roots: roots.iter().filter(|root| !Path::new(root).is_dir()).cloned().collect(),
            roots,
            running: self.running.load(Ordering::Acquire),
            stage,
            done,
            total,
            asset_count: self.db.visible_asset_count()?,
            last_indexed_at: self.db.last_indexed_at()?,
            watching: watch.watching,
            pending_changes: watch.pending,
            last_change_at: watch.last_change_at,
            catch_up: watch.catch_up,
        })
    }

    /// Records progress and tells the listener, at most every 200 ms unless the stage changed.
    pub(crate) fn report(&self, stage: IndexStage, done: u64, total: u64) {
        let due = {
            let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
            let due = progress.stage != stage
                || done >= total
                || progress.last_sent.is_none_or(|at| at.elapsed() >= STATUS_INTERVAL);
            progress.stage = stage;
            progress.done = done;
            progress.total = total;
            if due {
                progress.last_sent = Some(Instant::now());
            }
            due
        };
        if due {
            self.notify();
        }
    }

    pub(crate) fn notify(&self) {
        let listener = self.listener.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(listener) = listener.as_ref() {
            match self.index_status() {
                Ok(status) => listener(&status),
                Err(e) => log::error!("Cannot read index status: {e}"),
            }
        }
    }

    pub fn set_roots(&self, roots: &[String]) -> KhoResult<()> {
        let mut cleaned: Vec<String> = roots
            .iter()
            .map(|root| root.trim().trim_end_matches('/').to_string())
            .filter(|root| !root.is_empty())
            .collect();
        cleaned.dedup();
        if let Some(relative) = cleaned.iter().find(|root| !Path::new(root).is_absolute()) {
            return Err(KhoError::Message(format!(
                "Đường dẫn phải là đường dẫn đầy đủ: {relative}"
            )));
        }
        // The same files under two roots would be indexed twice and offered as duplicates of each other;
        // deleting the "extra copy" would delete the only one.
        let real: Vec<std::path::PathBuf> = cleaned
            .iter()
            .map(|root| std::fs::canonicalize(root).unwrap_or_else(|_| root.into()))
            .collect();
        for (index, first) in real.iter().enumerate() {
            if let Some(other) = real
                .iter()
                .skip(index + 1)
                .position(|second| first.starts_with(second) || second.starts_with(first))
            {
                return Err(KhoError::Message(format!(
                    "Hai thư mục thư viện trùng hoặc nằm trong nhau: {} và {}",
                    cleaned.get(index).map_or("", String::as_str),
                    cleaned.get(index + 1 + other).map_or("", String::as_str)
                )));
            }
        }
        self.db.set_roots(&cleaned)
    }

    /// Starts scanning every root and thumbnail generation in the background; does nothing when already running
    /// or while the organizer moves files (a scan would take a file in mid-move for a deleted and a new one).
    pub fn start_index(self: &Arc<Self>) {
        self.start_scan(None);
    }

    /// Like `start_index`, for `only` these roots when given (the watcher catching up with one drive). Returns
    /// false when the scan could not start now.
    pub(crate) fn start_scan(self: &Arc<Self>, only: Option<Vec<String>>) -> bool {
        if self.running.swap(true, Ordering::AcqRel) {
            return false;
        }
        if self.cleanup.organizing() {
            self.running.store(false, Ordering::Release);
            log::info!("Scan not started: the library is being organized");
            return false;
        }
        let library = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("kho-index".to_string())
            .spawn(move || {
                let activity = crate::activity::Activity::begin("Indexing the photo library");
                let event_id = Watch::event_id_now();
                let indexed = library.run_scan(only.as_deref());
                drop(activity);
                // Told before the slot is free, so the watcher never asks for the scan that just ended.
                if let Ok(walked) = &indexed {
                    library.watch.scan_finished(ScanDone {
                        walked: walked.clone(),
                        event_id,
                    });
                }
                library.running.store(false, Ordering::Release);
                library.report(IndexStage::Idle, 0, 0);
                match indexed {
                    Ok(_) => {
                        // New pictures get their AI analysis once the models are there; the first download is
                        // the user's choice (`start_ml`).
                        if library.ml.models_ready() {
                            library.start_ml();
                        }
                        library.maybe_auto_backup();
                    }
                    Err(e) => log::error!("Indexing failed: {e}"),
                }
            });
        if let Err(e) = spawned {
            log::error!("Cannot start indexing thread: {e}");
            self.running.store(false, Ordering::Release);
            return false;
        }
        true
    }

    /// The whole indexing job on the calling thread.
    pub fn run_index(&self) -> KhoResult<()> {
        self.run_scan(None).map(drop)
    }

    /// Scans `only` these roots, or every root and drops rows of folders that are no longer roots. Returns the
    /// roots that were walked to the end.
    fn run_scan(&self, only: Option<&[String]>) -> KhoResult<Vec<String>> {
        let all_roots = self.db.roots()?;
        let roots = only.unwrap_or(&all_roots);
        let started = Instant::now();
        // The first index uses every core (folder reads on a slow drive overlap well); a rescan of a library the
        // user is already browsing stays narrow, low priority and pauses for interactive requests.
        let rescan = self.db.visible_asset_count()? > 0;
        let cores = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
        let pool = if rescan {
            build_pool("rescan", RESCAN_THREADS.min(cores), true)?
        } else {
            build_pool("scan", cores, false)?
        };
        let progress = |stage, done, total| {
            if rescan {
                self.priority.yield_to_interactive();
            }
            self.report(stage, done, total);
        };
        let walked = pool.install(|| {
            if only.is_none() {
                scan::prune_outside_roots(&self.db, roots)?;
            }
            scan::scan_roots(&self.db, roots, &progress)
        })?;
        drop(pool);
        self.ml.forget_embeddings();
        let now = chrono::Local::now();
        self.db.note_full_scan(&walked, now.timestamp())?;
        self.db.set_last_indexed_at(&crate::db::now_local())?;
        log::info!("Scan of {roots:?} finished in {:?}", started.elapsed());
        self.pregenerate_thumbs()?;
        Ok(walked)
    }

    pub(crate) fn pregenerate_thumbs(&self) -> KhoResult<()> {
        self.make_thumbs(&self.db.pending_thumbs()?);
        Ok(())
    }

    /// Timeline thumbnails for `jobs` on the background pool, reported as the `thumbnails` index stage.
    pub(crate) fn make_thumbs(&self, jobs: &[ThumbJob]) {
        let total = jobs.len() as u64;
        let done = AtomicU64::new(0);
        let started = Instant::now();
        self.report(IndexStage::Thumbnails, 0, total);
        // Workers take jobs in order (newest first, the top of the timeline) instead of splitting the list.
        let next = AtomicUsize::new(0);
        self.background.scope(|scope| {
            for _ in 0..self.background.current_num_threads() {
                scope.spawn(|_| {
                    while let Some(file) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        self.priority.yield_to_interactive();
                        if self.render_cached(file, Variant::Thumb).is_err() {
                            log::debug!("No thumbnail for {}", file.path);
                        }
                        let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                        self.report(IndexStage::Thumbnails, finished, total);
                    }
                });
            }
        });
        log::info!("{total} thumbnails made in {:?}", started.elapsed());
    }

    /// Thumbnail or preview JPEG for the UI, rendered on the interactive pool when not cached.
    pub fn rendition(&self, id: i64, variant: Variant) -> Result<Vec<u8>, NotFound> {
        let file = self.db.asset_file(id).map_err(|_| NotFound)?;
        if file.broken || file.thumb_failed {
            return Err(NotFound);
        }
        if let Some(bytes) = MediaCache::read(&self.cache.rendition_path(&file, variant)) {
            return Ok(bytes);
        }
        self.priority.interactive();
        self.interactive.install(|| self.render_cached(&file, variant))
    }

    pub(crate) fn render_cached(&self, file: &AssetFile, variant: Variant) -> Result<Vec<u8>, NotFound> {
        let path = self.cache.rendition_path(file, variant);
        if let Some(bytes) = MediaCache::read(&path) {
            self.record_thumb(file, variant, ThumbState::Ready, None);
            return Ok(bytes);
        }
        match media::render(file, variant) {
            Ok(rendered) => {
                if let Err(e) = MediaCache::write(&path, &rendered.jpeg) {
                    log::warn!("Cannot cache {variant:?} of {}: {e}", file.path);
                }
                self.record_thumb(file, variant, ThumbState::Ready, rendered.source_size);
                Ok(rendered.jpeg)
            }
            Err(RenderError::Missing) => Err(NotFound),
            Err(RenderError::Undecodable) => {
                self.record_thumb(file, Variant::Thumb, ThumbState::Failed, None);
                Err(NotFound)
            }
        }
    }

    /// A picture no decoder can read is broken; a video without a usable decoder just has no poster.
    fn record_thumb(&self, file: &AssetFile, variant: Variant, state: ThumbState, size: Option<(u32, u32)>) {
        let result = if variant == Variant::Preview && state == ThumbState::Ready {
            let Some(size) = size else { return };
            self.db.fill_dimensions(file.id, size)
        } else {
            let broken = state == ThumbState::Failed && file.kind == AssetKind::Image;
            self.db.set_thumb_state(file.id, state, broken, size)
        };
        if let Err(e) = result {
            log::warn!("Cannot record thumbnail state of {}: {e}", file.path);
        }
    }

    pub fn face(&self, face_id: i64) -> Result<Vec<u8>, NotFound> {
        let face = self.db.face_crop(face_id).map_err(|_| NotFound)?;
        let file = self.db.asset_file(face.asset_id).map_err(|_| NotFound)?;
        let path = self.cache.face_path(face_id, &file, face.bbox);
        if let Some(bytes) = MediaCache::read(&path) {
            return Ok(bytes);
        }
        self.priority.interactive();
        let jpeg = self
            .interactive
            .install(|| media::render_face(&file, face.bbox))
            .map_err(|_| NotFound)?;
        if let Err(e) = MediaCache::write(&path, &jpeg) {
            log::warn!("Cannot cache face {face_id}: {e}");
        }
        Ok(jpeg)
    }

    /// Moves trashed files to the macOS Trash, then forgets them. A file that cannot be moved stays in the
    /// app's trash and its error is reported.
    pub fn empty_trash(&self, ids: Option<&[i64]>) -> KhoResult<EmptyTrashResult> {
        let files = self.db.trashed_files(ids)?;
        let context = trash_context();
        let mut result = EmptyTrashResult::default();
        let mut moved_ids = Vec::with_capacity(files.len());
        for (id, path) in files {
            let file_path = Path::new(&path);
            let name = file_path
                .file_name()
                .map_or(path.as_str().into(), |name| name.to_string_lossy());
            if !file_path.exists() {
                result
                    .errors
                    .push(format!("{name}: không tìm thấy tệp (ổ đĩa chưa được cắm?)"));
                continue;
            }
            match context.delete(file_path) {
                Ok(()) => {
                    moved_ids.push(id);
                    result.moved += 1;
                }
                Err(e) => {
                    log::warn!("Cannot move {path} to the Trash: {e}");
                    result.errors.push(format!("{name}: không chuyển được vào Thùng rác"));
                }
            }
        }
        for chunk in moved_ids.chunks(500) {
            self.db.delete_assets(chunk)?;
        }
        if result.moved > 0 {
            self.wifi_forget_missing();
        }
        Ok(result)
    }

    pub fn reveal_in_finder(&self, id: i64) -> KhoResult<()> {
        let file = self.db.asset_file(id)?;
        if !Path::new(&file.path).exists() {
            return Err(KhoError::NotFound(format!("tệp {}", file.path)));
        }
        let status = std::process::Command::new("open")
            .arg("-R")
            .arg(&file.path)
            .status()
            .map_err(|e| KhoError::io("open", e))?;
        if status.success() {
            Ok(())
        } else {
            Err(KhoError::Message(format!("Không mở được Finder cho {}", file.path)))
        }
    }
}

/// `NSFileManager` needs no extra permission and reports each file; the Finder method would prompt for
/// automation access and fails for a whole batch at once.
pub(crate) fn trash_context() -> trash::TrashContext {
    #[cfg_attr(
        not(target_os = "macos"),
        expect(unused_mut, reason = "only macOS configures the context")
    )]
    let mut context = trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        context.set_delete_method(DeleteMethod::NsFileManager);
    }
    context
}
