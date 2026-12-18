//! iPhone import as the app sees it: the connected devices, one cancellable import job at a time, adding the
//! placed files to the index, and the history of imports with undo. The work on the phone and on the files is
//! `kho_anh_iphone`'s.
//!
//! Downloads go straight into the work folder inside the destination (`ImportOptions::staging_dir` stays
//! unset): placing a file is then a rename on the same volume. Staging in the app cache would copy every file a
//! second time across volumes and need the same free space on the internal disk. Whether `ImageCaptureCore`
//! writes to a removable volume has not been tried on hardware; staging is the fallback if it does not.

mod history;
mod index;
mod job;
#[cfg(test)]
mod tests;

use std::{
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use kho_anh_iphone::{ImportPlan, ImportStage, ImportStatus, Importer, PhoneDevice, PhoneError, PhoneSource};

use self::index::DbLibraryIndex;
use crate::{
    error::{KhoError, KhoResult},
    library::Library,
};

const STATUS_INTERVAL: Duration = Duration::from_millis(200);

pub type SharedPhoneSource = Arc<dyn PhoneSource + Send + Sync>;
pub type ImportListener = Box<dyn Fn(&ImportStatus) + Send + Sync>;

/// Where an import goes: `destination` is `root` or a folder inside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportTarget {
    pub root: PathBuf,
    pub destination: PathBuf,
}

#[derive(Default)]
struct Published {
    status: ImportStatus,
    last_sent: Option<Instant>,
}

/// State of the device source and of the import job; the status of the last run stays until the next starts.
#[derive(Default)]
pub struct PhoneImport {
    source: OnceLock<SharedPhoneSource>,
    running: AtomicBool,
    cancel: AtomicBool,
    published: Mutex<Published>,
    listener: Mutex<Option<ImportListener>>,
}

impl PhoneImport {
    /// Sets the device source, once; a second call is ignored.
    pub fn set_source(&self, source: SharedPhoneSource) {
        if self.source.set(source).is_err() {
            log::warn!("The phone source was already set");
        }
    }

    pub fn set_listener(&self, listener: ImportListener) {
        *self.listener.lock().unwrap_or_else(PoisonError::into_inner) = Some(listener);
    }

    fn source(&self) -> KhoResult<&SharedPhoneSource> {
        self.source
            .get()
            .ok_or_else(|| KhoError::Message("Không tìm được iPhone: trình duyệt thiết bị chưa khởi động".to_string()))
    }

