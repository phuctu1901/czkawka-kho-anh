//! Planning, applying and undoing an organize run, and the history read from its journals.

use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
    sync::{Arc, atomic::Ordering},
};

use czkawka_core::tools::photo_organizer::apply::{
    JOURNAL_FOLDER, Transfer, TransferMode, files_have_same_content, journal_len, journal_transfers,
    organize_files_with, undo_journal_with,
};

use super::plan::{Planned, plan};
use crate::{
    backup::BackupMoves,
    cleanup::{
        lock, message,
        types::{
            CleanupTool, OrganizeItem, OrganizeLastPlan, OrganizeOptions, OrganizePlan, OrganizeRecord,
            OrganizeUndoResult,
        },
    },
    error::{KhoError, KhoResult},
    library::Library,
};

const JOURNAL_PREFIX: &str = "journal-";
const JOURNAL_SUFFIX: &str = ".jsonl";
const UNDONE_SUFFIX: &str = ".jsonl.undone";

/// A journal of one run: `journal-<milliseconds since 1970>.jsonl`, with `.undone` appended once reverted.
struct Journal {
    id: i64,
    path: PathBuf,
    undone: bool,
}

fn journals(root: &str) -> Vec<Journal> {
    let Ok(entries) = fs::read_dir(Path::new(root).join(JOURNAL_FOLDER)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?.strip_prefix(JOURNAL_PREFIX)?;
            let (id, undone) = match name.strip_suffix(UNDONE_SUFFIX) {
                Some(id) => (id, true),
                None => (name.strip_suffix(JOURNAL_SUFFIX)?, false),
            };
            Some(Journal {
                id: id.parse().ok()?,
                path: entry.path(),
                undone,
            })
        })
        .collect()
}

fn local_time(unix_millis: i64) -> String {
    chrono::DateTime::from_timestamp_millis(unix_millis).map_or_default(|time| {
        time.with_timezone(&chrono::Local)
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string()
    })
}

/// A folder name directly below the root that the scanner will see.
fn check_undated_folder(name: &str) -> KhoResult<()> {
    let valid = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':']) && name == name.trim();
    if valid {
        Ok(())
    } else {
        Err(KhoError::Message(format!(
            "Tên thư mục cho ảnh không có ngày không hợp lệ: \"{name}\""
        )))
    }
}

/// The app only ever journals moves inside one library root. A journal that names anything else was edited
/// (it is a plain file on the drive) and is not carried out: undo would move files the app never touched.
fn check_journal(journal: &Path, root: &str) -> KhoResult<()> {
    let inside = |path: &Path| {
        path.starts_with(root)
            && path.components().all(|part| !matches!(part, Component::ParentDir))
            && crate::scan::is_visible(Path::new(root), path)
    };
    let transfers = journal_transfers(journal).map_err(|e| KhoError::io(journal, e))?;
    match transfers
        .iter()
        .find(|transfer| !inside(&transfer.source) || !inside(&transfer.target))
    {
        None => Ok(()),
        Some(transfer) => {
            log::error!(
                "Organize journal {} names a file outside {root}: {:?} -> {:?}",
                journal.display(),
                transfer.source,
                transfer.target
            );
            Err(message(
                "Nhật ký của lần sắp xếp này đã bị sửa (có tệp nằm ngoài thư mục thư viện) nên không hoàn tác được.",
            ))
        }
    }
}

/// Pictures whose wanted name is held by a file with the same bytes; they stay where they are.
fn identical_twins(planned: &Planned) -> HashSet<i64> {
    planned
        .moves
        .iter()
        .filter(|planned| {
            planned
                .twin
                .as_deref()
                .is_some_and(|twin| files_have_same_content(Path::new(&planned.item.from), Path::new(twin)))
        })
        .map(|planned| planned.item.id)
        .collect()
}

impl Library {
    /// The library root to organize: the first one, or `requested` when it is a root. It must be reachable.
    fn organize_root(&self, requested: Option<&str>) -> KhoResult<String> {
        let roots = self.db.roots()?;
        let root = match requested.map(|root| root.trim().trim_end_matches('/')) {
            None => roots.first().cloned().ok_or_else(|| {
                message("Chưa có thư mục thư viện nào. Hãy thêm thư mục thư viện trong Cài đặt trước.")
            })?,
            Some(requested) => roots
                .iter()
                .find(|root| root.trim_end_matches('/') == requested)
                .cloned()
                .ok_or_else(|| KhoError::Message(format!("Chỉ sắp xếp được một thư mục thư viện: {requested}")))?,
        };
        if !Path::new(&root).is_dir() {
            return Err(KhoError::Message(format!(
                "Không truy cập được thư mục thư viện {root} (ổ đĩa chưa được cắm?)"
            )));
        }
        Ok(root)
    }

