use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use crossbeam_channel::Sender;
use fun_time::fun_time;
use log::debug;
use rayon::prelude::*;

use crate::{
    common::{
        dir_traversal::{DirTraversalBuilder, DirTraversalResult},
        model::{FileEntry, ToolType, WorkContinueStatus},
        progress_data::{ProgressData, ToolStage},
        progress_stop_handler::{check_if_stop_received, prepare_thread_handler_common},
        tool_data::CommonToolData,
    },
    tools::photo_organizer::{
        FolderLayout, Info, OrganizeEntry, PhotoOrganizer, PhotoOrganizerParameters, PlannedAction,
        apply::files_have_same_content,
        date::{DateSource, TakenDate, find_taken_date},
    },
};

impl PhotoOrganizer {
    pub fn new(params: PhotoOrganizerParameters) -> Self {
        Self {
            common_data: CommonToolData::new(ToolType::PhotoOrganizer),
            information: Info::default(),
            entries: Vec::new(),
            params,
        }
    }

    #[fun_time(message = "collect_files", level = "debug")]
    pub(crate) fn collect_files(
        &self,
        stop_flag: &Arc<AtomicBool>,
        progress_sender: Option<&Sender<ProgressData>>,
    ) -> Option<Vec<FileEntry>> {
        let result = DirTraversalBuilder::new()
            .group_by(|_fe| ())
            .stop_flag(stop_flag)
            .progress_sender(progress_sender)
            .common_data(&self.common_data)
            .build()
            .run();

        match result {
            DirTraversalResult::SuccessFiles {
                grouped_file_entries, ..
            } => Some(grouped_file_entries.into_values().flatten().collect()),
            DirTraversalResult::Stopped => None,
        }
    }

    #[fun_time(message = "read_dates", level = "debug")]
    pub(crate) fn read_dates(
        &self,
        files: Vec<FileEntry>,
        stop_flag: &Arc<AtomicBool>,
        progress_sender: Option<&Sender<ProgressData>>,
    ) -> Option<Vec<(FileEntry, Option<(TakenDate, DateSource)>)>> {
        let progress_handler =
            prepare_thread_handler_common(progress_sender, ToolStage::PhotoOrganizerReadingDates, files.len(), 0);
        let use_modification_time = self.params.use_modification_time;
        let dated: Vec<_> = files
            .into_par_iter()
            .map(|file| {
                if check_if_stop_received(stop_flag) {
                    return None;
                }
                let taken = find_taken_date(&file.path, file.modified_date, use_modification_time);
                progress_handler.increase_items(1);
                Some((file, taken))
            })
            .while_some()
            .collect();
        progress_handler.join_thread();

        if check_if_stop_received(stop_flag) {
            None
        } else {
            Some(dated)
        }
    }

    /// Gives every file a free target path; the order is stable so the same scan gives the same plan.
    pub(crate) fn plan_targets(&mut self, mut dated: Vec<(FileEntry, Option<(TakenDate, DateSource)>)>) {
        dated.sort_by(|(a, _), (b, _)| a.path.cmp(&b.path));
        let planned: Vec<(FileEntry, Option<(TakenDate, DateSource)>, PathBuf)> = dated
            .into_iter()
            .filter_map(|(file, taken)| {
                let desired = target_folder(&self.params, taken.map(|(date, _)| date)).join(file.path.file_name()?);
                Some((file, taken, desired))
            })
            .collect();
        // Files already in place keep their names, so nothing may take them
        let staying: HashSet<PathBuf> = planned
            .iter()
            .filter(|(file, _, desired)| *desired == file.path)
            .map(|(file, _, _)| file.path.clone())
            .collect();
        let scanned: HashSet<&Path> = planned.iter().map(|(file, _, _)| file.path.as_path()).collect();
        let mut claimed = staying.clone();

        let mut entries = Vec::with_capacity(planned.len());
        for (file, taken, desired) in &planned {
            if staying.contains(&file.path) {
                continue;
            }
            let (target, action) = resolve_target(file, desired, &scanned, &staying, &mut claimed);
            entries.push(OrganizeEntry {
                path: file.path.clone(),
                modified_date: file.modified_date,
                size: file.size,
                taken: taken.map(|(date, _)| date),
                date_source: taken.map(|(_, source)| source),
                target,
                action,
            });
        }

        self.information.number_of_files_to_move =
            entries.iter().filter(|e| e.action == PlannedAction::Transfer).count();
        self.information.number_of_files_already_at_target = entries
            .iter()
            .filter(|e| e.action == PlannedAction::AlreadyAtTarget)
            .count();
        self.information.number_of_undated_files = entries.iter().filter(|e| e.taken.is_none()).count();
        debug!(
            "Planned {} transfers, {} leftovers, {} undated",
            self.information.number_of_files_to_move,
            self.information.number_of_files_already_at_target,
            self.information.number_of_undated_files
        );
        self.entries = entries;
    }
}

