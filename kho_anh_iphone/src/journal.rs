//! One JSON-lines journal per import in `<destination>/.kho-anh-import/<import id>.jsonl`: a start line, then one
//! line per file, each flushed to disk before the file is moved into place. Journals drive history, undo and
//! resuming an interrupted import.

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, ErrorKind, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use log::warn;
use serde::{Deserialize, Serialize};

use crate::{DeviceItem, Failure, ImportRecord, PhoneError, fsutil};

/// Hidden folder inside the destination that holds journals and in-flight downloads.
pub const WORK_FOLDER: &str = ".kho-anh-import";
const JOURNAL_EXTENSION: &str = "jsonl";
const UNDONE_EXTENSION: &str = "undone";

/// A file an import placed, as journaled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedFile {
    /// Where it was placed, relative to the destination, `/` separated.
    pub path: String,
    /// Name on the device; the placed name differs when a ` (n)` suffix was needed.
    pub name: String,
    pub size: u64,
    pub blake3: String,
    pub taken_at: Option<String>,
    pub device_folder: String,
    pub device_created: Option<i64>,
}

impl ImportedFile {
    /// File name in the library, without folders.
    pub fn placed_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    pub fn absolute(&self, destination: &Path) -> PathBuf {
        destination.join(&self.path)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Line {
    #[serde(rename_all = "camelCase")]
    Start {
        import_id: u64,
        device_id: String,
        device_name: String,
        started_at: String,
    },
    File(ImportedFile),
}

/// Result of [`undo_import`], serialized as the `{ moved, errors }` of the API contract.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct UndoReport {
    pub moved: usize,
    pub errors: Vec<Failure>,
    /// The files that were removed, for the caller to drop from its index.
    #[serde(skip)]
    pub removed: Vec<PathBuf>,
}

pub(crate) struct Journal {
    file: File,
    path: PathBuf,
}

impl Journal {
    pub(crate) fn create(
        destination: &Path,
        import_id: u64,
        device_id: &str,
        device_name: &str,
        started_at: String,
    ) -> Result<Self, PhoneError> {
        let path = journal_path(destination, import_id);
        let file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&path)
            .map_err(|e| PhoneError::io(&path, e))?;
        let mut journal = Self { file, path };
        journal.write(&Line::Start {
            import_id,
            device_id: device_id.to_string(),
            device_name: device_name.to_string(),
            started_at,
        })?;
        Ok(journal)
    }

    pub(crate) fn append(&mut self, file: &ImportedFile) -> Result<(), PhoneError> {
        self.write(&Line::File(file.clone()))
    }

    fn write(&mut self, line: &Line) -> Result<(), PhoneError> {
        let mut text = serde_json::to_string(line).map_err(|e| PhoneError::io(&self.path, io::Error::other(e)))?;
        text.push('\n');
        self.file
            .write_all(text.as_bytes())
            .and_then(|()| self.file.sync_data())
            .map_err(|e| PhoneError::io(&self.path, e))
    }
}

fn journal_path(destination: &Path, import_id: u64) -> PathBuf {
    destination
        .join(WORK_FOLDER)
        .join(format!("{import_id}.{JOURNAL_EXTENSION}"))
}

fn undone_path(destination: &Path, import_id: u64) -> PathBuf {
    destination
        .join(WORK_FOLDER)
        .join(format!("{import_id}.{JOURNAL_EXTENSION}.{UNDONE_EXTENSION}"))
}

/// An id no journal or work folder of `destination` uses yet: the current time in milliseconds, bumped if taken.
pub(crate) fn new_import_id(destination: &Path) -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut id = now.as_millis() as u64;
    let work = destination.join(WORK_FOLDER);
    while journal_path(destination, id).exists()
        || undone_path(destination, id).exists()
        || work.join(id.to_string()).exists()
    {
        id += 1;
    }
    id
}

struct ParsedJournal {
    record: ImportRecord,
    files: Vec<ImportedFile>,
}

/// `(import id, undone)` for `1734428400000.jsonl` and `1734428400000.jsonl.undone`.
fn parse_journal_name(name: &str) -> Option<(u64, bool)> {
    let (rest, undone) = match name.strip_suffix(&format!(".{UNDONE_EXTENSION}")) {
        Some(rest) => (rest, true),
        None => (name, false),
    };
    let id = rest.strip_suffix(&format!(".{JOURNAL_EXTENSION}"))?.parse().ok()?;
    Some((id, undone))
}