    /// Computes the plan from the index and keeps it for [`Library::organize_apply`]. Touches no file.
    pub fn organize_plan(&self, options: &OrganizeOptions) -> KhoResult<OrganizePlan> {
        check_undated_folder(&options.undated_folder)?;
        let root = self.organize_root(options.root.as_deref())?;
        let planned = plan(&self.db.organize_rows(&root)?, &root, options);
        let summary = planned.summary;
        *lock(&self.cleanup.plan) = Some(planned);
        self.db.set_organize_options(Some(options))?;
        Ok(summary)
    }

    /// The plan the user last asked for and has not applied, computed again from the index as it is now, so it
    /// survives a restart and never describes files that have since been trashed, imported or moved. `None`
    /// when there is none or its library root cannot be reached.
    pub fn organize_last_plan(&self) -> KhoResult<Option<OrganizeLastPlan>> {
        let Some(options) = self.db.organize_options()? else {
            return Ok(None);
        };
        match self.organize_plan(&options) {
            Ok(plan) => Ok(Some(OrganizeLastPlan { options, plan })),
            Err(e) => {
                log::info!("The last organize plan cannot be shown: {e}");
                Ok(None)
            }
        }
    }

    pub fn organize_plan_items(&self, offset: usize, limit: usize) -> Vec<OrganizeItem> {
        lock(&self.cleanup.plan).as_ref().map_or_default(|planned| {
            planned
                .moves
                .iter()
                .skip(offset)
                .take(limit)
                .map(|planned| planned.item.clone())
                .collect()
        })
    }

