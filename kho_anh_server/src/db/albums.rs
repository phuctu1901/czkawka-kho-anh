//! Albums the phone creates when "sync albums" is on. They exist only in this database (the library on disk is
//! organized by date), so the app finds them again instead of creating one per run.

use rusqlite::{OptionalExtension, Row, params};

use super::{Store, next_update_seq, now_wire};
use crate::ServerError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AlbumRow {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
    pub(crate) update_seq: i64,
    pub(crate) asset_count: u64,
}

/// What became of one asset id in an "add to album" request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AlbumAdd {
    Added,
    Duplicate,
    NotFound,
}

const SELECT: &str = "SELECT id, name, description, created_at, updated_at, update_seq,
    (SELECT COUNT(*) FROM album_assets WHERE album_id = albums.id) FROM albums";

fn album_from(row: &Row<'_>) -> rusqlite::Result<AlbumRow> {
    Ok(AlbumRow {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        update_seq: row.get(5)?,
        asset_count: row.get::<_, i64>(6)? as u64,
    })
}

impl Store {
    pub(crate) fn create_album(&self, name: &str, description: &str) -> Result<AlbumRow, ServerError> {
        let id = uuid::Uuid::new_v4().to_string();
        {
            let connection = self.lock();
            let update_seq = next_update_seq(&connection)?;
            connection.execute(
                "INSERT INTO albums (id, name, description, created_at, updated_at, update_seq)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
                params![id, name, description, now_wire(), update_seq],
            )?;
        }
        self.album_by_id(&id)?
            .ok_or_else(|| ServerError::Corrupt("album vanished after insert".into()))
    }

    pub(crate) fn album_by_id(&self, id: &str) -> Result<Option<AlbumRow>, ServerError> {
        Ok(self
            .lock()
            .query_row(&format!("{SELECT} WHERE id = ?1"), [id], album_from)
            .optional()?)
    }

    /// Albums changed after `update_seq`, oldest change first; `0` lists all.
    pub(crate) fn albums_after(&self, update_seq: i64) -> Result<Vec<AlbumRow>, ServerError> {
        let connection = self.lock();
        let mut statement = connection.prepare(&format!("{SELECT} WHERE update_seq > ?1 ORDER BY update_seq"))?;
        let rows = statement
            .query_map([update_seq], album_from)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    pub(crate) fn add_album_assets(&self, album_id: &str, asset_ids: &[String]) -> Result<Vec<AlbumAdd>, ServerError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let mut results = Vec::with_capacity(asset_ids.len());
        for asset_id in asset_ids {
            let known: bool = transaction.query_row(
                "SELECT EXISTS (SELECT 1 FROM assets WHERE id = ?1)",
                [asset_id],
                |row| row.get(0),
            )?;
            if !known {
                results.push(AlbumAdd::NotFound);
                continue;
            }
            let update_seq = next_update_seq(&transaction)?;
            let inserted = transaction.execute(
                "INSERT OR IGNORE INTO album_assets (album_id, asset_id, update_seq) VALUES (?1, ?2, ?3)",
                params![album_id, asset_id, update_seq],
            )?;
            results.push(if inserted == 0 {
                AlbumAdd::Duplicate
            } else {
                AlbumAdd::Added
            });
        }
        transaction.commit()?;
        Ok(results)
    }

    /// `(update_seq, album id, asset id)` links made after `update_seq`.
    pub(crate) fn album_links_after(
        &self,
        update_seq: i64,
        limit: usize,
    ) -> Result<Vec<(i64, String, String)>, ServerError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT update_seq, album_id, asset_id FROM album_assets WHERE update_seq > ?1 ORDER BY update_seq LIMIT ?2",
        )?;
        let rows = statement
            .query_map(params![update_seq, limit as i64], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }
}