fn read_journal(path: &Path, import_id: u64, undone: bool) -> Result<ParsedJournal, PhoneError> {
    let invalid = |message: String| PhoneError::Journal {
        path: path.to_path_buf(),
        message,
    };
    let reader = BufReader::new(File::open(path).map_err(|e| PhoneError::io(path, e))?);
    let lines: Vec<String> = reader
        .lines()
        .collect::<io::Result<_>>()
        .map_err(|e| PhoneError::io(path, e))?;
    let mut record = ImportRecord {
        id: import_id,
        device_name: String::new(),
        started_at: String::new(),
        file_count: 0,
        bytes: 0,
        undone,
    };
    let mut files = Vec::new();
    for (number, text) in lines.iter().enumerate() {
        if text.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Line>(text) {
            Ok(Line::Start {
                device_name,
                started_at,
                ..
            }) => {
                record.device_name = device_name;
                record.started_at = started_at;
            }
            Ok(Line::File(file)) => files.push(file),
            // A crash while appending leaves at most one torn line, at the end.
            Err(_) if number + 1 == lines.len() => warn!("Ignoring torn last line of {path:?}"),
            Err(e) => return Err(invalid(format!("line {}: {e}", number + 1))),
        }
    }
    record.file_count = files.len();
    record.bytes = files.iter().map(|file| file.size).sum();
    Ok(ParsedJournal { record, files })
}

fn read_all(destination: &Path) -> Result<Vec<ParsedJournal>, PhoneError> {
    let folder = destination.join(WORK_FOLDER);
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(PhoneError::io(&folder, e)),
    };
    let mut journals = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| PhoneError::io(&folder, e))?;
        let Some((id, undone)) = entry.file_name().to_str().and_then(parse_journal_name) else {
            continue;
        };
        match read_journal(&entry.path(), id, undone) {
            Ok(journal) => journals.push(journal),
            Err(e) => warn!("Skipping unreadable import journal: {e}"),
        }
    }
    journals.sort_by_key(|journal| std::cmp::Reverse(journal.record.id));
    Ok(journals)
}

/// Every import into `destination`, newest first, undone ones included.
pub fn list_imports(destination: &Path) -> Result<Vec<ImportRecord>, PhoneError> {
    Ok(read_all(destination)?
        .into_iter()
        .map(|journal| journal.record)
        .collect())
}

/// The files import `import_id` placed, in the order they were placed. Fails once the import was undone.
pub fn imported_files(destination: &Path, import_id: u64) -> Result<Vec<ImportedFile>, PhoneError> {
    let path = journal_path(destination, import_id);
    if !path.is_file() {
        return Err(PhoneError::ImportNotFound(import_id));
    }
    Ok(read_journal(&path, import_id, false)?.files)
}

/// Hands every file of an import to `remove` (the app moves it to the Trash), newest first. A file that is gone
/// is skipped; a file whose content changed since the import is left alone and reported. With no errors the
/// journal is marked undone, so the import is no longer offered and its files can be imported again.
pub fn undo_import(
    destination: &Path,
    import_id: u64,
    remove: &mut dyn FnMut(&Path) -> io::Result<()>,
) -> Result<UndoReport, PhoneError> {
    let files = imported_files(destination, import_id)?;
    let mut report = UndoReport::default();
    for file in files.iter().rev() {
        // A journal is a plain file on the drive: an entry may only name a file below its own destination.
        if !is_plain_relative(&file.path) {
            let outside = PhoneError::Journal {
                path: journal_path(destination, import_id),
                message: format!("entry {:?} is not inside the import folder", file.path),
            };
            report.errors.push(Failure::new(Some(file.placed_name()), &outside));
            continue;
        }
        let path = file.absolute(destination);
        if path.symlink_metadata().is_err() {
            continue;
        }
        if !fsutil::has_content(&path, file.size, &file.blake3) {
            let changed = PhoneError::ChangedAfterImport(path);
            report.errors.push(Failure::new(Some(file.placed_name()), &changed));
            continue;
        }
        match remove(&path) {
            Ok(()) => {
                report.moved += 1;
                report.removed.push(path);
            }
            Err(source) => {
                let error = PhoneError::Remove { path, source };
                report.errors.push(Failure::new(Some(file.placed_name()), &error));
            }
        }
    }
    if report.errors.is_empty() {
        let journal = journal_path(destination, import_id);
        // Reported, not returned: the files already removed must still reach the caller, which drops them
        // from its index. This is what happens when the drive is unplugged during the undo.
        if let Err(e) = fs::rename(&journal, undone_path(destination, import_id)) {
            report.errors.push(Failure::new(None, &PhoneError::io(&journal, e)));
        }
    }
    Ok(report)
}

