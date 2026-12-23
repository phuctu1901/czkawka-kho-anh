//! One row per uploaded asset, keyed by the SHA-1 the Immich clients compare, plus the deletions the sync
//! stream has to report.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{Store, next_update_seq, now_wire};
use crate::ServerError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AssetRow {
    pub(crate) id: String,
    pub(crate) sha1: Vec<u8>,
    pub(crate) blake3: String,
    pub(crate) size: u64,
    pub(crate) original_file_name: String,
    /// Relative to the sink's root; `None` when the library already had the content elsewhere.
    pub(crate) relative_path: Option<String>,
    /// `IMAGE` or `VIDEO`.
    pub(crate) kind: String,
    pub(crate) file_created_at: Option<String>,
    pub(crate) file_modified_at: Option<String>,
    pub(crate) uploaded_at: String,
    pub(crate) duration_ms: Option<i64>,
    pub(crate) is_favorite: bool,
    pub(crate) visibility: String,
    pub(crate) live_photo_video_id: Option<String>,
    pub(crate) device_id: Option<String>,
    pub(crate) device_asset_id: Option<String>,
    pub(crate) session_id: Option<String>,
    pub(crate) update_seq: i64,
}

/// What an upload knows before the row exists.
#[derive(Clone, Debug, Default)]
pub(crate) struct NewAsset {
    pub(crate) sha1: Vec<u8>,
    pub(crate) blake3: String,
    pub(crate) size: u64,
    pub(crate) original_file_name: String,
    pub(crate) relative_path: Option<String>,
    pub(crate) kind: String,
    pub(crate) file_created_at: Option<String>,
    pub(crate) file_modified_at: Option<String>,
    pub(crate) duration_ms: Option<i64>,
    pub(crate) is_favorite: bool,
    pub(crate) visibility: String,
    pub(crate) live_photo_video_id: Option<String>,
    pub(crate) device_id: Option<String>,
    pub(crate) device_asset_id: Option<String>,
    pub(crate) session_id: Option<String>,
}

const COLUMNS: &str = "id, sha1, blake3, size, original_file_name, relative_path, kind, file_created_at, \
                       file_modified_at, uploaded_at, duration_ms, is_favorite, visibility, live_photo_video_id, \
                       device_id, device_asset_id, session_id, update_seq";

fn asset_from(row: &Row<'_>) -> rusqlite::Result<AssetRow> {
    Ok(AssetRow {
        id: row.get(0)?,
        sha1: row.get(1)?,
        blake3: row.get(2)?,
        size: row.get::<_, i64>(3)? as u64,
        original_file_name: row.get(4)?,
        relative_path: row.get(5)?,
        kind: row.get(6)?,
        file_created_at: row.get(7)?,
        file_modified_at: row.get(8)?,
        uploaded_at: row.get(9)?,
        duration_ms: row.get(10)?,
        is_favorite: row.get(11)?,
        visibility: row.get(12)?,
        live_photo_video_id: row.get(13)?,
        device_id: row.get(14)?,
        device_asset_id: row.get(15)?,
        session_id: row.get(16)?,
        update_seq: row.get(17)?,
    })
}

fn one(connection: &Connection, filter: &str, value: &dyn rusqlite::ToSql) -> rusqlite::Result<Option<AssetRow>> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM assets WHERE {filter} = ?1"),
            [value],
            asset_from,
        )
        .optional()
}

