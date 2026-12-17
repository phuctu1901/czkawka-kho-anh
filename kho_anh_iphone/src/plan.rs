//! Decides, from metadata alone, which device files are new and where they would go.

use std::path::Path;

use chrono::NaiveDateTime;

use crate::{
    DeviceItem, ImportPlan, ItemKind, LibraryIndex, PhoneError,
    dates::{dated_folder, format_taken_at, local_from_unix},
    group::{group_items, primary},
    journal::ImportedBefore,
};

/// Space kept free on the destination on top of the bytes to import.
pub const FREE_SPACE_RESERVE: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Will be downloaded; the BLAKE3 check after the download has the last word.
    New,
    /// The index, or a file of that name and size in the target folder, says the library has it.
    InLibrary,
    /// An earlier import journaled it and the file is still in place.
    ImportedBefore,
    /// Not media (or a sidecar while sidecars are off); never counted.
    Ignored,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedItem {
    pub item: DeviceItem,
    pub decision: Decision,
}

/// Files that stay together: same `<YYYY>/<MM>` folder, same stem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedGroup {
    pub members: Vec<PlannedItem>,
    /// Device capture date of the leading member, local time; EXIF may refine it after the download.
    pub taken_at: Option<NaiveDateTime>,
}

impl PlannedGroup {
    pub fn new_members(&self) -> impl Iterator<Item = &DeviceItem> {
        self.members
            .iter()
            .filter(|member| member.decision == Decision::New)
            .map(|member| &member.item)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailedPlan {
    pub summary: ImportPlan,
    pub groups: Vec<PlannedGroup>,
}

impl DetailedPlan {
    /// Free bytes the destination must have before the import starts.
    pub fn bytes_needed(&self) -> u64 {
        self.summary.new_bytes.saturating_add(FREE_SPACE_RESERVE)
    }

    pub fn has_enough_space(&self) -> bool {
        self.summary.new_items == 0 || self.summary.free_bytes >= self.bytes_needed()
    }
}

/// Plans an import of `items` into `destination`. Reads the import journals of the destination and looks for
/// files of the same name there; writes nothing.
pub fn plan_import(
    device_id: &str,
    items: Vec<DeviceItem>,
    index: &dyn LibraryIndex,
    destination: &Path,
    free_bytes: u64,
    include_sidecars: bool,
) -> Result<DetailedPlan, PhoneError> {
    let imported = ImportedBefore::load(destination)?;
    let planner = Planner {
        index,
        imported: &imported,
        destination,
        include_sidecars,
    };
    let grouped = group_items(&items);
    let mut slots: Vec<Option<DeviceItem>> = items.into_iter().map(Some).collect();
    let groups: Vec<PlannedGroup> = grouped
        .into_iter()
        .map(|indexes| {
            let members: Vec<DeviceItem> = indexes
                .into_iter()
                .filter_map(|index| slots.get_mut(index).and_then(Option::take))
                .collect();
            planner.plan_group(members)
        })
        .collect();

    let decisions = || groups.iter().flat_map(|group| &group.members);
    let count = |wanted: &[Decision]| decisions().filter(|member| wanted.contains(&member.decision)).count();
    let summary = ImportPlan {
        device_id: device_id.to_string(),
        total: count(&[Decision::New, Decision::InLibrary, Decision::ImportedBefore]),
        new_items: count(&[Decision::New]),
        new_bytes: groups
            .iter()
            .flat_map(PlannedGroup::new_members)
            .map(|item| item.size)
            .sum(),
        already_in_library: count(&[Decision::InLibrary, Decision::ImportedBefore]),
        destination: destination.to_string_lossy().into_owned(),
        free_bytes,
    };
    Ok(DetailedPlan { summary, groups })
}

struct Planner<'a> {
    index: &'a dyn LibraryIndex,
    imported: &'a ImportedBefore,
    destination: &'a Path,
    include_sidecars: bool,
}

fn device_date(item: &DeviceItem) -> Option<NaiveDateTime> {
    item.created.or(item.modified).and_then(local_from_unix)
}

impl Planner<'_> {
    fn plan_group(&self, members: Vec<DeviceItem>) -> PlannedGroup {
        let taken_at = primary(&members)
            .and_then(device_date)
            .or_else(|| members.iter().find_map(device_date));
        let members = members
            .into_iter()
            .map(|item| PlannedItem {
                decision: self.decide(&item, taken_at),
                item,
            })
            .collect();
        PlannedGroup { members, taken_at }
    }

    fn decide(&self, item: &DeviceItem, group_date: Option<NaiveDateTime>) -> Decision {
        let wanted = match item.kind {
            ItemKind::Image | ItemKind::Video => true,
            ItemKind::Sidecar => self.include_sidecars,
            ItemKind::Other => false,
        };
        if !wanted {
            return Decision::Ignored;
        }
        if self.imported.contains(item, self.destination) {
            return Decision::ImportedBefore;
        }
        let in_index = self.index.has_name_size(&item.name.to_lowercase(), item.size)
            || device_date(item).is_some_and(|date| self.index.has_date_size(&format_taken_at(date), item.size));
        if in_index || self.target_holds_same_size(item, group_date) {
            return Decision::InLibrary;
        }
        Decision::New
    }

    fn target_holds_same_size(&self, item: &DeviceItem, group_date: Option<NaiveDateTime>) -> bool {
        let target = self.destination.join(dated_folder(group_date)).join(&item.name);
        std::fs::metadata(target).is_ok_and(|metadata| metadata.is_file() && metadata.len() == item.size)
    }
}
