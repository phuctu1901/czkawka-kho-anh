//! Import journals in the format of `kho_anh_iphone/src/journal.rs`, so its `list_imports`, `imported_files`
//! and `undo_import` treat a burst of Wi-Fi uploads like one USB import: `<root>/.kho-anh-import/<id>.jsonl`
//! with a start line and one line per file, each flushed before the file is moved into place.

use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use chrono::Local;
use serde::Serialize;

use super::SinkError;
use crate::DeviceInfo;

/// Hidden folder inside the destination that holds journals and uploads in flight; shared with the USB import.
pub const WORK_FOLDER: &str = ".kho-anh-import";
const TAKEN_AT_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";
/// Uploads further apart than this start a new journal, so "undo" covers one backup run.
pub(crate) const RUN_IDLE_GAP: Duration = Duration::from_mins(30);

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Line<'a> {
    #[serde(rename_all = "camelCase")]
    Start {
        import_id: u64,
        device_id: &'a str,
        device_name: &'a str,
        started_at: String,
        source: &'static str,
    },
    File(&'a FileLine),
}

/// One placed file; the first seven fields are what `kho_anh_iphone` reads, the rest is extra.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileLine {
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) blake3: String,
    pub(crate) taken_at: Option<String>,
    pub(crate) device_folder: String,
    pub(crate) device_created: Option<i64>,
    pub(crate) sha1: Option<String>,
}

struct OpenJournal {
    file: File,
    path: PathBuf,
    device_id: String,
    last_write: Instant,
}

pub(crate) struct JournalWriter {
    root: PathBuf,
    idle_gap: Duration,
    open: Option<OpenJournal>,
}

fn journal_path(root: &Path, import_id: u64) -> PathBuf {
    root.join(WORK_FOLDER).join(format!("{import_id}.jsonl"))
}

/// An id no journal or work folder uses yet: the time in milliseconds, bumped while taken (as the USB import).
fn new_import_id(root: &Path) -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut id = now.as_millis() as u64;
    let work = root.join(WORK_FOLDER);
    while journal_path(root, id).exists()
        || work.join(format!("{id}.jsonl.undone")).exists()
        || work.join(id.to_string()).exists()
    {
        id += 1;
    }
    id
}

impl JournalWriter {
    pub(crate) fn new(root: PathBuf, idle_gap: Duration) -> Self {
        Self {
            root,
            idle_gap,
            open: None,
        }
    }

    pub(crate) fn close(&mut self) {
        self.open = None;
    }

    /// Appends and flushes one file line, starting a new journal for a new device or after a pause.
    pub(crate) fn append(&mut self, device: &DeviceInfo, line: &FileLine) -> Result<(), SinkError> {
        let reusable = self
            .open
            .as_ref()
            .is_some_and(|open| open.device_id == device.session_id && open.last_write.elapsed() < self.idle_gap);
        if !reusable {
            self.open = Some(self.start(device)?);
        }
        let Some(open) = self.open.as_mut() else {
            return Ok(());
        };
        write_line(&mut open.file, &open.path, &Line::File(line))?;
        open.last_write = Instant::now();
        Ok(())
    }

    fn start(&self, device: &DeviceInfo) -> Result<OpenJournal, SinkError> {
        let folder = self.root.join(WORK_FOLDER);
        fs::create_dir_all(&folder).map_err(|source| SinkError::io(&folder, source))?;
        let import_id = new_import_id(&self.root);
        let path = journal_path(&self.root, import_id);
        let journal_error = |source| SinkError::Journal {
            path: path.clone(),
            source,
        };
        let mut file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&path)
            .map_err(journal_error)?;
        let start = Line::Start {
            import_id,
            device_id: &device.session_id,
            device_name: &device.label(),
            started_at: Local::now().format(TAKEN_AT_FORMAT).to_string(),
            source: "immich",
        };
        write_line(&mut file, &path, &start)?;
        Ok(OpenJournal {
            file,
            path,
            device_id: device.session_id.clone(),
            last_write: Instant::now(),
        })
    }
}

fn write_line(file: &mut File, path: &Path, line: &Line<'_>) -> Result<(), SinkError> {
    let journal_error = |source| SinkError::Journal {
        path: path.to_path_buf(),
        source,
    };
    let mut text = serde_json::to_string(line).map_err(|e| journal_error(e.into()))?;
    text.push('\n');
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_data())
        .map_err(journal_error)
}

pub(crate) fn format_taken_at(date: chrono::NaiveDateTime) -> String {
    date.format(TAKEN_AT_FORMAT).to_string()
}