impl Store {
    pub(crate) fn insert_asset(&self, new: NewAsset) -> Result<AssetRow, ServerError> {
        let connection = self.lock();
        let row = AssetRow {
            id: uuid::Uuid::new_v4().to_string(),
            sha1: new.sha1,
            blake3: new.blake3,
            size: new.size,
            original_file_name: new.original_file_name,
            relative_path: new.relative_path,
            kind: new.kind,
            file_created_at: new.file_created_at,
            file_modified_at: new.file_modified_at,
            uploaded_at: now_wire(),
            duration_ms: new.duration_ms,
            is_favorite: new.is_favorite,
            visibility: new.visibility,
            live_photo_video_id: new.live_photo_video_id,
            device_id: new.device_id,
            device_asset_id: new.device_asset_id,
            session_id: new.session_id,
            update_seq: next_update_seq(&connection)?,
        };
        connection.execute(
            &format!(
                "INSERT INTO assets ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, \
                 ?15, ?16, ?17, ?18)"
            ),
            params![
                row.id,
                row.sha1,
                row.blake3,
                row.size as i64,
                row.original_file_name,
                row.relative_path,
                row.kind,
                row.file_created_at,
                row.file_modified_at,
                row.uploaded_at,
                row.duration_ms,
                row.is_favorite,
                row.visibility,
                row.live_photo_video_id,
                row.device_id,
                row.device_asset_id,
                row.session_id,
                row.update_seq
            ],
        )?;
        Ok(row)
    }

    pub(crate) fn asset_by_id(&self, id: &str) -> Result<Option<AssetRow>, ServerError> {
        Ok(one(&self.lock(), "id", &id)?)
    }

    pub(crate) fn asset_by_sha1(&self, sha1: &[u8]) -> Result<Option<AssetRow>, ServerError> {
        Ok(one(&self.lock(), "sha1", &sha1)?)
    }