/// A relative path made of plain names only: no `..`, no root.
fn is_plain_relative(path: &str) -> bool {
    let mut parts = Path::new(path).components().peekable();
    parts.peek().is_some() && parts.all(|part| matches!(part, std::path::Component::Normal(_)))
}

/// Device files earlier imports already placed, so an interrupted import resumes without downloading them again.
#[derive(Debug, Default)]
pub(crate) struct ImportedBefore {
    paths: HashMap<(String, u64, Option<i64>), String>,
}

impl ImportedBefore {
    pub(crate) fn load(destination: &Path) -> Result<Self, PhoneError> {
        let mut paths = HashMap::new();
        for journal in read_all(destination)? {
            if journal.record.undone {
                continue;
            }
            for file in journal.files {
                paths.insert((file.name.to_lowercase(), file.size, file.device_created), file.path);
            }
        }
        Ok(Self { paths })
    }

    /// Journaled and still in place with the journaled size.
    pub(crate) fn contains(&self, item: &DeviceItem, destination: &Path) -> bool {
        self.paths
            .get(&(item.name.to_lowercase(), item.size, item.created))
            .is_some_and(|path| fs::metadata(destination.join(path)).is_ok_and(|metadata| metadata.len() == item.size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(destination: &Path, relative: &str, bytes: &[u8]) -> ImportedFile {
        let path = destination.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        ImportedFile {
            path: relative.to_string(),
            name: Path::new(relative).file_name().unwrap().to_str().unwrap().to_string(),
            size: bytes.len() as u64,
            blake3: blake3::hash(bytes).to_hex().to_string(),
            taken_at: Some("2024-03-05T10:00:00".to_string()),
            device_folder: "DCIM/100APPLE".to_string(),
            device_created: Some(1),
        }
    }

    fn journal_with(destination: &Path, id: u64, files: &[ImportedFile]) {
        fs::create_dir_all(destination.join(WORK_FOLDER)).unwrap();
        let mut journal = Journal::create(destination, id, "dev", "Test iPhone", "2026-12-17T16:00:00".into()).unwrap();
        for file in files {
            journal.append(file).unwrap();
        }
    }

    #[test]
    fn history_lists_newest_first_with_totals() {
        let root = tempfile::tempdir().unwrap();
        let a = placed(root.path(), "2024/03/a.jpg", b"aaa");
        let b = placed(root.path(), "2024/03/b.jpg", b"bbbbb");
        journal_with(root.path(), 10, &[a.clone(), b]);
        journal_with(root.path(), 20, &[]);

        let history = list_imports(root.path()).unwrap();
        assert_eq!(history.iter().map(|record| record.id).collect::<Vec<_>>(), vec![20, 10]);
        let older = &history[1];
        assert_eq!(older.device_name, "Test iPhone");
        assert_eq!(older.started_at, "2026-12-17T16:00:00");
        assert_eq!((older.file_count, older.bytes, older.undone), (2, 8, false));
        assert_eq!(imported_files(root.path(), 10).unwrap()[0], a);
        assert_eq!(list_imports(&root.path().join("missing")).unwrap(), vec![]);
    }

    #[test]
    fn torn_last_line_is_ignored() {
        let root = tempfile::tempdir().unwrap();
        let a = placed(root.path(), "2024/03/a.jpg", b"aaa");
        journal_with(root.path(), 10, &[a]);
        let mut file = OpenOptions::new()
            .append(true)
            .open(journal_path(root.path(), 10))
            .unwrap();
        file.write_all(b"{\"kind\":\"file\",\"path\":\"2024/03/b").unwrap();
        assert_eq!(imported_files(root.path(), 10).unwrap().len(), 1);
    }

    #[test]
    fn undo_removes_untouched_files_and_marks_the_journal() {
        let root = tempfile::tempdir().unwrap();
        let a = placed(root.path(), "2024/03/a.jpg", b"aaa");
        let gone = placed(root.path(), "2024/03/gone.jpg", b"gone");
        fs::remove_file(gone.absolute(root.path())).unwrap();
        journal_with(root.path(), 10, &[a.clone(), gone]);

        let report = undo_import(root.path(), 10, &mut |path| fs::remove_file(path)).unwrap();
        assert_eq!((report.moved, report.errors.len()), (1, 0));
        assert_eq!(report.removed, vec![a.absolute(root.path())]);
        assert!(!a.absolute(root.path()).exists());
        assert!(list_imports(root.path()).unwrap()[0].undone);
        assert!(matches!(
            undo_import(root.path(), 10, &mut |path| fs::remove_file(path)),
            Err(PhoneError::ImportNotFound(10))
        ));
    }

    #[test]
    fn undo_leaves_changed_files_and_stays_pending() {
        let root = tempfile::tempdir().unwrap();
        let a = placed(root.path(), "2024/03/a.jpg", b"aaa");
        let b = placed(root.path(), "2024/03/b.jpg", b"bbb");
        journal_with(root.path(), 10, &[a.clone(), b.clone()]);
        fs::write(a.absolute(root.path()), b"xxx").unwrap();

        let report = undo_import(root.path(), 10, &mut |path| fs::remove_file(path)).unwrap();
        assert_eq!((report.moved, report.errors.len()), (1, 1));
        assert!(a.absolute(root.path()).exists());
        assert!(!b.absolute(root.path()).exists());
        assert!(!list_imports(root.path()).unwrap()[0].undone);
    }

    /// An edited journal must not make undo remove files outside the import folder.
    #[test]
    fn undo_refuses_entries_outside_the_import_folder() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("library");
        let outside = placed(root.path(), "tax.pdf", b"private");
        let absolute = outside.absolute(root.path()).to_str().unwrap().to_string();
        for path in ["../tax.pdf".to_string(), absolute, String::new()] {
            let _ = fs::remove_dir_all(destination.join(WORK_FOLDER));
            journal_with(
                &destination,
                10,
                &[ImportedFile {
                    path,
                    ..outside.clone()
                }],
            );
            let report = undo_import(&destination, 10, &mut |path| fs::remove_file(path)).unwrap();
            assert_eq!((report.moved, report.errors.len()), (0, 1));
            assert_eq!(report.errors[0].kind, crate::FailureKind::Journal);
            assert!(outside.absolute(root.path()).exists());
            assert!(!list_imports(&destination).unwrap()[0].undone);
        }
    }

    /// The drive goes away during the undo: the caller still learns which files were removed, so its index
    /// does not keep rows for them, and the failure is reported.
    #[test]
    fn undo_reports_removed_files_even_when_the_journal_cannot_be_closed() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("library");
        let a = placed(&destination, "2024/03/a.jpg", b"aaa");
        journal_with(&destination, 10, std::slice::from_ref(&a));
        let unplugged = root.path().join("unplugged");
        let report = undo_import(&destination, 10, &mut |path| {
            fs::remove_file(path)?;
            fs::rename(&destination, &unplugged)
        })
        .unwrap();
        assert_eq!((report.moved, report.errors.len()), (1, 1));
        assert_eq!(report.removed, vec![a.absolute(&destination)]);
    }

    #[test]
    fn earlier_imports_are_known_until_undone_or_removed() {
        let root = tempfile::tempdir().unwrap();
        let a = placed(root.path(), "2024/03/IMG_0001.HEIC", b"aaa");
        journal_with(root.path(), 10, std::slice::from_ref(&a));
        let item = DeviceItem {
            id: 1,
            name: "img_0001.heic".into(),
            size: 3,
            created: Some(1),
            modified: None,
            uti: None,
            folder: "DCIM/100APPLE".into(),
            kind: crate::ItemKind::Image,
            sidecar_of: None,
            paired_raw: None,
        };
        assert!(ImportedBefore::load(root.path()).unwrap().contains(&item, root.path()));
        let other_date = DeviceItem {
            created: Some(2),
            ..item.clone()
        };
        assert!(
            !ImportedBefore::load(root.path())
                .unwrap()
                .contains(&other_date, root.path())
        );

        fs::remove_file(a.absolute(root.path())).unwrap();
        assert!(!ImportedBefore::load(root.path()).unwrap().contains(&item, root.path()));
    }

    #[test]
    fn import_ids_do_not_collide() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(WORK_FOLDER)).unwrap();
        let first = new_import_id(root.path());
        journal_with(root.path(), first, &[]);
        fs::create_dir(root.path().join(WORK_FOLDER).join((first + 1).to_string())).unwrap();
        assert!(new_import_id(root.path()) >= first + 2);
    }
}
