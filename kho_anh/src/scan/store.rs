//! Index writes done by the scanner.

use std::collections::HashMap;

use rusqlite::{params, params_from_iter, types::Value};

use super::{Found, metadata::FileMeta};
use crate::{
    db::{Db, placeholders},
    error::KhoResult,
    search::fold,
};

/// Live Photo videos are about three seconds; anything much longer is a real video that happens to share a name.
const MAX_LIVE_VIDEO_MS: i64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Existing {
    pub id: i64,
    pub size: i64,
    pub mtime: i64,
    pub offline: bool,
}

/// `path` range covering everything inside `root` (`/` sorts just before `0`).
fn root_range(root: &str) -> (String, String) {
    let root = root.trim_end_matches('/');
    (format!("{root}/"), format!("{root}0"))
}

/// Drops rows of folders that are no longer library roots.
pub fn prune_outside_roots(db: &Db, roots: &[String]) -> KhoResult<usize> {
    let mut params = Vec::new();
    let ranges: Vec<&str> = roots
        .iter()
        .map(|root| {
            let (from, to) = root_range(root);
            params.push(Value::Text(from));
            params.push(Value::Text(to));
            "(path >= ? AND path < ?)"
        })
        .collect();
    let sql = if ranges.is_empty() {
        "DELETE FROM assets".to_string()
    } else {
        format!("DELETE FROM assets WHERE NOT ({})", ranges.join(" OR "))
    };
    db.with(|conn| Ok(conn.execute(&sql, params_from_iter(params))?))
}

pub fn mark_root_offline(db: &Db, root: &str) -> KhoResult<usize> {
    let (from, to) = root_range(root);
    db.with(|conn| {
        Ok(conn.execute(
            "UPDATE assets SET offline = 1 WHERE path >= ?1 AND path < ?2 AND offline = 0",
            params![from, to],
        )?)
    })
}

pub fn mark_root_online(db: &Db, root: &str) -> KhoResult<usize> {
    let (from, to) = root_range(root);
    db.with(|conn| {
        Ok(conn.execute(
            "UPDATE assets SET offline = 0 WHERE path >= ?1 AND path < ?2 AND offline = 1",
            params![from, to],
        )?)
    })
}

pub fn root_index(db: &Db, root: &str) -> KhoResult<HashMap<String, Existing>> {
    let (from, to) = root_range(root);
    db.with(|conn| {
        let mut stmt =
            conn.prepare("SELECT path, id, size, mtime, offline FROM assets WHERE path >= ?1 AND path < ?2")?;
        let rows = stmt.query_map(params![from, to], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Existing {
                    id: row.get(1)?,
                    size: row.get(2)?,
                    mtime: row.get(3)?,
                    offline: row.get(4)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    })
}

/// Rows already stored for exactly these paths.
pub fn existing_for(db: &Db, paths: &[&str]) -> KhoResult<HashMap<String, Existing>> {
    let mut existing = HashMap::new();
    for chunk in paths.chunks(500) {
        let sql = format!(
            "SELECT path, id, size, mtime, offline FROM assets WHERE path IN ({})",
            placeholders(chunk.len())
        );
        db.with(|conn| {
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    Existing {
                        id: row.get(1)?,
                        size: row.get(2)?,
                        mtime: row.get(3)?,
                        offline: row.get(4)?,
                    },
                ))
            })?;
            for row in rows {
                let (path, old) = row?;
                existing.insert(path, old);
            }
            Ok(())
        })?;
    }
    Ok(existing)
}

pub fn set_offline(db: &Db, ids: &[i64], offline: bool) -> KhoResult<()> {
    for chunk in ids.chunks(500) {
        let sql = format!(
            "UPDATE assets SET offline = ? WHERE id IN ({})",
            placeholders(chunk.len())
        );
        let mut values = vec![Value::Integer(i64::from(offline))];
        values.extend(chunk.iter().map(|id| Value::Integer(*id)));
        db.with(|conn| Ok(conn.execute(&sql, params_from_iter(values))?))?;
    }
    Ok(())
}

pub fn delete(db: &Db, ids: &[i64]) -> KhoResult<()> {
    ids.chunks(500).try_for_each(|chunk| db.delete_assets(chunk))
}