    /// Why library files must not be moved now.
    fn organize_blocker(&self) -> Option<&'static str> {
        if self.running.load(Ordering::Acquire) {
            Some("Đang quét thư viện, hãy đợi quét xong rồi sắp xếp")
        } else if self.phone.is_running() {
            Some("Đang nhập ảnh từ iPhone, hãy đợi nhập xong rồi sắp xếp")
        } else if self.wifi.receiving() {
            Some("Điện thoại đang gửi ảnh qua Wi-Fi, hãy đợi xong rồi sắp xếp")
        } else if self.backup.is_running() {
            Some("Đang sao lưu lên Google Drive, hãy đợi xong hoặc dừng sao lưu rồi sắp xếp")
        } else if self.ml.is_running() {
            Some("Đang phân tích ảnh bằng AI, hãy đợi xong rồi sắp xếp")
        } else {
            None
        }
    }

    /// Takes the cleanup slot and shuts out everything else that reads or lists library files. The flag is
    /// raised before the others are looked at, and they look at it after raising theirs, so two starts at the
    /// same moment cannot both go on.
    pub(crate) fn begin_organize(&self, stage: &'static str) -> KhoResult<()> {
        self.begin_cleanup(CleanupTool::Organize, stage)?;
        self.cleanup.organizing.store(true, Ordering::Release);
        if let Some(reason) = self.organize_blocker() {
            self.end_cleanup(CleanupTool::Organize, &Ok(()), false);
            return Err(message(reason));
        }
        Ok(())
    }

    /// Applies the last plan in the background.
    pub fn organize_apply(self: &Arc<Self>) -> KhoResult<()> {
        let Some(planned) = lock(&self.cleanup.plan).clone() else {
            return Err(message("Chưa có kế hoạch sắp xếp. Hãy xem trước rồi mới áp dụng."));
        };
        self.organize_root(Some(&planned.root))?;
        self.begin_organize("moving")?;
        // A plan describes the library as it was; it is used once.
        *lock(&self.cleanup.plan) = None;
        if let Err(e) = self.db.set_organize_options(None) {
            log::warn!("Cannot forget the applied organize plan: {e}");
        }
        self.spawn_cleanup(CleanupTool::Organize, move |library| {
            library.run_organize(&planned);
            Ok(())
        })
    }

    /// Moves the planned files on the calling thread. Every finished move is journaled by the mover and then
    /// written to the index, so the two differ by at most one file if the app dies in between.
    pub(crate) fn run_organize(&self, planned: &Planned) {
        let identical = identical_twins(planned);
        let transfers: Vec<Transfer> = planned
            .moves
            .iter()
            .filter(|planned| {
                !identical.contains(&planned.item.id) && !planned.follows.is_some_and(|id| identical.contains(&id))
            })
            .map(|planned| Transfer {
                source: PathBuf::from(&planned.item.from),
                target: PathBuf::from(&planned.item.to),
            })
            .collect();
        let total_bytes = planned.moves.iter().map(|planned| planned.size).sum();
        self.cleanup.stage("moving", transfers.len() as u64, total_bytes);
        let mut backup = self.backup_moves();
        let mut moved = 0;
        let mut done_bytes = 0;
        let report = organize_files_with(
            &transfers,
            TransferMode::Move,
            Path::new(&planned.root),
            &self.cleanup.stop,
            &mut |transfer| {
                moved +=
                    u64::from(self.follow_move(&transfer.source, &transfer.target, &planned.root, backup.as_mut()));
                done_bytes += fs::metadata(&transfer.target).map_or(0, |metadata| metadata.len());
                self.cleanup.progress(moved, done_bytes);
                self.cleanup_wait_for_quiet();
            },
        );
        for error in report.errors {
            self.cleanup.add_error(error);
        }
        log::info!(
            "Organize: {} files moved, {} left as identical copies, journal {:?}",
            report.done,
            identical.len(),
            report.journal
        );
        self.backup_moves_done(backup);
    }

    /// Points the index row and the backup record of a file that went from `from` to `to` at its new place.
    /// The backup follows even when the index does not know the file: its state names what is on Drive.
    fn follow_move(&self, from: &Path, to: &Path, root: &str, backup: Option<&mut BackupMoves>) -> bool {
        let (Some(from), Some(to)) = (from.to_str(), to.to_str()) else {
            return false;
        };
        if let Some(backup) = backup {
            backup.note(from, to);
        }
        self.wifi_note_move(Path::new(from), Path::new(to));
        match self.db.move_asset(from, to, root) {
            Ok(Some(_)) => true,
            Ok(None) => {
                log::warn!("Organize moved {from}, which is not in the index");
                false
            }
            Err(e) => {
                self.cleanup
                    .add_error(format!("Không cập nhật được chỉ mục cho {to}: {e}"));
                false
            }
        }
    }

    /// Past organize runs of every reachable library root, newest first.
    pub fn organize_history(&self) -> KhoResult<Vec<OrganizeRecord>> {
        let mut records: Vec<OrganizeRecord> = Vec::new();
        for root in self.db.roots()? {
            records.extend(journals(&root).into_iter().map(|journal| OrganizeRecord {
                id: journal.id,
                started_at: local_time(journal.id),
                moved: journal_len(&journal.path) as u64,
                undone: journal.undone,
                root: root.clone(),
            }));
        }
        records.sort_by_key(|record| std::cmp::Reverse(record.id));
        Ok(records)
    }

    /// Moves the files of run `id` back and restores their index rows. A file changed or gone since the run
    /// is left alone and reported; the run then stays in the history as not undone.
    pub fn organize_undo(&self, id: i64) -> KhoResult<OrganizeUndoResult> {
        let found = self.db.roots()?.into_iter().find_map(|root| {
            let journal = journals(&root)
                .into_iter()
                .find(|journal| journal.id == id && !journal.undone)?;
            Some((root, journal))
        });
        let Some((root, journal)) = found else {
            return Err(KhoError::NotFound(format!(
                "lần sắp xếp #{id} (ổ đĩa chưa được cắm, hoặc đã hoàn tác?)"
            )));
        };
        check_journal(&journal.path, &root)?;
        self.begin_organize("undoing")?;
        let _activity = crate::activity::Activity::begin("Undoing a photo library reorganization");
        self.cleanup.stage("undoing", journal_len(&journal.path) as u64, 0);
        let mut backup = self.backup_moves();
        let mut restored = 0;
        let report = undo_journal_with(&journal.path, &mut |transfer| {
            restored += u64::from(self.follow_move(&transfer.target, &transfer.source, &root, backup.as_mut()));
            self.cleanup.progress(restored, 0);
        });
        self.backup_moves_done(backup);
        log::info!(
            "Organize run {id} undone: {} files moved back, {} errors",
            report.done,
            report.errors.len()
        );
        self.end_cleanup(CleanupTool::Organize, &Ok(()), false);
        Ok(OrganizeUndoResult {
            moved: report.done as u64,
            errors: report.errors,
        })
    }
}
