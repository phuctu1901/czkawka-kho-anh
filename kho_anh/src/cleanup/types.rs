//! Cleanup types shared with the frontend, see the cleanup API contract (camelCase JSON).

use serde::{Deserialize, Serialize};

use crate::model::AssetSummary;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum CleanupTool {
    Duplicates,
    Similar,
    Broken,
    Organize,
}

impl CleanupTool {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Duplicates => "duplicates",
            Self::Similar => "similar",
            Self::Broken => "broken",
            Self::Organize => "organize",
        }
    }
}

#[derive(Deserialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Similarity {
    Strict,
    #[default]
    Normal,
    Loose,
}

#[derive(Deserialize, Clone, Copy, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct CleanupOptions {
    pub similarity: Option<Similarity>,
}

/// When each tool last ran to the end, local wall-clock time.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct FinishedAt {
    pub duplicates: Option<String>,
    pub similar: Option<String>,
    pub broken: Option<String>,
    pub organize: Option<String>,
}

impl FinishedAt {
    pub const fn slot(&mut self, tool: CleanupTool) -> &mut Option<String> {
        match tool {
            CleanupTool::Duplicates => &mut self.duplicates,
            CleanupTool::Similar => &mut self.similar,
            CleanupTool::Broken => &mut self.broken,
            CleanupTool::Organize => &mut self.organize,
        }
    }
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CleanupStatus {
    pub running: bool,
    pub tool: Option<CleanupTool>,
    /// `idle`, `hashing`, `grouping`, `checking`, `matching`, `moving` or `undoing`.
    pub stage: &'static str,
    pub done: u64,
    pub total: u64,
    /// Bytes read from the library drive, for stages that read whole files; 0 otherwise.
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub skipped_offline: u64,
    /// What went wrong in the last job, at most [`super::MAX_STATUS_ERRORS`] lines of `error_count`.
    pub errors: Vec<String>,
    pub error_count: u64,
    /// One line for the user when the last job failed or left files out, set when it ends.
    pub last_error: Option<String>,
    /// The last job was stopped before it finished.
    pub stopped: bool,
    pub finished_at: FinishedAt,
}

impl Default for CleanupStatus {
    fn default() -> Self {
        Self {
            running: false,
            tool: None,
            stage: "idle",
            done: 0,
            total: 0,
            done_bytes: 0,
            total_bytes: 0,
            skipped_offline: 0,
            errors: Vec::new(),
            error_count: 0,
            last_error: None,
            stopped: false,
            finished_at: FinishedAt::default(),
        }
    }
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GroupAsset {
    #[serde(flatten)]
    pub summary: AssetSummary,
    pub path: String,
    pub file_name: String,
    pub size: i64,
    pub in_albums: i64,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub id: i64,
    pub size: i64,
    pub assets: Vec<GroupAsset>,
    pub suggested_keep_id: i64,
    pub wasted_bytes: i64,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroupsPage {
    pub total: i64,
    pub wasted_bytes: i64,
    pub groups: Vec<DuplicateGroup>,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SimilarAsset {
    #[serde(flatten)]
    pub asset: GroupAsset,
    pub distance: u32,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SimilarGroup {
    pub id: i64,
    pub assets: Vec<SimilarAsset>,
    pub suggested_keep_id: i64,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SimilarGroupsPage {
    pub total: i64,
    pub groups: Vec<SimilarGroup>,
}

/// Result of `cleanup_ignored_groups`: the page type of the tool asked for, serialized as that page.
#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(untagged)]
pub enum IgnoredGroups {
    Duplicates(DuplicateGroupsPage),
    Similar(SimilarGroupsPage),
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum MatchedBy {
    NameAndSize,
    Name,
    Size,
}

impl MatchedBy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NameAndSize => "nameAndSize",
            Self::Name => "name",
            Self::Size => "size",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "nameAndSize" => Some(Self::NameAndSize),
            "name" => Some(Self::Name),
            "size" => Some(Self::Size),
            _ => None,
        }
    }

    /// Strong enough to trash the broken file without looking at both.
    pub const fn reliable(self) -> bool {
        matches!(self, Self::NameAndSize | Self::Name)
    }
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoodCopy {
    pub asset_id: Option<i64>,
    pub path: String,
    pub matched_by: MatchedBy,
    pub reliable: bool,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BrokenItem {
    pub asset: GroupAsset,
    pub error: String,
    pub good_copy: Option<GoodCopy>,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BrokenItemsPage {
    pub total: i64,
    pub with_good_copy: i64,
    pub items: Vec<BrokenItem>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum BrokenFilter {
    WithGoodCopy,
    WithoutGoodCopy,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum OrganizeLayout {
    Year,
    YearMonth,
    YearMonthDay,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeOptions {
    pub layout: OrganizeLayout,
    /// `None` = the first library root.
    pub root: Option<String>,
    pub undated_folder: String,
    pub include_videos: bool,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeItem {
    pub id: i64,
    pub from: String,
    pub to: String,
    pub date_source: Option<String>,
}

#[derive(Serialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OrganizePlan {
    pub to_move: u64,
    pub already_in_place: u64,
    /// Files among `to_move` that go to the undated folder.
    pub undated: u64,
    pub conflicts_renamed: u64,
    pub bytes: u64,
    /// Files left where they are because an identical file already has their target name.
    pub identical_skipped: u64,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeRecord {
    pub id: i64,
    pub started_at: String,
    pub moved: u64,
    pub undone: bool,
    pub root: String,
}

#[derive(Serialize, Clone, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeUndoResult {
    pub moved: u64,
    pub errors: Vec<String>,
}

/// The plan the user last looked at, computed again from the index as it is now.
#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeLastPlan {
    pub options: OrganizeOptions,
    pub plan: OrganizePlan,
}
