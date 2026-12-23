use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use log::{debug, warn};
use serde::{Deserialize, Serialize};

/// Folder inside the output folder that keeps one journal per run.
pub const JOURNAL_FOLDER: &str = ".photo-organizer";
const JOURNAL_EXTENSION: &str = "jsonl";
const UNDONE_SUFFIX: &str = ".undone";
const PARTIAL_SUFFIX: &str = ".organize-partial";

#[derive(Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum TransferMode {
    /// The source is removed after the file is safely at the target.
    Move,
    /// The source stays; undo removes the copy.
    Copy,
}

/// One file to place: `source` goes to `target`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct Transfer {
    pub source: PathBuf,
    pub target: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct JournalLine {
    mode: TransferMode,
    source: PathBuf,
    target: PathBuf,
}

#[derive(Default, Debug)]
pub struct OrganizeReport {
    pub done: usize,
    pub errors: Vec<String>,
    /// Journal of this run, `None` when nothing was done.
    pub journal: Option<PathBuf>,
    pub stopped: bool,
}

/// Carries out transfers one by one and records each finished one in a new journal under `output_folder`,
/// so a crash in the middle still leaves an exact record for [`undo_journal`].
pub fn organize_files(
    transfers: &[Transfer],
    mode: TransferMode,
    output_folder: &Path,
    stop_flag: &Arc<AtomicBool>,
) -> OrganizeReport {
    organize_files_with(transfers, mode, output_folder, stop_flag, &mut |_| {})
}

/// [`organize_files`] that calls `on_done` after each transfer is finished and journaled, so a caller that
/// tracks files elsewhere (an index) can follow every move as it happens.
pub fn organize_files_with(
    transfers: &[Transfer],
    mode: TransferMode,
    output_folder: &Path,
    stop_flag: &Arc<AtomicBool>,
    on_done: &mut dyn FnMut(&Transfer),
) -> OrganizeReport {
    let mut report = OrganizeReport::default();
    let journal_path = new_journal_path(output_folder);
    let mut journal = match open_journal(&journal_path) {
        Ok(journal) => journal,
        Err(e) => {
            report.errors.push(format!(
                "Cannot create journal \"{}\": {e}",
                journal_path.to_string_lossy()
            ));
            return report;
        }
    };

    for transfer in transfers {
        if stop_flag.load(Ordering::Relaxed) {
            report.stopped = true;
            break;
        }
        // The journal folder was made above, so a missing output folder means the drive was unplugged. Going
        // on would fail every remaining file, or worse, make the folders again somewhere else.
        if !output_folder.is_dir() {
            report.errors.push(format!(
                "Output folder \"{}\" is no longer reachable, stopped",
                output_folder.to_string_lossy()
            ));
            report.stopped = true;
            break;
        }
        match transfer_file(&transfer.source, &transfer.target, mode) {
            Ok(()) => {
                report.done += 1;
                let line = JournalLine {
                    mode,
                    source: transfer.source.clone(),
                    target: transfer.target.clone(),
                };
                if let Err(e) = append_line(&mut journal, &line) {
                    report.errors.push(format!("Cannot write journal: {e}"));
                }
                on_done(transfer);
            }
            Err(e) => report.errors.push(e),
        }
    }

    if report.done == 0 {
        if let Err(e) = fs::remove_file(&journal_path) {
            debug!("Cannot remove empty journal: {e}");
        }
    } else {
        report.journal = Some(journal_path);
    }
    report
}

/// Reverts a journal from the last file to the first. A file changed or missing since the run is left alone and
/// reported. When everything is reverted the journal is renamed so it is not offered again.
pub fn undo_journal(journal_path: &Path) -> OrganizeReport {
    undo_journal_with(journal_path, &mut |_| {})
}

/// [`undo_journal`] that calls `on_reverted` with each journal entry right after it is reverted.
pub fn undo_journal_with(journal_path: &Path, on_reverted: &mut dyn FnMut(&Transfer)) -> OrganizeReport {
    let mut report = OrganizeReport::default();
    let lines = match read_journal(journal_path) {
        Ok(lines) => lines,
        Err(e) => {
            report.errors.push(format!(
                "Cannot read journal \"{}\": {e}",
                journal_path.to_string_lossy()
            ));
            return report;
        }
    };

    let output_folder = journal_path.parent().and_then(Path::parent);
    for line in lines.iter().rev() {
        // A journal is a file on the drive anyone could have edited: it may only move files of its own folder.
        if output_folder.is_some_and(|folder| !is_inside(&line.target, folder)) {
            report.errors.push(describe(
                &line.source,
                &line.target,
                "target is outside the organized folder",
            ));
            continue;
        }
        let result = if already_reverted(line) {
            Ok(())
        } else {
            match line.mode {
                TransferMode::Move => transfer_file(&line.target, &line.source, TransferMode::Move),
                TransferMode::Copy => remove_copy(&line.source, &line.target),
            }
        };
        match result {
            Ok(()) => {
                report.done += 1;
                if let Some(output_folder) = output_folder {
                    remove_empty_folders_up_to(&line.target, output_folder);
                }
                on_reverted(&Transfer {
                    source: line.source.clone(),
                    target: line.target.clone(),
                });
            }
            Err(e) => report.errors.push(e),
        }
    }

    if report.errors.is_empty() {
        let mut undone = journal_path.as_os_str().to_owned();
        undone.push(UNDONE_SUFFIX);
        if let Err(e) = fs::rename(journal_path, &undone) {
            report.errors.push(format!("Cannot mark journal as undone: {e}"));
        }
    }
    report.journal = Some(journal_path.to_path_buf());
    report
}

