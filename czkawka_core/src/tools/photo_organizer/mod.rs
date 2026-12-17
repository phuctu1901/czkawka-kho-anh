pub mod apply;
pub mod core;
pub mod date;
#[cfg(test)]
mod tests;
pub mod traits;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Serialize;

use crate::{
    common::{tool_data::CommonToolData, traits::ResultEntry},
    tools::photo_organizer::date::{DateSource, TakenDate},
};

/// Folder tree built under the output folder.
#[derive(Copy, Clone, PartialEq, Eq, Serialize, Debug, Default)]
pub enum FolderLayout {
    /// `2016/`
    Year,
    /// `2016/02/`
    #[default]
    YearMonth,
    /// `2016/02/09/`
    YearMonthDay,
}

/// What happens to a file when the plan is carried out.
#[derive(Copy, Clone, PartialEq, Eq, Serialize, Debug)]
pub enum PlannedAction {
    /// The file goes to `target`.
    Transfer,
    /// A file with identical bytes is already at `target`; the source is a leftover copy.
    AlreadyAtTarget,
}

#[derive(Clone, Serialize, Debug)]
pub struct OrganizeEntry {
    pub path: PathBuf,
    pub modified_date: u64,
    pub size: u64,
    /// `None` when no date was found; such files go to the undated folder.
    pub taken: Option<TakenDate>,
    pub date_source: Option<DateSource>,
    pub target: PathBuf,
    pub action: PlannedAction,
}

impl ResultEntry for OrganizeEntry {
    fn get_path(&self) -> &Path {
        &self.path
    }
    fn get_modified_date(&self) -> u64 {
        self.modified_date
    }
    fn get_size(&self) -> u64 {
        self.size
    }
}

#[derive(Default, Clone, Copy)]
pub struct Info {
    pub number_of_files_to_move: usize,
    pub number_of_undated_files: usize,
    pub number_of_files_already_at_target: usize,
    pub scanning_time: Duration,
}

#[derive(Clone, Debug)]
pub struct PhotoOrganizerParameters {
    /// Root of the organized library; may be one of the scanned folders.
    pub output_folder: PathBuf,
    pub layout: FolderLayout,
    pub include_videos: bool,
    /// The file modification time is often the copy time, so it is used only on request.
    pub use_modification_time: bool,
    /// Folder under the output for files without any date.
    pub undated_folder_name: String,
}

impl PhotoOrganizerParameters {
    pub fn new(output_folder: PathBuf) -> Self {
        Self {
            output_folder,
            layout: FolderLayout::default(),
            include_videos: true,
            use_modification_time: false,
            undated_folder_name: "Undated".to_string(),
        }
    }
}

/// Plans how to sort photos and videos into dated folders. Scanning never changes files;
/// [`apply::organize_files`] carries the plan out and writes a journal for [`apply::undo_journal`].
pub struct PhotoOrganizer {
    common_data: CommonToolData,
    information: Info,
    entries: Vec<OrganizeEntry>,
    params: PhotoOrganizerParameters,
}

impl PhotoOrganizer {
    pub const fn get_entries(&self) -> &Vec<OrganizeEntry> {
        &self.entries
    }

    pub const fn get_information(&self) -> Info {
        self.information
    }
}
