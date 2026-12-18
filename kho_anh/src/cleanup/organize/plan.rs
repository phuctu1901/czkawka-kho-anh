//! The organize plan: where every indexed file of a library root goes, decided from the index alone.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use czkawka_core::tools::photo_organizer::{
    FolderLayout, PhotoOrganizerParameters,
    core::{numbered, target_folder},
    date::TakenDate,
};

use crate::{
    cleanup::types::{OrganizeItem, OrganizeLayout, OrganizeOptions, OrganizePlan},
    db::OrganizeRow,
    model::AssetKind,
};

/// One file to move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlannedMove {
    pub item: OrganizeItem,
    pub size: u64,
    /// The picture this Live Photo video belongs to; the pair moves or stays together.
    pub follows: Option<i64>,
    /// A file of the same size that keeps the wanted name and whose content is not known yet. When it turns
    /// out identical the file is left where it is instead of getting a numbered name.
    pub twin: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Planned {
    pub root: String,
    pub moves: Vec<PlannedMove>,
    pub summary: OrganizePlan,
}

/// A picture or video with the Live Photo video that travels with it.
struct Unit<'a> {
    main: &'a OrganizeRow,
    video: Option<&'a OrganizeRow>,
    folder: PathBuf,
    undated: bool,
}

impl Unit<'_> {
    fn files(&self) -> impl Iterator<Item = &OrganizeRow> {
        std::iter::once(self.main).chain(self.video)
    }
}

/// The date the folder is built from. A year read from a folder name has no month or day (the index stores
/// January 1st for it), so such files go to the year folder.
fn taken_date(row: &OrganizeRow) -> Option<TakenDate> {
    let text = row.taken_at.as_deref()?;
    let year = text.get(..4)?.parse().ok()?;
    if row.date_source.as_deref() == Some("folderName") {
        return Some(TakenDate {
            year,
            month: None,
            day: None,
        });
    }
    Some(TakenDate {
        year,
        month: text.get(5..7).and_then(|month| month.parse().ok()),
        day: text.get(8..10).and_then(|day| day.parse().ok()),
    })
}

/// Paths compare without case: the library usually lives on exFAT or APFS, which treat `A.jpg` and `a.jpg`
/// as one file.
fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn organizer_parameters(root: &str, options: &OrganizeOptions) -> PhotoOrganizerParameters {
    PhotoOrganizerParameters {
        layout: match options.layout {
            OrganizeLayout::Year => FolderLayout::Year,
            OrganizeLayout::YearMonth => FolderLayout::YearMonth,
            OrganizeLayout::YearMonthDay => FolderLayout::YearMonthDay,
        },
        include_videos: options.include_videos,
        undated_folder_name: options.undated_folder.clone(),
        ..PhotoOrganizerParameters::new(PathBuf::from(root))
    }
}

/// Plans the moves for `rows`, every indexed file inside `root`. Trashed and offline files stay; so do
/// videos unless asked for, except the video of a Live Photo, which follows its picture.
pub(crate) fn plan(rows: &[OrganizeRow], root: &str, options: &OrganizeOptions) -> Planned {
    let parameters = organizer_parameters(root, options);
    let by_id: HashMap<i64, &OrganizeRow> = rows.iter().map(|row| (row.id, row)).collect();
    let by_path: HashMap<String, &OrganizeRow> = rows.iter().map(|row| (key(Path::new(&row.path)), row)).collect();
    let movable = |row: &OrganizeRow| !row.trashed && !row.offline;
    let mut summary = OrganizePlan::default();
    let mut units = Vec::new();
    for row in rows {
        if !movable(row) || row.hidden_live_video || (row.kind == AssetKind::Video && !options.include_videos) {
            continue;
        }
        let date = taken_date(row);
        let unit = Unit {
            main: row,
            video: row
                .live_photo_video_id
                .and_then(|id| by_id.get(&id).copied())
                .filter(|video| movable(video)),
            folder: target_folder(&parameters, date),
            undated: date.is_none(),
        };
        if unit
            .files()
            .all(|file| Path::new(&file.path).parent() == Some(unit.folder.as_path()))
        {
            summary.already_in_place += unit.files().count() as u64;
        } else {
            units.push(unit);
        }
    }
    let moving: HashSet<i64> = units.iter().flat_map(Unit::files).map(|file| file.id).collect();
    // A name is never reused, not even the one a moved file leaves behind: moves happen one by one.
    let mut taken: HashSet<String> = by_path.keys().cloned().collect();
    let mut moves = Vec::new();
    for unit in &units {
        place(unit, &by_path, &moving, &mut taken, &mut summary, &mut moves);
    }
    summary.to_move = moves.len() as u64;
    summary.bytes = moves.iter().map(|planned| planned.size).sum();
    Planned {
        root: root.to_string(),
        moves,
        summary,
    }
}

/// Gives the files of `unit` free names in its folder, numbered alike so a Live Photo stays a pair.
fn place(
    unit: &Unit<'_>,
    by_path: &HashMap<String, &OrganizeRow>,
    moving: &HashSet<i64>,
    taken: &mut HashSet<String>,
    summary: &mut OrganizePlan,
    moves: &mut Vec<PlannedMove>,
) {
    let mut twin = None;
    for counter in 1.. {
        let target = |file: &OrganizeRow| {
            let plain = unit.folder.join(&file.file_name);
            if counter == 1 { plain } else { numbered(&plain, counter) }
        };
        let main_target = target(unit.main);
        if let Some(occupant) = by_path.get(&key(&main_target))
            && !moving.contains(&occupant.id)
            && occupant.size == unit.main.size
        {
            match (&occupant.blake3, &unit.main.blake3) {
                (Some(theirs), Some(ours)) if theirs == ours => {
                    summary.identical_skipped += unit.files().count() as u64;
                    return;
                }
                (Some(_), Some(_)) => {}
                _ => twin = twin.or_else(|| Some(occupant.path.clone())),
            }
        }
        if unit.files().any(|file| taken.contains(&key(&target(file)))) {
            continue;
        }
        for file in unit.files() {
            let to = target(file);
            taken.insert(key(&to));
            let is_main = file.id == unit.main.id;
            moves.push(PlannedMove {
                item: OrganizeItem {
                    id: file.id,
                    from: file.path.clone(),
                    to: to.to_string_lossy().into_owned(),
                    date_source: unit.main.date_source.clone(),
                },
                size: file.size,
                follows: (!is_main).then_some(unit.main.id),
                twin: if is_main { twin.clone() } else { None },
            });
        }
        let files = unit.files().count() as u64;
        if unit.undated {
            summary.undated += files;
        }
        if counter > 1 {
            summary.conflicts_renamed += files;
        }
        return;
    }
}
