//! Stored results of the cleanup tools (duplicate and similar groups, broken pictures, perceptual hashes).
//!
//! Group members and broken items are kept while an asset sits in the app trash and are filtered out when
//! read: restoring the asset brings its group back, and a group with fewer than two visible members is not
//! listed. Rows of assets that leave the index go with them (`ON DELETE CASCADE`).

use rusqlite::{Connection, params, params_from_iter, types::Value};

use super::{
    AssetFile, Db, SUMMARY_COLUMNS,
    assets::{FILE_COLUMNS, file_from_row},
    placeholders, summary_from_row,
};
use crate::{
    cleanup::types::{
        BrokenFilter, BrokenItem, CleanupTool, FinishedAt, GoodCopy, GroupAsset, MatchedBy, OrganizeOptions,
    },
    error::{KhoError, KhoResult},
};

const FINISHED_KEY: &str = "cleanup_finished_at";
const WRITE_BATCH: usize = 500;

/// A group as a tool found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewGroup {
    /// Size of one file for duplicates, 0 for similar pictures.
    pub size: i64,
    /// `(asset id, distance to the picture the group was built around)`.
    pub members: Vec<(i64, u32)>,
}

/// A visible member of a stored group with what the keep suggestion looks at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub asset: GroupAsset,
    pub distance: u32,
    pub has_exif_date: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredGroup {
    pub id: i64,
    pub size: i64,
    pub members: Vec<Member>,
}

/// A file the duplicate finder may have to hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HashCandidate {
    pub id: i64,
    pub path: String,
    pub size: u64,
    pub blake3: Option<String>,
    pub offline: bool,
}

/// A picture the broken tool looks at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageRow {
    pub id: i64,
    pub path: String,
    pub size: u64,
    pub broken: bool,
    pub offline: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenRecord {
    pub asset_id: i64,
    pub error: String,
    pub good_copy: Option<(i64, MatchedBy)>,
}

/// Columns of a [`GroupAsset`] after the summary ones, then the date source.
fn asset_columns() -> String {
    format!(
        "{SUMMARY_COLUMNS}, a.path, a.file_name, a.size, \
         (SELECT count(*) FROM album_assets aa WHERE aa.asset_id = a.id), a.date_source"
    )
}

fn group_asset_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(GroupAsset, bool)> {
    let date_source: Option<String> = row.get(14)?;
    Ok((
        GroupAsset {
            summary: summary_from_row(row)?,
            path: row.get(10)?,
            file_name: row.get(11)?,
            size: row.get(12)?,
            in_albums: row.get(13)?,
        },
        date_source.as_deref() == Some("exif"),
    ))
}

/// Groups of `tool` that still have two visible members, as a subquery yielding `id, size, n`.
const LIVE_GROUPS: &str = "SELECT g.id, g.size, count(*) AS n FROM cleanup_groups g \
     JOIN cleanup_group_assets m ON m.group_id = g.id JOIN assets a ON a.id = m.asset_id \
     WHERE g.tool = ?1 AND g.ignored = 0 AND a.trashed_at IS NULL GROUP BY g.id HAVING n >= 2";

/// Sorted asset ids as text: what a dismissed group is remembered by.
fn members_key(mut ids: Vec<i64>) -> String {
    ids.sort_unstable();
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}

fn members_of(conn: &Connection, condition: &str, values: Vec<Value>) -> KhoResult<Vec<StoredGroup>> {
    let sql = format!(
        "SELECT {}, g.id, g.size, m.distance FROM cleanup_group_assets m \
         JOIN cleanup_groups g ON g.id = m.group_id JOIN assets a ON a.id = m.asset_id \
         WHERE a.trashed_at IS NULL AND {condition} ORDER BY g.id, m.distance, a.id",
        asset_columns()
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(values), |row| {
        let (asset, has_exif_date) = group_asset_from_row(row)?;
        Ok((
            row.get::<_, i64>(15)?,
            row.get::<_, i64>(16)?,
            Member {
                asset,
                distance: row.get(17)?,
                has_exif_date,
            },
        ))
    })?;
    let mut groups: Vec<StoredGroup> = Vec::new();
    for row in rows {
        let (id, size, member) = row?;
        match groups.last_mut() {
            Some(group) if group.id == id => group.members.push(member),
            _ => groups.push(StoredGroup {
                id,
                size,
                members: vec![member],
            }),
        }
    }
    groups.retain(|group| group.members.len() >= 2);
    Ok(groups)
}

