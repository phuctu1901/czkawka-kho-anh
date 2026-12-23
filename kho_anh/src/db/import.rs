//! Lookups and writes of the iPhone import ("is this file already in the library", the rows of placed files)
//! and the file lists of the backup.

use rusqlite::{params, params_from_iter};

use super::{
    Db, ThumbJob,
    assets::{FILE_COLUMNS, file_from_row},
    placeholders,
};
use crate::error::KhoResult;

impl Db {
    /// A file of this byte size whose name equals `lowercase_name` when lowercased. Trashed and offline files
    /// count: they are still in the library folder.
    pub fn has_name_size(&self, lowercase_name: &str, size: u64) -> KhoResult<bool> {
        self.with(|conn| {
            let mut stmt = conn.prepare_cached("SELECT file_name FROM assets WHERE size = ?")?;
            let names = stmt.query_map([size as i64], |row| row.get::<_, String>(0))?;
            for name in names {
                if name?.to_lowercase() == lowercase_name {
                    return Ok(true);
                }
            }
            Ok(false)
        })
    }

    /// `taken_at` is local wall-clock time, `YYYY-MM-DDTHH:MM:SS`, the form the index stores.
    pub fn has_date_size(&self, taken_at: &str, size: u64) -> KhoResult<bool> {
        self.with(|conn| {
            Ok(conn
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM assets WHERE size = ?1 AND taken_at = ?2)")?
                .query_row(params![size as i64, taken_at], |row| row.get(0))?)
        })
    }

    pub fn has_blake3(&self, blake3_hex: &str) -> KhoResult<bool> {
        self.with(|conn| {
            Ok(conn
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM assets WHERE blake3 = ?)")?
                .query_row([blake3_hex], |row| row.get(0))?)
        })
    }

    /// Paths of reachable files of this byte size whose content hash is not known yet.
    pub fn unhashed_paths_of_size(&self, size: u64, limit: usize) -> KhoResult<Vec<String>> {
        self.with(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT path FROM assets WHERE size = ?1 AND blake3 IS NULL AND offline = 0 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![size as i64, limit as i64], |row| row.get(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Stores the content hash of `(path, lowercase hex BLAKE3)` pairs.
    pub fn set_blake3(&self, hashes: &[(String, String)]) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            {
                let mut update = tx.prepare_cached("UPDATE assets SET blake3 = ?2 WHERE path = ?1")?;
                for (path, hash) in hashes {
                    update.execute(params![path, hash])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
    }

    pub fn ids_of_paths(&self, paths: &[String]) -> KhoResult<Vec<i64>> {
        let mut ids = Vec::with_capacity(paths.len());
        for chunk in paths.chunks(500) {
            let sql = format!("SELECT id FROM assets WHERE path IN ({})", placeholders(chunk.len()));
            self.with(|conn| {
                let mut stmt = conn.prepare(&sql)?;
                for id in stmt.query_map(params_from_iter(chunk), |row| row.get(0))? {
                    ids.push(id?);
                }
                Ok(())
            })?;
        }
        Ok(ids)
    }

    /// Like [`Db::pending_thumbs`], limited to these paths.
    pub fn pending_thumbs_of(&self, paths: &[String]) -> KhoResult<Vec<ThumbJob>> {
        let mut jobs = Vec::new();
        for chunk in paths.chunks(500) {
            let sql = format!(
                "SELECT {FILE_COLUMNS} FROM assets a WHERE a.path IN ({}) AND a.thumb_ok = 0 AND a.broken = 0 \
                 AND a.offline = 0 AND a.hidden_live_video = 0 ORDER BY a.taken_at IS NULL, a.taken_at DESC, a.id DESC",
                placeholders(chunk.len())
            );
            self.with(|conn| {
                let mut stmt = conn.prepare(&sql)?;
                for job in stmt.query_map(params_from_iter(chunk), file_from_row)? {
                    jobs.push(job?);
                }
                Ok(())
            })?;
        }
        Ok(jobs)
    }

    /// `(path, size, mtime in nanoseconds)` of every file a backup should hold: not trashed, not offline.
    pub fn backup_sources(&self) -> KhoResult<Vec<(String, u64, i64)>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT path, size, mtime FROM assets WHERE trashed_at IS NULL AND offline = 0 ORDER BY path",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get::<_, i64>(1)? as u64, row.get(2)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Paths of the assets with these ids; unknown ids are left out.
    pub fn paths_of_ids(&self, ids: &[i64]) -> KhoResult<Vec<String>> {
        let mut paths = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(500) {
            let sql = format!("SELECT path FROM assets WHERE id IN ({})", placeholders(chunk.len()));
            self.with(|conn| {
                let mut stmt = conn.prepare(&sql)?;
                for path in stmt.query_map(params_from_iter(chunk), |row| row.get(0))? {
                    paths.push(path?);
                }
                Ok(())
            })?;
        }
        Ok(paths)
    }
}
