//! [`LibrarySink`]: places uploads in the Kho Ảnh library as `<root>/<YYYY>/<MM>/<name>` with the rules of the
//! USB import (`kho_anh_iphone/src/engine`): never replace, ` (n)` when a different file holds the name, skip
//! what is already there byte for byte, journal first, then move with a rename that never replaces.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime},
};

use chrono::{DateTime, Datelike, Local, NaiveDateTime, Utc};
use log::info;

use super::{
    Companion, Placed, SinkError, StagedUpload, UploadSink, fsutil,
    journal::{FileLine, JournalWriter, RUN_IDLE_GAP, WORK_FOLDER, format_taken_at},
    names::{split_name, suffixed},
};

/// Uploads in flight live in `<root>/.kho-anh-import/wifi-uploads/`; the name is not a number, so the USB
/// import's sweep of stale numbered work folders never touches it.
pub const STAGING_FOLDER: &str = "wifi-uploads";
/// Folder for files whose creation time is missing or absurd.
pub const UNDATED_FOLDER: &str = "undated";
/// Camera clocks never set write 0000 or the 1904/1970 epochs.
const MIN_YEAR: i32 = 1971;
/// Enough for any real folder; past it something else is wrong.
const MAX_SUFFIX: u32 = 10_000;

/// The app's "does the library already have this file" lookup, by BLAKE3 (what `kho_anh` indexes).
pub trait KnownContent: Send + Sync {
    fn has_blake3(&self, blake3_hex: &str) -> bool;

    /// Like [`KnownContent::has_blake3`] with the byte size, for an index that knows the hash of only some
    /// files and can hash the few of that exact size on demand.
    fn has_file(&self, blake3_hex: &str, _size: u64) -> bool {
        self.has_blake3(blake3_hex)
    }
}

pub struct LibrarySink {
    root: PathBuf,
    journal: Mutex<JournalWriter>,
    known: Option<Arc<dyn KnownContent>>,
}

struct Slot {
    name: String,
    identical: bool,
    /// New file name for the companion when its suffix must change.
    companion_name: Option<String>,
}

/// The local wall-clock time of an instant, when it is a believable capture date.
fn local_wall_clock(instant: DateTime<Utc>) -> Option<NaiveDateTime> {
    let local = instant.with_timezone(&Local).naive_local();
    (MIN_YEAR..=Local::now().year() + 1)
        .contains(&local.year())
        .then_some(local)
}

/// `2024/03`, or [`UNDATED_FOLDER`].
fn dated_folder(date: Option<NaiveDateTime>) -> String {
    date.map_or_else(
        || UNDATED_FOLDER.to_string(),
        |date| format!("{:04}/{:02}", date.year(), date.month()),
    )
}

fn parent_of(relative: &str) -> &str {
    relative.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn name_of(relative: &str) -> &str {
    relative.rsplit_once('/').map_or(relative, |(_, name)| name)
}

fn join_relative(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

fn pick_slot(folder: &Path, upload: &StagedUpload) -> Result<Slot, SinkError> {
    // Halves of a Live Photo share a stem; anything else linked by a client keeps its own name.
    let coupled = upload.companion.as_ref().filter(|companion| {
        split_name(&companion.original_name)
            .0
            .eq_ignore_ascii_case(split_name(&upload.file_name).0)
    });
    (0..MAX_SUFFIX)
        .find_map(|suffix| slot_at(folder, upload, coupled, suffix))
        .ok_or_else(|| SinkError::NoFreeName(upload.file_name.clone()))
}

impl LibrarySink {
    /// `root` is the library folder (the USB import's destination). It must exist whenever an upload arrives;
    /// an unplugged drive makes uploads fail instead of creating the folder somewhere else.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            journal: Mutex::new(JournalWriter::new(root.clone(), RUN_IDLE_GAP)),
            root,
            known: None,
        }
    }

    /// Lets uploads of files the library already has (any folder, any name) be acknowledged without a copy.
    #[must_use]
    pub fn with_known_content(mut self, known: Arc<dyn KnownContent>) -> Self {
        self.known = Some(known);
        self
    }

    /// Uploads further apart than `gap` are journaled as separate imports.
    #[must_use]
    pub fn with_run_idle_gap(mut self, gap: Duration) -> Self {
        self.journal = Mutex::new(JournalWriter::new(self.root.clone(), gap));
        self
    }

    /// Ends the journal in use, so the next upload starts a new import. Call it after an import was undone:
    /// the undone journal must not receive further lines.
    pub fn close_journal(&self) {
        self.journal.lock().unwrap_or_else(PoisonError::into_inner).close();
    }

    fn require_root(&self) -> io::Result<()> {
        if self.root.is_dir() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "the library folder is not available",
            ))
        }
    }

    fn journal(&self, upload: &StagedUpload, line: &FileLine) -> Result<(), SinkError> {
        self.journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .append(&upload.device, line)
    }

    /// Renames the placed companion so both halves keep one stem; journaled like a new file, the old line
    /// then points at nothing and is ignored by undo and resume.
    fn move_companion(
        &self,
        upload: &StagedUpload,
        companion: &Companion,
        new_name: &str,
        taken_at: Option<NaiveDateTime>,
    ) -> Result<String, SinkError> {
        let folder = parent_of(&companion.relative_path);
        let from = self.root.join(&companion.relative_path);
        let relative = join_relative(folder, new_name);
        let to = self.root.join(&relative);
        let (blake3, size) = fsutil::hash_file(&from).map_err(|source| SinkError::io(&from, source))?;
        self.journal(
            upload,
            &FileLine {
                path: relative.clone(),
                name: companion.original_name.clone(),
                size,
                blake3,
                taken_at: taken_at.map(format_taken_at),
                device_folder: String::new(),
                device_created: upload.file_created_at.map(|date| date.timestamp()),
                sha1: None,
            },
        )?;
        fsutil::rename_no_replace(&from, &to).map_err(|source| SinkError::io(&to, source))?;
        Ok(relative)
    }
}

