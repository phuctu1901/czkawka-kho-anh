//! Adds stored uploads to the index. The folder watcher never reports files this process wrote, so every
//! upload is indexed here, in batches, on one thread, the way the USB import indexes what it placed.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::Ordering,
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::{Duration, Instant},
};

use kho_anh_server::StoredFile;

use super::{PhoneWifi, WifiLastUpload, lock};
use crate::{
    error::{KhoError, KhoResult},
    library::Library,
    model::{IndexStage, LibraryChanged},
    scan,
};

/// Uploads this far apart are indexed together.
const BATCH_QUIET: Duration = Duration::from_millis(1500);
/// A batch is indexed at the latest after this long, so a long run shows up while it goes on.
const BATCH_MAX_WAIT: Duration = Duration::from_secs(10);
const BATCH_MAX_FILES: usize = 200;
/// After this long without uploads the run is over: AI analysis and the automatic backup follow.
pub(super) const FOLLOW_UP_IDLE: Duration = Duration::from_secs(30);
const SCAN_WAIT_STEP: Duration = Duration::from_millis(200);

/// A file the server stored, and the library root it is in.
pub(super) struct Stored {
    pub(super) file: StoredFile,
    pub(super) root: PathBuf,
}

impl PhoneWifi {
    /// Starts the indexing thread once; it ends with the library.
    pub(super) fn ensure_indexer(&self, library: &Arc<Library>) -> KhoResult<()> {
        let mut indexer = lock(&self.indexer);
        if indexer.is_some() {
            return Ok(());
        }
        let (sender, receiver) = channel();
        let library = Arc::downgrade(library);
        std::thread::Builder::new()
            .name("kho-wifi-index".to_string())
            .spawn(move || run(&library, &receiver))
            .map_err(|e| KhoError::Message(format!("Không khởi động được việc nhận ảnh qua Wi-Fi: {e}")))?;
        *indexer = Some(sender);
        Ok(())
    }

    pub(super) fn send_to_indexer(&self, stored: Stored) -> bool {
        lock(&self.indexer)
            .as_ref()
            .is_some_and(|sender| sender.send(stored).is_ok())
    }
}

/// More uploads that arrive while the batch is still young and small.
fn fill_batch(batch: &mut Vec<Stored>, receiver: &Receiver<Stored>) {
    let started = Instant::now();
    while batch.len() < BATCH_MAX_FILES && started.elapsed() < BATCH_MAX_WAIT {
        match receiver.recv_timeout(BATCH_QUIET) {
            Ok(stored) => batch.push(stored),
            Err(_) => return,
        }
    }
}

