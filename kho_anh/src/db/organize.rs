//! Index reads and the in-place row update of the folder organizer.

use rusqlite::{OptionalExtension, params};

use super::Db;
use crate::{
    error::{KhoError, KhoResult},
    model::AssetKind,
    search::fold,
};

/// What the organizer needs to know about an indexed file below a library root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizeRow {
    pub id: i64,
    pub path: String,
    pub file_name: String,
    pub kind: AssetKind,
    pub size: u64,
    pub taken_at: Option<String>,
    pub date_source: Option<String>,
    pub blake3: Option<String>,
    pub trashed: bool,
    pub offline: bool,
    pub live_photo_video_id: Option<i64>,
    pub hidden_live_video: bool,
}

impl Db {
    /// Every indexed file inside `root`, sorted by path.
    pub fn organize_rows(&self, root: &str) -> KhoResult<Vec<OrganizeRow>> {
        let root = root.trim_end_matches('/');
        self.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, path, file_name, kind, size, taken_at, date_source, blake3, trashed_at IS NOT NULL, \
                 offline, live_photo_video_id, hidden_live_video FROM assets \
                 WHERE path >= ?1 AND path < ?2 ORDER BY path",
            )?;
            let rows = stmt.query_map(params![format!("{root}/"), format!("{root}0")], |row| {
                let kind: String = row.get(3)?;
                Ok(OrganizeRow {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    file_name: row.get(2)?,
                    kind: AssetKind::parse(&kind).unwrap_or(AssetKind::Image),
                    size: row.get::<_, i64>(4)? as u64,
                    taken_at: row.get(5)?,
                    date_source: row.get(6)?,
                    blake3: row.get(7)?,
                    trashed: row.get(8)?,
                    offline: row.get(9)?,
                    live_photo_video_id: row.get(10)?,
                    hidden_live_video: row.get(11)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Points the row at `old_path` to `new_path` (a file inside `root`) after the file was moved. Only what
    /// derives from the path changes: the id, and with it favorites, albums, faces, embeddings and cached
    /// thumbnails, stays. Returns the id, `None` when no row has `old_path`.
    pub fn move_asset(&self, old_path: &str, new_path: &str, root: &str) -> KhoResult<Option<i64>> {
        let path = std::path::Path::new(new_path);
        let part = |text: Option<&std::ffi::OsStr>| {
            text.and_then(|t| t.to_str())
                .map(str::to_string)
                .ok_or_else(|| KhoError::Message(format!("Đường dẫn không hợp lệ: {new_path}")))
        };
        let folder = part(path.parent().map(std::path::Path::as_os_str))?;
        let file_name = part(path.file_name())?;
        let stem_key = part(path.file_stem())?.to_lowercase();
        let relative_folder = folder
            .strip_prefix(root.trim_end_matches('/'))
            .map_or("", |inside| inside.trim_start_matches('/'));
        self.with(|conn| {
            let tx = conn.transaction()?;
            let known: Option<(i64, Option<String>, Option<String>)> = tx
                .query_row("SELECT id, make, model FROM assets WHERE path = ?", [old_path], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .optional()?;
            let Some((id, make, model)) = known else {
                return Ok(None);
            };
            // Same text as the scanner stores, so search finds the file by its new folder.
            let search_text = fold(&format!(
                "{relative_folder} {file_name} {} {}",
                make.as_deref().unwrap_or_default(),
                model.as_deref().unwrap_or_default()
            ));
            tx.execute(
                "UPDATE assets SET path = ?2, folder = ?3, file_name = ?4, stem_key = ?5, search_text = ?6 WHERE id = ?1",
                params![id, new_path, folder, file_name, stem_key, search_text],
            )?;
            tx.commit()?;
            Ok(Some(id))
        })
    }
}
