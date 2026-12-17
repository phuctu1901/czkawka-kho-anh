use rusqlite::{OptionalExtension, params, params_from_iter};

use super::{Db, placeholders};
use crate::{
    error::{KhoError, KhoResult},
    model::{MlStatus, Person},
};

/// A stored face with the file it was found in; the box is in pixels of the upright full-size picture.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceCrop {
    pub face_id: i64,
    pub asset_id: i64,
    pub bbox: [f32; 4],
}

impl Db {
    /// People with at least one face on a non-trashed asset, most faces first.
    pub fn list_people(&self, include_hidden: bool) -> KhoResult<Vec<Person>> {
        self.with(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT p.id, p.name, count(f.id) AS face_count, COALESCE(p.cover_face_id, min(f.id)), p.hidden \
                 FROM people p JOIN faces f ON f.person_id = p.id JOIN assets a ON a.id = f.asset_id \
                 WHERE a.trashed_at IS NULL AND (?1 OR p.hidden = 0) \
                 GROUP BY p.id ORDER BY face_count DESC, p.id",
            )?;
            let rows = stmt.query_map([include_hidden], |row| {
                Ok(Person {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    face_count: row.get(2)?,
                    cover_face_id: row.get(3)?,
                    hidden: row.get(4)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn rename_person(&self, id: i64, name: &str) -> KhoResult<()> {
        let name = name.trim();
        let name = (!name.is_empty()).then_some(name);
        self.update_person("UPDATE people SET name = ?2 WHERE id = ?1", id, name)
    }

    pub fn set_person_hidden(&self, id: i64, hidden: bool) -> KhoResult<()> {
        self.update_person("UPDATE people SET hidden = ?2 WHERE id = ?1", id, hidden)
    }

    fn update_person(&self, sql: &str, id: i64, value: impl rusqlite::ToSql) -> KhoResult<()> {
        self.with(|conn| {
            if conn.execute(sql, params![id, value])? == 0 {
                return Err(KhoError::NotFound(format!("người #{id}")));
            }
            Ok(())
        })
    }

    /// Moves every face of `source_ids` to `target_id` and deletes the emptied people.
    pub fn merge_people(&self, target_id: i64, source_ids: &[i64]) -> KhoResult<()> {
        let sources: Vec<i64> = source_ids.iter().copied().filter(|id| *id != target_id).collect();
        if sources.is_empty() {
            return Ok(());
        }
        let list = placeholders(sources.len());
        self.with(|conn| {
            let tx = conn.transaction()?;
            let exists = tx
                .query_row("SELECT 1 FROM people WHERE id = ?", [target_id], |_| Ok(()))
                .optional()?;
            if exists.is_none() {
                return Err(KhoError::NotFound(format!("người #{target_id}")));
            }
            let mut moved = vec![target_id];
            moved.extend(&sources);
            tx.execute(
                &format!("UPDATE faces SET person_id = ? WHERE person_id IN ({list})"),
                params_from_iter(&moved),
            )?;
            tx.execute(
                &format!("DELETE FROM people WHERE id IN ({list})"),
                params_from_iter(&sources),
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn face_crop(&self, face_id: i64) -> KhoResult<FaceCrop> {
        self.with(|conn| {
            conn.query_row(
                "SELECT id, asset_id, x1, y1, x2, y2 FROM faces WHERE id = ?",
                [face_id],
                |row| {
                    Ok(FaceCrop {
                        face_id: row.get(0)?,
                        asset_id: row.get(1)?,
                        bbox: [row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?],
                    })
                },
            )
            .optional()?
            .ok_or_else(|| KhoError::NotFound(format!("khuôn mặt #{face_id}")))
        })
    }

    /// Progress counters of the on-device AI; the models themselves are not part of this crate.
    pub fn ml_counts(&self) -> KhoResult<MlStatus> {
        self.with(|conn| {
            let (total, clip_done, faces_done) = conn.query_row(
                "SELECT count(*), \
                 (SELECT count(*) FROM clip_embeddings), \
                 coalesce(sum(faces_done), 0) \
                 FROM assets WHERE kind = 'image' AND broken = 0",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            Ok(MlStatus {
                clip_done,
                faces_done,
                total,
                ..MlStatus::default()
            })
        })
    }
}