/// True when an earlier undo that did not reach its end (a crash, a pulled drive) already reverted this entry:
/// the organized file is gone and, for a move, the original is back. Undoing again must not report it forever.
fn already_reverted(line: &JournalLine) -> bool {
    line.target.symlink_metadata().is_err() && (line.mode == TransferMode::Copy || line.source.is_file())
}

/// `path` lies below `folder`, judged by the names alone.
fn is_inside(path: &Path, folder: &Path) -> bool {
    path.starts_with(folder)
        && path != folder
        && !path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
}

/// The transfers recorded in a journal, oldest first, for a caller that wants to check them before an undo.
pub fn journal_transfers(journal_path: &Path) -> io::Result<Vec<Transfer>> {
    Ok(read_journal(journal_path)?
        .into_iter()
        .map(|line| Transfer {
            source: line.source,
            target: line.target,
        })
        .collect())
}

/// Newest journal in `output_folder` that was not undone yet.
pub fn latest_journal(output_folder: &Path) -> Option<PathBuf> {
    fs::read_dir(output_folder.join(JOURNAL_FOLDER))
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == JOURNAL_EXTENSION))
        .max()
}

/// Number of files recorded in a journal.
pub fn journal_len(journal_path: &Path) -> usize {
    read_journal(journal_path).map_or(0, |lines| lines.len())
}

fn new_journal_path(output_folder: &Path) -> PathBuf {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    output_folder
        .join(JOURNAL_FOLDER)
        .join(format!("journal-{:013}.{JOURNAL_EXTENSION}", now.as_millis()))
}

fn open_journal(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    OpenOptions::new().create_new(true).append(true).open(path)
}

fn append_line(journal: &mut File, line: &JournalLine) -> io::Result<()> {
    let mut text = serde_json::to_string(line).map_err(io::Error::other)?;
    text.push('\n');
    journal.write_all(text.as_bytes())?;
    journal.sync_data()
}

fn read_journal(path: &Path) -> io::Result<Vec<JournalLine>> {
    BufReader::new(File::open(path)?)
        .lines()
        .filter(|line| line.as_ref().map_or(true, |l| !l.trim().is_empty()))
        .map(|line| serde_json::from_str(&line?).map_err(io::Error::other))
        .collect()
}

fn describe(source: &Path, target: &Path, error: impl std::fmt::Display) -> String {
    format!(
        "\"{}\" -> \"{}\": {error}",
        source.to_string_lossy(),
        target.to_string_lossy()
    )
}

/// Never overwrites: an existing target is an error, the caller plans free names.
fn transfer_file(source: &Path, target: &Path, mode: TransferMode) -> Result<(), String> {
    if !source.is_file() {
        return Err(describe(source, target, "source file is missing"));
    }
    if target.exists() {
        return Err(describe(source, target, "target already exists"));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| describe(source, target, e))?;
    }
    if mode == TransferMode::Move {
        match fs::rename(source, target) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::CrossesDevices => {}
            Err(e) => return Err(describe(source, target, e)),
        }
    }
    copy_verified(source, target)?;
    if mode == TransferMode::Move {
        fs::remove_file(source)
            .map_err(|e| describe(source, target, format!("copied, but source not removed: {e}")))?;
    }
    Ok(())
}

/// Copies through a temporary name and keeps the copy only when its bytes match the source.
fn copy_verified(source: &Path, target: &Path) -> Result<(), String> {
    let mut partial = target.as_os_str().to_owned();
    partial.push(PARTIAL_SUFFIX);
    let partial = PathBuf::from(partial);

    let result = (|| {
        fs::copy(source, &partial).map_err(|e| e.to_string())?;
        if let Ok(modified) = fs::metadata(source).and_then(|m| m.modified())
            && let Err(e) = File::options()
                .write(true)
                .open(&partial)
                .and_then(|f| f.set_modified(modified))
        {
            warn!("Cannot keep modification time of \"{}\": {e}", target.to_string_lossy());
        }
        if !files_have_same_content(source, &partial) {
            return Err("copy differs from source".to_string());
        }
        if target.exists() {
            return Err("target already exists".to_string());
        }
        fs::rename(&partial, target).map_err(|e| e.to_string())
    })();

    if result.is_err()
        && partial.exists()
        && let Err(e) = fs::remove_file(&partial)
    {
        warn!("Cannot remove partial copy \"{}\": {e}", partial.to_string_lossy());
    }
    result.map_err(|e| describe(source, target, e))
}

fn remove_copy(source: &Path, target: &Path) -> Result<(), String> {
    if !target.is_file() {
        return Err(describe(source, target, "copy is already gone"));
    }
    if source.is_file() && !files_have_same_content(source, target) {
        return Err(describe(
            source,
            target,
            "copy was changed after organizing, left in place",
        ));
    }
    fs::remove_file(target).map_err(|e| describe(source, target, e))
}

/// Removes the now empty dated folders that held `file`, never `stop_at` itself.
fn remove_empty_folders_up_to(file: &Path, stop_at: &Path) {
    for folder in file.ancestors().skip(1) {
        if folder == stop_at || !folder.starts_with(stop_at) || fs::remove_dir(folder).is_err() {
            break;
        }
    }
}

/// Same size and same BLAKE3 hash.
pub fn files_have_same_content(first: &Path, second: &Path) -> bool {
    let size = |path: &Path| fs::metadata(path).map(|m| m.len()).ok();
    match (size(first), size(second)) {
        (Some(a), Some(b)) if a == b => {}
        _ => return false,
    }
    let hash = |path: &Path| -> Option<blake3::Hash> {
        let mut hasher = blake3::Hasher::new();
        hasher.update_reader(File::open(path).ok()?).ok()?;
        Some(hasher.finalize())
    };
    matches!((hash(first), hash(second)), (Some(a), Some(b)) if a == b)
}