    /// Assets changed after `update_seq`, oldest change first.
    pub(crate) fn assets_after(&self, update_seq: i64, limit: usize) -> Result<Vec<AssetRow>, ServerError> {
        let connection = self.lock();
        let mut statement = connection.prepare(&format!(
            "SELECT {COLUMNS} FROM assets WHERE update_seq > ?1 ORDER BY update_seq LIMIT ?2"
        ))?;
        let rows = statement
            .query_map(params![update_seq, limit as i64], asset_from)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Records that a placed file was renamed.
    pub(crate) fn set_asset_path(&self, id: &str, relative_path: &str) -> Result<(), ServerError> {
        self.lock().execute(
            "UPDATE assets SET relative_path = ?1 WHERE id = ?2",
            params![relative_path, id],
        )?;
        Ok(())
    }

    /// `(images, videos, bytes)` of everything stored.
    /// Follows a file the app moved or renamed inside the library (paths relative to the root, `/`
    /// separated), so it is neither forgotten nor uploaded again. Returns whether a row had `from`.
    pub fn rename_path(&self, from: &str, to: &str) -> Result<bool, ServerError> {
        let changed = self.lock().execute(
            "UPDATE assets SET relative_path = ?2 WHERE relative_path = ?1",
            params![from, to],
        )?;
        Ok(changed > 0)
    }

    pub(crate) fn asset_totals(&self) -> Result<(u64, u64, u64), ServerError> {
        Ok(self.lock().query_row(
            "SELECT COALESCE(SUM(kind = 'IMAGE'), 0), COALESCE(SUM(kind = 'VIDEO'), 0), COALESCE(SUM(size), 0)
             FROM assets",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)? as u64,
                    row.get::<_, i64>(1)? as u64,
                    row.get::<_, i64>(2)? as u64,
                ))
            },
        )?)
    }

    /// `(update_seq, asset id)` of assets forgotten after `update_seq`.
    pub(crate) fn deletions_after(&self, update_seq: i64, limit: usize) -> Result<Vec<(i64, String)>, ServerError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT update_seq, asset_id FROM deleted_assets WHERE update_seq > ?1 ORDER BY update_seq LIMIT ?2",
        )?;
        let rows = statement
            .query_map(params![update_seq, limit as i64], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Forgets every asset whose file is no longer under `root` (moved to the Trash, import undone), so the
    /// phone offers it for backup again after its next sync. Returns the relative paths that were forgotten.
    /// Run it only while the library volume is mounted.
    pub fn forget_missing_files(&self, root: &Path) -> Result<Vec<String>, ServerError> {
        if !root.is_dir() {
            return Err(ServerError::io(
                root,
                std::io::Error::new(std::io::ErrorKind::NotFound, "the library folder is not available"),
            ));
        }
        let placed: Vec<(String, String)> = {
            let connection = self.lock();
            let mut statement =
                connection.prepare("SELECT id, relative_path FROM assets WHERE relative_path IS NOT NULL")?;
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?
        };
        let mut forgotten = Vec::new();
        for (id, relative_path) in placed {
            if root.join(&relative_path).symlink_metadata().is_ok() {
                continue;
            }
            let mut connection = self.lock();
            let transaction = connection.transaction()?;
            let update_seq = next_update_seq(&transaction)?;
            transaction.execute("DELETE FROM assets WHERE id = ?1", [&id])?;
            transaction.execute("DELETE FROM asset_metadata WHERE asset_id = ?1", [&id])?;
            transaction.execute("DELETE FROM album_assets WHERE asset_id = ?1", [&id])?;
            transaction.execute(
                "UPDATE assets SET live_photo_video_id = NULL, update_seq = ?2 WHERE live_photo_video_id = ?1",
                params![id, update_seq],
            )?;
            transaction.execute(
                "INSERT INTO deleted_assets (update_seq, asset_id) VALUES (?1, ?2)",
                params![update_seq, id],
            )?;
            transaction.commit()?;
            forgotten.push(relative_path);
        }
        Ok(forgotten)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn new_asset(sha1: u8, path: &str) -> NewAsset {
        NewAsset {
            sha1: vec![sha1; 20],
            blake3: "00".repeat(32),
            size: 5,
            original_file_name: "IMG_1.HEIC".into(),
            relative_path: Some(path.into()),
            kind: "IMAGE".into(),
            visibility: "timeline".into(),
            ..NewAsset::default()
        }
    }

    #[test]
    fn assets_are_found_by_checksum_and_listed_in_change_order() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let first = store.insert_asset(new_asset(1, "2024/03/a.heic")).unwrap();
        let second = store.insert_asset(new_asset(2, "2024/03/b.heic")).unwrap();
        assert!(second.update_seq > first.update_seq);
        assert_eq!(store.asset_by_sha1(&[1; 20]).unwrap().unwrap(), first);
        assert_eq!(store.asset_by_id(&second.id).unwrap().unwrap(), second);
        assert_eq!(store.asset_by_sha1(&[9; 20]).unwrap(), None);
        assert!(matches!(
            store.insert_asset(new_asset(1, "2024/03/c.heic")),
            Err(ServerError::Database(_))
        ));
        assert_eq!(store.assets_after(first.update_seq, 10).unwrap(), vec![second]);
        assert_eq!(store.asset_totals().unwrap(), (2, 0, 10));
    }

    #[test]
    fn assets_without_their_file_are_forgotten_and_reported_as_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("data")).unwrap();
        let root = folder.path().join("library");
        fs::create_dir_all(root.join("2024/03")).unwrap();
        fs::write(root.join("2024/03/kept.heic"), b"kept").unwrap();
        let kept = store.insert_asset(new_asset(1, "2024/03/kept.heic")).unwrap();
        let gone = store.insert_asset(new_asset(2, "2024/03/gone.heic")).unwrap();

        store
            .forget_missing_files(&folder.path().join("unplugged"))
            .unwrap_err();
        // A file the app moved keeps its row once the store is told where it went.
        fs::rename(root.join("2024/03/kept.heic"), root.join("kept.heic")).unwrap();
        assert!(store.rename_path("2024/03/kept.heic", "kept.heic").unwrap());
        assert!(!store.rename_path("2024/03/unknown.heic", "x.heic").unwrap());
        assert_eq!(store.forget_missing_files(&root).unwrap(), vec!["2024/03/gone.heic"]);
        assert_eq!(store.asset_by_id(&gone.id).unwrap(), None);
        assert!(store.asset_by_id(&kept.id).unwrap().is_some());
        let deletions = store.deletions_after(0, 10).unwrap();
        assert_eq!(deletions.len(), 1);
        assert_eq!(deletions[0].1, gone.id);
        assert!(deletions[0].0 > gone.update_seq);
    }
}