fn slot_at(folder: &Path, upload: &StagedUpload, coupled: Option<&Companion>, suffix: u32) -> Option<Slot> {
    let name = suffixed(&upload.file_name, suffix);
    let path = folder.join(&name);
    let identical = if path.symlink_metadata().is_err() {
        false
    } else if fsutil::has_content(&path, upload.size, &upload.blake3) {
        true
    } else {
        return None;
    };
    let mut companion_name = None;
    if let Some(companion) = coupled {
        let wanted = suffixed(&companion.original_name, suffix);
        if wanted != name_of(&companion.relative_path) {
            if folder.join(&wanted).symlink_metadata().is_ok() {
                return None;
            }
            companion_name = Some(wanted);
        }
    }
    Some(Slot {
        name,
        identical,
        companion_name,
    })
}

impl UploadSink for LibrarySink {
    fn root(&self) -> &Path {
        &self.root
    }

    fn staging_dir(&self) -> io::Result<PathBuf> {
        self.require_root()?;
        let folder = self.root.join(WORK_FOLDER).join(STAGING_FOLDER);
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }

    fn free_bytes(&self) -> io::Result<u64> {
        self.require_root()?;
        fsutil::available_bytes(&self.root)
    }

    fn has_content(&self, blake3_hex: &str) -> bool {
        self.known.as_ref().is_some_and(|known| known.has_blake3(blake3_hex))
    }

    fn has_file(&self, blake3_hex: &str, size: u64) -> bool {
        self.known
            .as_ref()
            .is_some_and(|known| known.has_file(blake3_hex, size))
    }