impl Db {
    /// Replaces every stored group of `tool` with `groups`.
    pub fn replace_cleanup_groups(&self, tool: CleanupTool, groups: &[NewGroup]) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM cleanup_groups WHERE tool = ?", [tool.as_str()])?;
            {
                let mut add_group = tx.prepare(
                    "INSERT INTO cleanup_groups (tool, size, ignored) VALUES (?1, ?2, EXISTS \
                     (SELECT 1 FROM cleanup_ignored WHERE tool = ?1 AND members = ?3))",
                )?;
                let mut add_member = tx.prepare(
                    "INSERT OR IGNORE INTO cleanup_group_assets (group_id, asset_id, distance) \
                     SELECT ?1, id, ?3 FROM assets WHERE id = ?2",
                )?;
                for group in groups {
                    let key = members_key(group.members.iter().map(|(id, _)| *id).collect());
                    add_group.execute(params![tool.as_str(), group.size, key])?;
                    let group_id = tx.last_insert_rowid();
                    for (asset_id, distance) in &group.members {
                        add_member.execute(params![group_id, asset_id, distance])?;
                    }
                }
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Number of listed groups of `tool` and the bytes their extra copies take.
    pub fn cleanup_group_totals(&self, tool: CleanupTool) -> KhoResult<(i64, i64)> {
        self.with(|conn| {
            let sql = format!("SELECT count(*), COALESCE(sum(size * (n - 1)), 0) FROM ({LIVE_GROUPS})");
            Ok(conn.query_row(&sql, [tool.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?)
        })
    }

    /// One page of groups: most wasted bytes first, then most members.
    pub fn cleanup_group_page(&self, tool: CleanupTool, offset: u32, limit: u32) -> KhoResult<Vec<StoredGroup>> {
        self.with(|conn| {
            let sql = format!("{LIVE_GROUPS} ORDER BY g.size * (n - 1) DESC, n DESC, g.id LIMIT ?2 OFFSET ?3");
            let ids: Vec<i64> = conn
                .prepare(&sql)?
                .query_map(params![tool.as_str(), limit, offset], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            let condition = format!("g.id IN ({})", placeholders(ids.len()));
            let mut groups = members_of(conn, &condition, ids.iter().map(|id| Value::Integer(*id)).collect())?;
            groups.sort_by_key(|group| ids.iter().position(|id| *id == group.id));
            Ok(groups)
        })
    }

    /// Every group of `tool` with two visible members, dismissed ones included when `with_ignored`.
    pub fn cleanup_groups(&self, tool: CleanupTool, with_ignored: bool) -> KhoResult<Vec<StoredGroup>> {
        let condition = if with_ignored {
            "g.tool = ?"
        } else {
            "g.tool = ? AND g.ignored = 0"
        };
        self.with(|conn| members_of(conn, condition, vec![Value::Text(tool.as_str().to_string())]))
    }

    /// Hides a group for good: it stays hidden when a later run finds the same assets together again.
    pub fn ignore_cleanup_group(&self, tool: CleanupTool, group_id: i64) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            let members: Vec<i64> = tx
                .prepare("SELECT asset_id FROM cleanup_group_assets WHERE group_id = ?")?
                .query_map([group_id], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            let marked = tx.execute(
                "UPDATE cleanup_groups SET ignored = 1 WHERE id = ?1 AND tool = ?2",
                params![group_id, tool.as_str()],
            )?;
            if marked == 0 {
                return Err(KhoError::NotFound(format!("nhóm #{group_id}")));
            }
            tx.execute(
                "INSERT OR IGNORE INTO cleanup_ignored (tool, members) VALUES (?1, ?2)",
                params![tool.as_str(), members_key(members)],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Every visible file that takes part in duplicate detection; hidden Live Photo videos follow their picture.
    pub fn hash_candidates(&self) -> KhoResult<Vec<HashCandidate>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, path, size, blake3, offline FROM assets \
                 WHERE trashed_at IS NULL AND hidden_live_video = 0 AND size > 0",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(HashCandidate {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    size: row.get::<_, i64>(2)? as u64,
                    blake3: row.get(3)?,
                    offline: row.get(4)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Stores `(asset id, lowercase hex BLAKE3)` pairs.
    pub fn set_blake3_of_ids(&self, hashes: &[(i64, String)]) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            {
                let mut update = tx.prepare_cached("UPDATE assets SET blake3 = ?2 WHERE id = ?1")?;
                for (id, hash) in hashes {
                    update.execute(params![id, hash])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Readable visible pictures with the perceptual hash stored for their current content, and whether the
    /// index marks them offline.
    pub fn phash_candidates(&self, algo: &str) -> KhoResult<Vec<(AssetFile, bool, Option<Vec<u8>>)>> {
        self.with(|conn| {
            let sql = format!(
                "SELECT {FILE_COLUMNS}, a.offline, p.hash FROM assets a LEFT JOIN asset_phash p \
                 ON p.asset_id = a.id AND p.size = a.size AND p.mtime = a.mtime AND p.algo = ?1 \
                 WHERE a.kind = 'image' AND a.trashed_at IS NULL AND a.broken = 0 AND a.thumb_ok != 2 ORDER BY a.id"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map([algo], |row| Ok((file_from_row(row)?, row.get(9)?, row.get(10)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn store_phashes(&self, algo: &str, hashes: &[(AssetFile, Vec<u8>)]) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            {
                let mut upsert = tx.prepare_cached(
                    "INSERT INTO asset_phash (asset_id, size, mtime, algo, hash) SELECT ?1, ?2, ?3, ?4, ?5 \
                     FROM assets WHERE id = ?1 ON CONFLICT (asset_id) DO UPDATE SET size = ?2, mtime = ?3, \
                     algo = ?4, hash = ?5",
                )?;
                for (file, hash) in hashes {
                    upsert.execute(params![file.id, file.size, file.mtime, algo, hash])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Every visible picture, broken or not.
    pub fn cleanup_images(&self) -> KhoResult<Vec<ImageRow>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, path, size, broken, offline FROM assets WHERE kind = 'image' AND trashed_at IS NULL",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(ImageRow {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    size: row.get::<_, i64>(2)? as u64,
                    broken: row.get(3)?,
                    offline: row.get(4)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn replace_broken(&self, records: &[BrokenRecord]) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM cleanup_broken", [])?;
            for chunk in records.chunks(WRITE_BATCH) {
                let mut insert = tx.prepare_cached(
                    "INSERT OR REPLACE INTO cleanup_broken (asset_id, error, good_asset_id, matched_by) \
                     SELECT ?1, ?2, ?3, ?4 FROM assets WHERE id = ?1",
                )?;
                for record in chunk {
                    let (good_id, matched_by) = record.good_copy.unzip();
                    insert.execute(params![
                        record.asset_id,
                        record.error,
                        good_id,
                        matched_by.map(MatchedBy::as_str)
                    ])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// `(listed broken pictures, how many of them have a good copy)`. A picture a later scan found readable
    /// again and a good copy that was trashed do not count.
    pub fn broken_totals(&self) -> KhoResult<(i64, i64)> {
        self.with(|conn| {
            Ok(conn.query_row(
                "SELECT count(*), COALESCE(sum(g.id IS NOT NULL), 0) FROM cleanup_broken b \
                 JOIN assets a ON a.id = b.asset_id \
                 LEFT JOIN assets g ON g.id = b.good_asset_id AND g.trashed_at IS NULL AND g.broken = 0 \
                 WHERE a.trashed_at IS NULL AND a.broken = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?)
        })
    }

    /// Listed broken pictures whose good copy was matched by name.
    pub fn broken_with_reliable_copy(&self) -> KhoResult<Vec<i64>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT a.id FROM cleanup_broken b JOIN assets a ON a.id = b.asset_id \
                 JOIN assets g ON g.id = b.good_asset_id AND g.trashed_at IS NULL AND g.broken = 0 \
                 WHERE a.trashed_at IS NULL AND a.broken = 1 AND b.matched_by IN ('nameAndSize', 'name') ORDER BY a.id",
            )?;
            let ids = stmt.query_map([], |row| row.get(0))?;
            Ok(ids.collect::<Result<_, _>>()?)
        })
    }

    /// Broken pictures with a good copy first, then by path.
    pub fn broken_page(&self, offset: u32, limit: u32, filter: Option<BrokenFilter>) -> KhoResult<Vec<BrokenItem>> {
        let wanted = match filter {
            Some(BrokenFilter::WithGoodCopy) => "AND g.id IS NOT NULL",
            Some(BrokenFilter::WithoutGoodCopy) => "AND g.id IS NULL",
            None => "",
        };
        self.with(|conn| {
            let sql = format!(
                "SELECT {}, b.error, g.id, g.path, b.matched_by FROM cleanup_broken b \
                 JOIN assets a ON a.id = b.asset_id \
                 LEFT JOIN assets g ON g.id = b.good_asset_id AND g.trashed_at IS NULL AND g.broken = 0 \
                 WHERE a.trashed_at IS NULL AND a.broken = 1 {wanted} ORDER BY g.id IS NULL, a.path \
                 LIMIT ?1 OFFSET ?2",
                asset_columns()
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![limit, offset], |row| {
                let (asset, _) = group_asset_from_row(row)?;
                let good_id: Option<i64> = row.get(16)?;
                let good_path: Option<String> = row.get(17)?;
                let matched_by: Option<String> = row.get(18)?;
                let good_copy = match (good_id, good_path, matched_by.as_deref().and_then(MatchedBy::parse)) {
                    (Some(id), Some(path), Some(matched_by)) => Some(GoodCopy {
                        asset_id: Some(id),
                        path,
                        matched_by,
                        reliable: matched_by.reliable(),
                    }),
                    _ => None,
                };
                Ok(BrokenItem {
                    asset,
                    error: row.get(15)?,
                    good_copy,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn cleanup_finished_at(&self) -> KhoResult<FinishedAt> {
        Ok(self
            .setting(FINISHED_KEY)?
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    pub fn set_cleanup_finished(&self, tool: CleanupTool, at: &str) -> KhoResult<()> {
        let mut finished = self.cleanup_finished_at()?;
        *finished.slot(tool) = Some(at.to_string());
        let json = serde_json::to_string(&finished).map_err(|e| KhoError::Message(e.to_string()))?;
        self.set_setting(FINISHED_KEY, &json)
    }
}

const ORGANIZE_OPTIONS_KEY: &str = "organize_options";

impl Db {
    /// Options of the organize plan the user last looked at and has not applied.
    pub fn organize_options(&self) -> KhoResult<Option<OrganizeOptions>> {
        Ok(self
            .setting(ORGANIZE_OPTIONS_KEY)?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    pub fn set_organize_options(&self, options: Option<&OrganizeOptions>) -> KhoResult<()> {
        match options {
            Some(options) => {
                let json = serde_json::to_string(options).map_err(|e| KhoError::Message(e.to_string()))?;
                self.set_setting(ORGANIZE_OPTIONS_KEY, &json)
            }
            None => self.with(|conn| {
                conn.execute("DELETE FROM settings WHERE key = ?", [ORGANIZE_OPTIONS_KEY])?;
                Ok(())
            }),
        }
    }
}