/// Dated folder of a file under the output folder, or the undated folder when no date is known.
pub fn target_folder(params: &PhotoOrganizerParameters, taken: Option<TakenDate>) -> PathBuf {
    let Some(date) = taken else {
        return params.output_folder.join(&params.undated_folder_name);
    };
    let mut folder = params.output_folder.join(format!("{:04}", date.year));
    let parts = match params.layout {
        FolderLayout::Year => [None, None],
        FolderLayout::YearMonth => [date.month, None],
        FolderLayout::YearMonthDay => [date.month, date.day],
    };
    for part in parts.into_iter().map_while(|part| part) {
        folder.push(format!("{part:02}"));
    }
    folder
}

/// A taken target gets a ` (n)` suffix. A target on disk that stays where it is and holds the same bytes
/// marks the source as a leftover copy.
fn resolve_target(
    file: &FileEntry,
    desired: &Path,
    scanned: &HashSet<&Path>,
    staying: &HashSet<PathBuf>,
    claimed: &mut HashSet<PathBuf>,
) -> (PathBuf, PlannedAction) {
    let mut counter = 1;
    let mut candidate = desired.to_path_buf();
    loop {
        let exists = candidate.exists();
        let stays = !scanned.contains(candidate.as_path()) || staying.contains(&candidate);
        if exists && stays && files_have_same_content(&file.path, &candidate) {
            return (candidate, PlannedAction::AlreadyAtTarget);
        }
        if !exists && !claimed.contains(&candidate) {
            claimed.insert(candidate.clone());
            return (candidate, PlannedAction::Transfer);
        }
        counter += 1;
        candidate = numbered(desired, counter);
    }
}

/// `name (counter).ext` next to `path`.
pub fn numbered(path: &Path, counter: u32) -> PathBuf {
    let stem = path.file_stem().map_or_default(|s| s.to_string_lossy().to_string());
    let name = match path.extension() {
        Some(extension) => format!("{stem} ({counter}).{}", extension.to_string_lossy()),
        None => format!("{stem} ({counter})"),
    };
    path.with_file_name(name)
}

pub(crate) fn wanted_extensions(include_videos: bool) -> Vec<&'static str> {
    let mut extensions: Vec<&str> = crate::common::image_extensions::IMAGE_EXTENSIONS.to_vec();
    if include_videos {
        extensions.extend_from_slice(crate::common::consts::VIDEO_FILES_EXTENSIONS);
    }
    extensions
}

pub(crate) fn search(
    organizer: &mut PhotoOrganizer,
    stop_flag: &Arc<AtomicBool>,
    progress_sender: Option<&Sender<ProgressData>>,
) -> WorkContinueStatus {
    let Some(files) = organizer.collect_files(stop_flag, progress_sender) else {
        return WorkContinueStatus::Stop;
    };
    let Some(dated) = organizer.read_dates(files, stop_flag, progress_sender) else {
        return WorkContinueStatus::Stop;
    };
    organizer.plan_targets(dated);
    WorkContinueStatus::Continue
}
