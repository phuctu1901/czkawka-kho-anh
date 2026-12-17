//! Storage of AI results: CLIP embeddings per model, faces, and people built by clustering.

use std::collections::HashMap;

use kho_anh_ml::FaceAssignment;
use rusqlite::{OptionalExtension, params};

use super::{
    Db,
    assets::{FILE_COLUMNS, file_from_row},
};
use crate::{db::AssetFile, error::KhoResult, model::MlStatus};

/// Assets the AI looks at: not trashed, decodable, present, not a hidden Live Photo video.
const ELIGIBLE: &str =
    "a.trashed_at IS NULL AND a.broken = 0 AND a.offline = 0 AND a.hidden_live_video = 0 AND a.thumb_ok != 2";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MlJob {
    pub file: AssetFile,
    pub needs_clip: bool,
    pub needs_faces: bool,
}

/// A face in pixels of the upright full-size picture.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceRecord {
    pub bbox: [f32; 4],
    pub score: f32,
    pub embedding: Vec<f32>,
}

/// What one analysis produced; `None` leaves that part as it was.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct MlResult {
    pub asset_id: i64,
    pub clip: Option<Vec<f32>>,
    pub faces: Option<Vec<FaceRecord>>,
}

pub fn vector_to_blob(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn blob_to_vector(blob: &[u8]) -> Vec<f32> {
    blob.as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect()
}

impl Db {
    pub fn ml_pending(&self, model: &str) -> KhoResult<Vec<MlJob>> {
        self.with(|conn| {
            let sql = format!(
                "SELECT {FILE_COLUMNS}, \
                 NOT EXISTS (SELECT 1 FROM clip_embeddings c WHERE c.asset_id = a.id AND c.model = ?1), \
                 a.faces_done = 0 \
                 FROM assets a WHERE {ELIGIBLE} \
                 AND (a.faces_done = 0 OR NOT EXISTS (SELECT 1 FROM clip_embeddings c WHERE c.asset_id = a.id AND c.model = ?1)) \
                 ORDER BY a.taken_at DESC"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map([model], |row| {
                Ok(MlJob {
                    file: file_from_row(row)?,
                    needs_clip: row.get(9)?,
                    needs_faces: row.get(10)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Stores a batch of results in one transaction. New faces replace the old ones of that asset.
    pub fn store_ml_results(&self, model: &str, results: &[MlResult]) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            {
                let mut clip = tx.prepare_cached(
                    "INSERT INTO clip_embeddings (asset_id, model, embedding) VALUES (?1, ?2, ?3) \
                     ON CONFLICT (asset_id) DO UPDATE SET model = ?2, embedding = ?3",
                )?;
                let mut clear_faces = tx.prepare_cached("DELETE FROM faces WHERE asset_id = ?")?;
                let mut add_face = tx.prepare_cached(
                    "INSERT INTO faces (asset_id, x1, y1, x2, y2, score, embedding) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )?;
                let mut faces_done = tx.prepare_cached("UPDATE assets SET faces_done = 1 WHERE id = ?")?;
                for result in results {
                    if let Some(embedding) = &result.clip {
                        clip.execute(params![result.asset_id, model, vector_to_blob(embedding)])?;
                    }
                    if let Some(faces) = &result.faces {
                        clear_faces.execute([result.asset_id])?;
                        for face in faces {
                            let [x1, y1, x2, y2] = face.bbox;
                            add_face.execute(params![
                                result.asset_id,
                                x1,
                                y1,
                                x2,
                                y2,
                                face.score,
                                vector_to_blob(&face.embedding)
                            ])?;
                        }
                        faces_done.execute([result.asset_id])?;
                    }
                }
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// All embeddings of `model` as `(asset ids, flattened vectors)`.
    pub fn clip_vectors(&self, model: &str) -> KhoResult<(Vec<i64>, Vec<f32>)> {
        self.with(|conn| {
            let mut stmt = conn.prepare("SELECT asset_id, embedding FROM clip_embeddings WHERE model = ?")?;
            let mut rows = stmt.query([model])?;
            let (mut ids, mut vectors) = (Vec::new(), Vec::new());
            while let Some(row) = rows.next()? {
                ids.push(row.get(0)?);
                let blob = row.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?;
                vectors.extend(blob_to_vector(blob));
            }
            Ok((ids, vectors))
        })
    }

    /// Faces not belonging to anyone yet, with their detector score.
    pub fn unassigned_faces(&self) -> KhoResult<Vec<(i64, f32, Vec<f32>)>> {
        self.with(|conn| {
            let mut stmt =
                conn.prepare("SELECT id, score, embedding FROM faces WHERE person_id IS NULL ORDER BY id")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, blob_to_vector(row.get_ref(2)?.as_blob()?)))
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Mean face embedding of every person.
    pub fn people_centroids(&self) -> KhoResult<Vec<(i64, Vec<f32>)>> {
        self.with(|conn| {
            let mut stmt = conn.prepare("SELECT person_id, embedding FROM faces WHERE person_id IS NOT NULL")?;
            let mut rows = stmt.query([])?;
            let mut sums: HashMap<i64, (Vec<f32>, f32)> = HashMap::new();
            while let Some(row) = rows.next()? {
                let embedding = blob_to_vector(row.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?);
                let (sum, count) = sums
                    .entry(row.get(0)?)
                    .or_insert_with(|| (vec![0.0; embedding.len()], 0.0));
                sum.iter_mut()
                    .zip(&embedding)
                    .for_each(|(total, value)| *total += value);
                *count += 1.0;
            }
            let mut centroids: Vec<(i64, Vec<f32>)> = sums
                .into_iter()
                .map(|(id, (sum, count))| (id, sum.into_iter().map(|v| v / count).collect()))
                .collect();
            centroids.sort_unstable_by_key(|(id, _)| *id);
            Ok(centroids)
        })
    }

    /// Applies a clustering round: faces join existing people, each new cluster becomes a person whose cover is
    /// its most confident face. Returns how many people were created.
    pub fn apply_face_assignments(&self, faces: &[(i64, f32)], assignments: &[FaceAssignment]) -> KhoResult<usize> {
        let mut clusters: HashMap<usize, Vec<(i64, f32)>> = HashMap::new();
        let mut existing = Vec::new();
        for (&(face_id, score), assignment) in faces.iter().zip(assignments) {
            match assignment {
                FaceAssignment::Existing(person) => existing.push((face_id, *person)),
                FaceAssignment::NewCluster(cluster) => clusters.entry(*cluster).or_default().push((face_id, score)),
                FaceAssignment::Unassigned => {}
            }
        }
        self.with(|conn| {
            let tx = conn.transaction()?;
            {
                let mut assign = tx.prepare_cached("UPDATE faces SET person_id = ?2 WHERE id = ?1")?;
                for (face_id, person) in &existing {
                    assign.execute(params![face_id, person])?;
                }
                let mut create = tx.prepare_cached("INSERT INTO people (cover_face_id) VALUES (?)")?;
                for members in clusters.values() {
                    let cover = members.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| *id);
                    create.execute([cover])?;
                    let person = tx.last_insert_rowid();
                    for (face_id, _) in members {
                        assign.execute(params![face_id, person])?;
                    }
                }
                // A cover that moved to someone else or vanished with a re-analysed photo falls back to any face.
                tx.execute(
                    "UPDATE people SET cover_face_id = NULL WHERE cover_face_id IS NOT NULL AND NOT EXISTS \
                     (SELECT 1 FROM faces f WHERE f.id = people.cover_face_id AND f.person_id = people.id)",
                    [],
                )?;
            }
            tx.commit()?;
            Ok(clusters.len())
        })
    }

    /// Progress counters of the on-device AI for `model`; the model state itself is filled in by the caller.
    pub fn ml_counts(&self, model: &str) -> KhoResult<MlStatus> {
        self.with(|conn| {
            let sql = format!(
                "SELECT count(*), \
                 coalesce(sum(EXISTS (SELECT 1 FROM clip_embeddings c WHERE c.asset_id = a.id AND c.model = ?1)), 0), \
                 coalesce(sum(a.faces_done), 0) FROM assets a WHERE {ELIGIBLE}"
            );
            let (total, clip_done, faces_done) =
                conn.query_row(&sql, [model], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            Ok(MlStatus {
                clip_done,
                faces_done,
                total,
                ..MlStatus::default()
            })
        })
    }

    pub fn has_clip_embeddings(&self, model: &str) -> KhoResult<bool> {
        self.with(|conn| {
            Ok(conn
                .query_row("SELECT 1 FROM clip_embeddings WHERE model = ? LIMIT 1", [model], |_| {
                    Ok(())
                })
                .optional()?
                .is_some())
        })
    }
}