    pub fn devices(&self) -> KhoResult<Vec<PhoneDevice>> {
        self.source()?.devices().map_err(phone_error)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub fn status(&self) -> ImportStatus {
        self.published
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .status
            .clone()
    }

    /// Asks the running import to stop after the file it is working on. Files already placed stay and are
    /// still indexed.
    pub fn cancel(&self) {
        if self.running.load(Ordering::Acquire) {
            self.cancel.store(true, Ordering::Release);
        }
    }

    /// Records the status and tells the listener: always when `force`d or a new phase begins, otherwise at most
    /// every 200 ms. Copying and verifying alternate for every file, so that change alone is not sent.
    fn publish(&self, status: &ImportStatus, force: bool) {
        let per_file = |stage| matches!(stage, ImportStage::Copying | ImportStage::Verifying);
        let due = {
            let mut published = self.published.lock().unwrap_or_else(PoisonError::into_inner);
            let new_phase =
                published.status.stage != status.stage && !(per_file(published.status.stage) && per_file(status.stage));
            let due = force || new_phase || published.last_sent.is_none_or(|at| at.elapsed() >= STATUS_INTERVAL);
            published.status = status.clone();
            if due {
                published.last_sent = Some(Instant::now());
            }
            due
        };
        if due && let Some(listener) = self.listener.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            listener(status);
        }
    }
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// What the user reads when the phone or the destination stops an import.
fn phone_error(error: PhoneError) -> KhoError {
    KhoError::Message(match error {
        PhoneError::Unsupported => "Chỉ nhập được ảnh từ iPhone trên macOS".to_string(),
        PhoneError::DeviceNotFound(_) => "iPhone không còn kết nối. Hãy cắm lại cáp rồi thử lại.".to_string(),
        PhoneError::Locked => {
            "iPhone đang khoá hoặc chưa tin cậy máy tính này. Hãy mở khoá iPhone và chọn \"Tin cậy\".".to_string()
        }
        PhoneError::Timeout(seconds) => format!("iPhone không phản hồi sau {seconds} giây"),
        PhoneError::InsufficientSpace { needed, free, .. } => format!(
            "Không đủ dung lượng trống ở thư mục đích: cần {}, còn {}",
            gigabytes(needed),
            gigabytes(free)
        ),
        PhoneError::Cancelled => "Đã huỷ".to_string(),
        other => format!("Lỗi nhập ảnh từ iPhone: {other}"),
    })
}

impl Library {
    /// Resolves the folder an import goes to: the first library root, or `requested` when it is a root or
    /// inside one. Anything else is refused, because files outside the roots would never show in the library.
    pub fn import_target(&self, requested: Option<&str>) -> KhoResult<ImportTarget> {
        let roots = self.db.roots()?;
        let target = match requested.map(|path| path.trim().trim_end_matches('/')) {
            None => roots.first().map(|root| ImportTarget {
                root: PathBuf::from(root),
                destination: PathBuf::from(root),
            }),
            Some(requested) => roots.iter().map(Path::new).find_map(|root| {
                let inside = Path::new(requested).strip_prefix(root).ok()?;
                // The scanner skips hidden folders, and `..` could lead back out of the root.
                let visible = inside
                    .components()
                    .all(|part| matches!(part, Component::Normal(name) if !name.to_string_lossy().starts_with('.')));
                visible.then(|| ImportTarget {
                    root: root.to_path_buf(),
                    destination: PathBuf::from(requested),
                })
            }),
        };
        let Some(target) = target else {
            return Err(KhoError::Message(match requested {
                None => "Chưa có thư mục thư viện nào. Hãy thêm thư mục thư viện trong Cài đặt trước.".to_string(),
                Some(requested) => format!(
                    "Thư mục đích phải nằm trong một thư mục thư viện (và không nằm trong thư mục ẩn): {requested}"
                ),
            }));
        };
        // Creating the folders of an unplugged drive would put the photos on the startup disk.
        if !target.root.is_dir() {
            return Err(KhoError::Message(format!(
                "Không truy cập được thư mục thư viện {} (ổ đĩa chưa được cắm?)",
                target.root.display()
            )));
        }
        Ok(target)
    }

    /// Lists the device and counts what is new. Waits for the device; must not run on the main thread.
    pub fn plan_import(&self, device_id: &str, destination: Option<&str>) -> KhoResult<ImportPlan> {
        let source = self.phone.source()?;
        let target = self.import_target(destination)?;
        let index = DbLibraryIndex::new(&self.db);
        let plan = Importer::new(source.as_ref(), &index)
            .plan(device_id, &target.destination, &AtomicBool::new(false))
            .map_err(phone_error)?;
        Ok(plan.summary)
    }

    /// Starts the import in the background; refused while another one runs.
    pub fn start_import(self: &Arc<Self>, device_id: String, destination: Option<&str>) -> KhoResult<()> {
        self.phone.source()?;
        let target = self.import_target(destination)?;
        if self.phone.running.swap(true, Ordering::AcqRel) {
            return Err(KhoError::Message(
                "Đang nhập ảnh, hãy đợi xong hoặc huỷ lần nhập hiện tại".to_string(),
            ));
        }
        if self.cleanup.organizing() {
            self.phone.running.store(false, Ordering::Release);
            return Err(KhoError::Message(
                "Đang sắp xếp thư mục ảnh, hãy đợi xong rồi nhập ảnh".to_string(),
            ));
        }
        self.phone.cancel.store(false, Ordering::Release);
        self.phone.publish(&job::starting_status(), true);
        let library = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("kho-import".to_string())
            .spawn(move || {
                let _activity = crate::activity::Activity::begin("Importing photos from an iPhone");
                library.run_import(&device_id, &target);
            });
        if let Err(e) = spawned {
            self.phone.running.store(false, Ordering::Release);
            self.phone.publish(&ImportStatus::default(), true);
            return Err(KhoError::Message(format!("Không khởi động được việc nhập ảnh: {e}")));
        }
        Ok(())
    }
}
