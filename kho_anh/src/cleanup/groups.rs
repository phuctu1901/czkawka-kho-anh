//! Reading stored groups for the UI and choosing which asset of a group to keep.

use std::{cmp::Reverse, collections::HashSet, path::Path, sync::LazyLock};

use czkawka_core::tools::broken_files::good_copy::normalized_stem;
use regex::Regex;

use super::types::{
    BrokenFilter, BrokenItemsPage, CleanupTool, DuplicateGroup, DuplicateGroupsPage, IgnoredGroups, SimilarAsset,
    SimilarGroup, SimilarGroupsPage,
};
use crate::{
    db::{Member, StoredGroup},
    error::{KhoError, KhoResult},
    library::Library,
};

/// Names such as `0a1b2c3d-1111-2222-3333-444455556666.jpg`, given by Immich to uploaded files.
static UUID_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("(?i)^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").expect("valid regex")
});

/// `IMG_1 (2).jpg`, `IMG_1 - Copy.jpg`: the name says it is a copy of another file.
fn is_copy_name(file_name: &str) -> bool {
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(|stem| stem.trim().to_lowercase());
    normalized_stem(path) != stem
}

/// The member worth keeping: in an album or a favorite, then with a date from EXIF, then the larger picture
/// and file, then a name that is not a copy and is shortest, then a name that is not a generated UUID.
pub(super) fn suggested_keep(members: &[Member]) -> i64 {
    members
        .iter()
        .max_by_key(|member| {
            let asset = &member.asset;
            (
                asset.in_albums > 0 || asset.summary.favorite,
                member.has_exif_date,
                u64::from(asset.summary.width) * u64::from(asset.summary.height),
                asset.size,
                !is_copy_name(&asset.file_name),
                Reverse(asset.file_name.chars().count()),
                !UUID_NAME.is_match(&asset.file_name),
                Reverse(asset.summary.id),
            )
        })
        .map_or(0, |member| member.asset.summary.id)
}

fn duplicate_group(group: StoredGroup) -> DuplicateGroup {
    DuplicateGroup {
        id: group.id,
        size: group.size,
        suggested_keep_id: suggested_keep(&group.members),
        wasted_bytes: group.size * (group.members.len() as i64 - 1),
        assets: group.members.into_iter().map(|member| member.asset).collect(),
    }
}

fn similar_group(group: StoredGroup) -> SimilarGroup {
    SimilarGroup {
        id: group.id,
        suggested_keep_id: suggested_keep(&group.members),
        assets: group
            .members
            .into_iter()
            .map(|member| SimilarAsset {
                asset: member.asset,
                distance: member.distance,
            })
            .collect(),
    }
}

impl Library {
    /// Duplicate groups, the ones wasting most space first.
    pub fn duplicate_groups(&self, offset: u32, limit: u32) -> KhoResult<DuplicateGroupsPage> {
        let (total, wasted_bytes) = self.db.cleanup_group_totals(CleanupTool::Duplicates)?;
        let groups = self.db.cleanup_group_page(CleanupTool::Duplicates, offset, limit)?;
        Ok(DuplicateGroupsPage {
            total,
            wasted_bytes,
            groups: groups.into_iter().map(duplicate_group).collect(),
        })
    }

    /// Groups of similar pictures, the largest first.
    pub fn similar_groups(&self, offset: u32, limit: u32) -> KhoResult<SimilarGroupsPage> {
        let (total, _) = self.db.cleanup_group_totals(CleanupTool::Similar)?;
        let groups = self.db.cleanup_group_page(CleanupTool::Similar, offset, limit)?;
        Ok(SimilarGroupsPage {
            total,
            groups: groups.into_iter().map(similar_group).collect(),
        })
    }

    /// `total` and `with_good_copy` count every listed picture whatever the `filter`.
    pub fn broken_items(&self, offset: u32, limit: u32, filter: Option<BrokenFilter>) -> KhoResult<BrokenItemsPage> {
        let (total, with_good_copy) = self.db.broken_totals()?;
        Ok(BrokenItemsPage {
            total,
            with_good_copy,
            items: self.db.broken_page(offset, limit, filter)?,
        })
    }

    /// What is safe to trash in one go: every asset of every group of `tool` except the suggested keep, and for
    /// broken pictures the ones with a reliable good copy.
    pub fn cleanup_select_extras(&self, tool: CleanupTool) -> KhoResult<Vec<i64>> {
        match tool {
            CleanupTool::Duplicates | CleanupTool::Similar => {}
            CleanupTool::Broken => return self.db.broken_with_reliable_copy(),
            CleanupTool::Organize => {
                return Err(KhoError::Message("Sắp xếp thư mục không có gì để chọn xoá".to_string()));
            }
        }
        let mut extras: Vec<i64> = Vec::new();
        for group in self.db.cleanup_groups(tool, false)? {
            let keep = suggested_keep(&group.members);
            extras.extend(
                group
                    .members
                    .iter()
                    .map(|member| member.asset.summary.id)
                    .filter(|id| *id != keep),
            );
        }
        // Each id once, in a stable order.
        extras.sort_unstable();
        extras.dedup();
        Ok(extras)
    }

    pub fn cleanup_ignore_group(&self, tool: CleanupTool, group_id: i64) -> KhoResult<()> {
        self.db.ignore_cleanup_group(tool, group_id)
    }

    /// Brings a dismissed group back into the list of `tool`.
    pub fn cleanup_unignore_group(&self, tool: CleanupTool, group_id: i64) -> KhoResult<()> {
        self.db.unignore_cleanup_group(tool, group_id)
    }

    /// The groups the user dismissed, in the shape of the tool's group list (all of them, `total` counts them).
    pub fn cleanup_ignored_groups(&self, tool: CleanupTool) -> KhoResult<IgnoredGroups> {
        let groups = match tool {
            CleanupTool::Duplicates | CleanupTool::Similar => self.db.ignored_cleanup_groups(tool)?,
            CleanupTool::Broken | CleanupTool::Organize => {
                return Err(KhoError::Message("Công cụ này không có nhóm nào để bỏ qua".to_string()));
            }
        };
        let total = groups.len() as i64;
        Ok(if tool == CleanupTool::Duplicates {
            let groups: Vec<DuplicateGroup> = groups.into_iter().map(duplicate_group).collect();
            IgnoredGroups::Duplicates(DuplicateGroupsPage {
                total,
                wasted_bytes: groups.iter().map(|group| group.wasted_bytes).sum(),
                groups,
            })
        } else {
            IgnoredGroups::Similar(SimilarGroupsPage {
                total,
                groups: groups.into_iter().map(similar_group).collect(),
            })
        })
    }

    /// Moves `ids` to the app trash unless that would empty a duplicate or similar group: the tools exist to
    /// remove extra copies, never the last one.
    pub fn cleanup_trash(&self, tool: CleanupTool, ids: &[i64]) -> KhoResult<()> {
        if matches!(tool, CleanupTool::Duplicates | CleanupTool::Similar) {
            let chosen: HashSet<i64> = ids.iter().copied().collect();
            let emptied = self
                .db
                .cleanup_groups(tool, true)?
                .into_iter()
                .filter(|group| {
                    group
                        .members
                        .iter()
                        .all(|member| chosen.contains(&member.asset.summary.id))
                })
                .count();
            if emptied > 0 {
                return Err(KhoError::Message(format!(
                    "Không xoá: {emptied} nhóm sẽ mất toàn bộ ảnh. Hãy giữ lại ít nhất một ảnh trong mỗi nhóm."
                )));
            }
        }
        self.db.trash_assets(ids)
    }
}