/// Inserts new files and refreshes changed ones in one transaction. A changed file keeps its id (favorites,
/// albums), but loses its thumbnail state, AI results and cleanup findings, which described the old content.
pub fn upsert(db: &Db, batch: &[(Found, FileMeta)], existing: &HashMap<String, Existing>) -> KhoResult<()> {
    db.with(|conn| {
        let tx = conn.transaction()?;
        {
            let mut upsert = tx.prepare_cached(UPSERT_SQL)?;
            let mut drop_faces = tx.prepare_cached("DELETE FROM faces WHERE asset_id = ?")?;
            let mut drop_clip = tx.prepare_cached("DELETE FROM clip_embeddings WHERE asset_id = ?")?;
            // A file with new content is no longer the duplicate, look-alike or broken file the cleanup tools
            // found; left in its group, it could be the "copy that stays" when the user deletes the others.
            let mut drop_group = tx.prepare_cached("DELETE FROM cleanup_group_assets WHERE asset_id = ?")?;
            let mut drop_broken = tx.prepare_cached("DELETE FROM cleanup_broken WHERE asset_id = ?")?;
            for (found, meta) in batch {
                if let Some(old) = existing.get(&found.path) {
                    drop_faces.execute([old.id])?;
                    drop_clip.execute([old.id])?;
                    drop_group.execute([old.id])?;
                    drop_broken.execute([old.id])?;
                }
                let search_text = fold(&format!(
                    "{} {} {} {}",
                    found.relative_folder,
                    found.file_name,
                    meta.make.as_deref().unwrap_or_default(),
                    meta.model.as_deref().unwrap_or_default()
                ));
                upsert.execute(params![
                    found.path,
                    found.folder,
                    found.file_name,
                    found.stem_key,
                    found.ext,
                    found.size,
                    found.mtime,
                    found.kind.as_str(),
                    meta.width,
                    meta.height,
                    meta.taken_at,
                    meta.date_source.map(super::super::model::DateSource::as_str),
                    meta.make,
                    meta.model,
                    meta.lens,
                    meta.f_number,
                    meta.exposure,
                    meta.iso,
                    meta.focal,
                    meta.lat,
                    meta.lon,
                    meta.duration_ms,
                    search_text,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    })
}

const UPSERT_SQL: &str = "INSERT INTO assets (path, folder, file_name, stem_key, ext, size, mtime, kind, width, height, \
    taken_at, date_source, make, model, lens, f_number, exposure, iso, focal, lat, lon, duration_ms, search_text) \
    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23) \
    ON CONFLICT (path) DO UPDATE SET folder = ?2, file_name = ?3, stem_key = ?4, ext = ?5, size = ?6, mtime = ?7, \
    kind = ?8, width = ?9, height = ?10, taken_at = ?11, date_source = ?12, make = ?13, model = ?14, lens = ?15, \
    f_number = ?16, exposure = ?17, iso = ?18, focal = ?19, lat = ?20, lon = ?21, duration_ms = ?22, \
    search_text = ?23, broken = 0, offline = 0, thumb_ok = 0, faces_done = 0, blake3 = NULL";

const LIVE_VIDEO: &str = "SELECT v.id FROM assets v WHERE v.folder = assets.folder AND v.stem_key = assets.stem_key \
    AND v.kind = 'video' AND v.ext = 'mov' AND (v.duration_ms IS NULL OR v.duration_ms <= ?1) ORDER BY v.id LIMIT 1";
const HIDDEN: &str = "id IN (SELECT live_photo_video_id FROM assets WHERE live_photo_video_id IS NOT NULL)";

/// Links each picture to a short `.mov` with the same name in the same folder (a Live Photo) and hides
/// those videos from the timeline. Recomputed from scratch so renamed or deleted halves unpair cleanly.
pub fn pair_live_photos(db: &Db) -> KhoResult<()> {
    db.with(|conn| {
        let tx = conn.transaction()?;
        tx.execute(
            &format!(
                "UPDATE assets SET live_photo_video_id = ({LIVE_VIDEO}) \
                 WHERE kind = 'image' AND live_photo_video_id IS NOT ({LIVE_VIDEO})"
            ),
            [MAX_LIVE_VIDEO_MS],
        )?;
        tx.execute(
            &format!("UPDATE assets SET hidden_live_video = ({HIDDEN}) WHERE kind = 'video' AND hidden_live_video IS NOT ({HIDDEN})"),
            [],
        )?;
        tx.commit()?;
        Ok(())
    })
}