fn run(library: &Weak<Library>, receiver: &Receiver<Stored>) {
    let mut run_open = false;
    loop {
        let idle = library
            .upgrade()
            .map_or(FOLLOW_UP_IDLE, |library| *lock(&library.wifi.follow_up_idle));
        let first = if run_open {
            receiver.recv_timeout(idle)
        } else {
            receiver.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match first {
            Ok(stored) => {
                let mut batch = vec![stored];
                fill_batch(&mut batch, receiver);
                let Some(library) = library.upgrade() else { return };
                library.index_uploads(&batch);
                run_open = true;
            }
            Err(RecvTimeoutError::Timeout) => {
                let Some(library) = library.upgrade() else { return };
                if !library.wifi.receiving() {
                    library.wifi_run_ended();
                    run_open = false;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// The paths to index for a batch: every stored file where it is now, and the Live Photo videos a later
/// photo renamed. Returns `(path, hash)`; the hash is unknown for a renamed video that was not in the batch.
fn final_paths(batch: &[&Stored]) -> Vec<(PathBuf, Option<String>)> {
    let mut hashes: HashMap<PathBuf, Option<String>> = HashMap::with_capacity(batch.len());
    let mut order = Vec::with_capacity(batch.len());
    for stored in batch {
        if let Some((from, to)) = &stored.file.companion_moved {
            let hash = hashes.remove(from).flatten();
            order.retain(|path| path != from);
            order.push(to.clone());
            hashes.insert(to.clone(), hash);
        }
        if let Some(path) = &stored.file.path {
            order.push(path.clone());
            hashes.insert(path.clone(), Some(stored.file.blake3.clone()));
        }
    }
    order
        .into_iter()
        .map(|path| {
            let hash = hashes.remove(&path).flatten();
            (path, hash)
        })
        .collect()
}

impl Library {
    /// Indexes a batch and tells the UI; a failure is logged and the files show after the next full
    /// comparison of the library.
    fn index_uploads(self: &Arc<Self>, batch: &[Stored]) {
        let mut roots: Vec<&Path> = batch.iter().map(|stored| stored.root.as_path()).collect();
        roots.sort_unstable();
        roots.dedup();
        // A scan that walked a folder before a file was placed there would drop the new row as "file gone",
        // so this waits for a running scan and holds the scan slot itself, like the USB import.
        while self.running.swap(true, Ordering::AcqRel) {
            std::thread::sleep(SCAN_WAIT_STEP);
        }
        let mut added = Vec::new();
        for root in roots {
            let of_root: Vec<&Stored> = batch.iter().filter(|stored| stored.root == root).collect();
            match self.index_uploads_of(root, &of_root) {
                Ok(ids) => added.extend(ids),
                Err(e) => log::error!("Wi-Fi backup: cannot index the uploads in {}: {e}", root.display()),
            }
        }
        self.running.store(false, Ordering::Release);
        self.report(IndexStage::Idle, 0, 0);
        self.ml.forget_embeddings();
        if !added.is_empty() {
            self.watch.announce(&LibraryChanged {
                added,
                ..LibraryChanged::default()
            });
        }
        let last_upload = batch.last().map(|stored| WifiLastUpload {
            at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            file_name: stored.file.original_file_name.clone(),
            device_name: stored.file.device.label(),
        });
        if let Some(json) = last_upload
            .as_ref()
            .and_then(|upload| serde_json::to_string(upload).ok())
            && let Err(e) = self.db.set_wifi_last_upload(&json)
        {
            log::warn!("Cannot remember the last upload: {e}");
        }
        self.wifi.update(
            |state| {
                state.unindexed = state.unindexed.saturating_sub(batch.len());
                if last_upload.is_some() {
                    state.status.last_upload = last_upload;
                }
            },
            true,
        );
    }

    fn index_uploads_of(&self, root: &Path, batch: &[&Stored]) -> KhoResult<Vec<i64>> {
        let Some(root_text) = root.to_str() else {
            return Ok(Vec::new());
        };
        let mut backup = self.backup_moves();
        for (from, to) in batch.iter().filter_map(|stored| stored.file.companion_moved.as_ref()) {
            // A video indexed by an earlier batch keeps its row; one of this batch is indexed where it is now.
            if let (Some(from), Some(to)) = (from.to_str(), to.to_str())
                && self.db.move_asset(from, to, root_text)?.is_some()
                && let Some(backup) = backup.as_mut()
            {
                backup.note(from, to);
            }
        }
        self.backup_moves_done(backup);
        let placed = final_paths(batch);
        let files: Vec<PathBuf> = placed.iter().map(|(path, _)| path.clone()).collect();
        scan::index_files(&self.db, root, &files, &|stage, done, total| {
            self.report(stage, done, total);
        })?;
        let paths: Vec<String> = files
            .iter()
            .filter_map(|path| path.to_str().map(str::to_string))
            .collect();
        let hashes: Vec<(String, String)> = placed
            .into_iter()
            .filter_map(|(path, hash)| Some((path.to_str()?.to_string(), hash?)))
            .collect();
        self.db.set_blake3(&hashes)?;
        self.make_thumbs(&self.db.pending_thumbs_of(&paths)?);
        self.db.ids_of_paths(&paths)
    }

    /// Uploads have been quiet for a while: what a finished USB import does next.
    fn wifi_run_ended(self: &Arc<Self>) {
        self.wifi.update(|state| state.run_closed = true, true);
        if self.ml.models_ready() {
            self.start_ml();
        }
        self.maybe_auto_backup();
    }
}
