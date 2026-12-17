use rusqlite::{OptionalExtension, Transaction, params};

use super::{Db, now_local};
use crate::{
    error::{KhoError, KhoResult},
    model::Album,
};

/// Album rows with their visible asset count and a cover (the chosen one, else the newest photo).
const ALBUM_SELECT: &str = "SELECT al.id, al.name, \
    (SELECT count(*) FROM album_assets aa JOIN assets a ON a.id = aa.asset_id \
        WHERE aa.album_id = al.id AND a.trashed_at IS NULL AND a.hidden_live_video = 0), \
    COALESCE(al.cover_id, (SELECT a.id FROM album_assets aa JOIN assets a ON a.id = aa.asset_id \
        WHERE aa.album_id = al.id AND a.trashed_at IS NULL AND a.hidden_live_video = 0 \
        ORDER BY a.taken_at DESC LIMIT 1)), \
    al.updated_at FROM albums al";

fn album_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Album> {
    Ok(Album {
        id: row.get(0)?,
        name: row.get(1)?,
        count: row.get(2)?,
        cover_id: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn clean_name(name: &str) -> KhoResult<&str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(KhoError::Message("Tên album không được để trống".to_string()));
    }
    Ok(name)
}

fn insert_members(tx: &Transaction<'_>, album_id: i64, ids: &[i64], now: &str) -> KhoResult<()> {
    let mut stmt = tx.prepare_cached(
        "INSERT OR IGNORE INTO album_assets (album_id, asset_id, added_at) \
         SELECT ?1, id, ?3 FROM assets WHERE id = ?2",
    )?;
    for id in ids {
        stmt.execute(params![album_id, id, now])?;
    }
    Ok(())
}

fn touch(tx: &Transaction<'_>, album_id: i64, now: &str) -> KhoResult<()> {
    let changed = tx.execute(
        "UPDATE albums SET updated_at = ?2 WHERE id = ?1",
        params![album_id, now],
    )?;
    if changed == 0 {
        return Err(KhoError::NotFound(format!("album #{album_id}")));
    }
    Ok(())
}

impl Db {
    pub fn list_albums(&self) -> KhoResult<Vec<Album>> {
        self.with(|conn| {
            let mut stmt = conn.prepare_cached(&format!("{ALBUM_SELECT} ORDER BY al.updated_at DESC, al.id DESC"))?;
            let rows = stmt.query_map([], album_from_row)?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn album(&self, id: i64) -> KhoResult<Album> {
        self.with(|conn| {
            conn.query_row(&format!("{ALBUM_SELECT} WHERE al.id = ?"), [id], album_from_row)
                .optional()?
                .ok_or_else(|| KhoError::NotFound(format!("album #{id}")))
        })
    }

    pub fn create_album(&self, name: &str, ids: &[i64]) -> KhoResult<Album> {
        let name = clean_name(name)?;
        let id = self.with(|conn| {
            let now = now_local();
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO albums (name, created_at, updated_at) VALUES (?1, ?2, ?2)",
                params![name, now],
            )?;
            let id = tx.last_insert_rowid();
            insert_members(&tx, id, ids, &now)?;
            tx.commit()?;
            Ok(id)
        })?;
        self.album(id)
    }

    pub fn rename_album(&self, id: i64, name: &str) -> KhoResult<()> {
        let name = clean_name(name)?;
        self.with(|conn| {
            let tx = conn.transaction()?;
            touch(&tx, id, &now_local())?;
            tx.execute("UPDATE albums SET name = ?2 WHERE id = ?1", params![id, name])?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn delete_album(&self, id: i64) -> KhoResult<()> {
        self.with(|conn| {
            conn.execute("DELETE FROM albums WHERE id = ?", [id])?;
            Ok(())
        })
    }

    pub fn add_to_album(&self, album_id: i64, ids: &[i64]) -> KhoResult<()> {
        self.with(|conn| {
            let now = now_local();
            let tx = conn.transaction()?;
            touch(&tx, album_id, &now)?;
            insert_members(&tx, album_id, ids, &now)?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn remove_from_album(&self, album_id: i64, ids: &[i64]) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            touch(&tx, album_id, &now_local())?;
            {
                let mut stmt = tx.prepare_cached("DELETE FROM album_assets WHERE album_id = ?1 AND asset_id = ?2")?;
                for id in ids {
                    stmt.execute(params![album_id, id])?;
                }
            }
            tx.execute(
                "UPDATE albums SET cover_id = NULL WHERE id = ?1 AND cover_id NOT IN \
                 (SELECT asset_id FROM album_assets WHERE album_id = ?1)",
                [album_id],
            )?;
            tx.commit()?;
            Ok(())
        })
    }
}