    fn place(&self, upload: &StagedUpload) -> Result<Placed, SinkError> {
        self.require_root()
            .map_err(|source| SinkError::io(&self.root, source))?;
        let taken_at = upload.file_created_at.and_then(local_wall_clock);
        // The photo of a Live Photo follows its video, whatever month its own date says.
        let folder_relative = upload.companion.as_ref().map_or_else(
            || dated_folder(taken_at),
            |companion| parent_of(&companion.relative_path).to_string(),
        );
        let folder = self.root.join(&folder_relative);
        fs::create_dir_all(&folder).map_err(|source| SinkError::io(&folder, source))?;

        let slot = pick_slot(&folder, upload)?;
        let relative_path = join_relative(&folder_relative, &slot.name);
        let companion_moved_to = match (&upload.companion, &slot.companion_name) {
            (Some(companion), Some(new_name)) => Some(self.move_companion(upload, companion, new_name, taken_at)?),
            _ => None,
        };
        if slot.identical {
            info!(
                "Upload {:?} is already in the library as {relative_path:?}",
                upload.file_name
            );
            return Ok(Placed {
                relative_path,
                already_present: true,
                companion_moved_to,
            });
        }

        let modified = upload
            .file_created_at
            .filter(|_| taken_at.is_some())
            .or(upload.file_modified_at)
            .map(SystemTime::from);
        fsutil::finish_file(&upload.staged_path, modified)
            .map_err(|source| SinkError::io(&upload.staged_path, source))?;
        self.journal(
            upload,
            &FileLine {
                path: relative_path.clone(),
                name: upload.file_name.clone(),
                size: upload.size,
                blake3: upload.blake3.clone(),
                taken_at: taken_at.map(format_taken_at),
                device_folder: String::new(),
                device_created: upload.file_created_at.map(|date| date.timestamp()),
                sha1: Some(hex::encode(upload.sha1)),
            },
        )?;
        let target = folder.join(&slot.name);
        fsutil::rename_no_replace(&upload.staged_path, &target).map_err(|source| SinkError::io(&target, source))?;
        Ok(Placed {
            relative_path,
            already_present: false,
            companion_moved_to,
        })
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::DeviceInfo;

    fn staged(sink: &LibrarySink, name: &str, bytes: &[u8], created: Option<DateTime<Utc>>) -> StagedUpload {
        let staged_path = sink.staging_dir().unwrap().join(format!("{name}.part"));
        fs::write(&staged_path, bytes).unwrap();
        StagedUpload {
            staged_path,
            file_name: name.to_string(),
            size: bytes.len() as u64,
            sha1: [0; 20],
            blake3: blake3::hash(bytes).to_hex().to_string(),
            file_created_at: created,
            file_modified_at: Some(fallback_time()),
            device: DeviceInfo::default(),
            companion: None,
        }
    }

    fn fallback_time() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2020, 1, 2, 3, 4, 5).unwrap()
    }

    fn modified(path: &Path) -> DateTime<Utc> {
        path.metadata().unwrap().modified().unwrap().into()
    }

    #[test]
    fn folders_follow_the_local_capture_date_and_unbelievable_dates_go_to_undated() {
        let root = tempfile::tempdir().unwrap();
        let sink = LibrarySink::new(root.path());
        let just_after_midnight = Local
            .with_ymd_and_hms(2024, 3, 1, 0, 30, 0)
            .unwrap()
            .with_timezone(&Utc);
        let placed = sink
            .place(&staged(&sink, "a.jpg", b"one", Some(just_after_midnight)))
            .unwrap();
        assert_eq!(
            placed.relative_path, "2024/03/a.jpg",
            "local midnight belongs to the local month"
        );
        assert_eq!(modified(&root.path().join("2024/03/a.jpg")), just_after_midnight);

        let unbelievable = [
            None,
            Some(Utc.timestamp_opt(0, 0).unwrap()),
            Some(Utc.with_ymd_and_hms(2999, 1, 1, 0, 0, 0).unwrap()),
        ];
        for created in unbelievable {
            let name = format!("b{}.jpg", created.map_or(0, |date| date.timestamp()));
            let placed = sink.place(&staged(&sink, &name, name.as_bytes(), created)).unwrap();
            assert_eq!(placed.relative_path, format!("{UNDATED_FOLDER}/{name}"));
            // Without a capture date the client's modification time is kept.
            assert_eq!(modified(&root.path().join(&placed.relative_path)), fallback_time());
        }
    }

    #[test]
    fn a_file_already_there_is_recognized_and_a_different_one_never_replaced() {
        let root = tempfile::tempdir().unwrap();
        let sink = LibrarySink::new(root.path());
        let date = Some(Utc.with_ymd_and_hms(2024, 6, 15, 12, 0, 0).unwrap());
        fs::create_dir_all(root.path().join("2024/06")).unwrap();
        fs::write(root.path().join("2024/06/a.jpg"), b"from the cable").unwrap();

        let same = staged(&sink, "a.jpg", b"from the cable", date);
        let placed = sink.place(&same).unwrap();
        assert!(placed.already_present);
        assert_eq!(placed.relative_path, "2024/06/a.jpg");
        assert!(same.staged_path.exists(), "the caller removes what was not moved");

        let other = sink.place(&staged(&sink, "a.jpg", b"another photo", date)).unwrap();
        assert_eq!(
            (other.relative_path.as_str(), other.already_present),
            ("2024/06/a (1).jpg", false)
        );
        assert_eq!(fs::read(root.path().join("2024/06/a.jpg")).unwrap(), b"from the cable");
    }

    #[test]
    fn a_missing_root_is_an_error_and_is_not_created() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("unplugged");
        let sink = LibrarySink::new(&root);
        sink.staging_dir().unwrap_err();
        sink.free_bytes().unwrap_err();
        assert!(!root.exists());
    }

    #[test]
    fn content_the_library_knows_is_reported() {
        struct Known;
        impl KnownContent for Known {
            fn has_blake3(&self, blake3_hex: &str) -> bool {
                blake3_hex == "abc"
            }
        }
        let sink = LibrarySink::new("/nowhere").with_known_content(Arc::new(Known));
        assert!(sink.has_content("abc") && !sink.has_content("def"));
        assert!(sink.has_file("abc", 3) && !sink.has_file("def", 3));
        assert!(!LibrarySink::new("/nowhere").has_content("abc"));
    }
}
