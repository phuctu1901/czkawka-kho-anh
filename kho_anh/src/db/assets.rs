use rusqlite::{OptionalExtension, params, params_from_iter, types::Value};

use super::{Db, SUMMARY_COLUMNS, filter, now_local, placeholders, summary_from_row};
use crate::{
    error::{KhoError, KhoResult},
    model::{
        AlbumRef, AssetDetail, AssetFilter, AssetKind, AssetPerson, AssetSummary, DateSource, MapPoint, Memory,
        TimelineBucket,
    },
};

/// What the media server needs to know about a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetFile {
    pub id: i64,
    pub path: String,
    pub kind: AssetKind,
    pub size: i64,
    pub mtime: i64,
    pub width: u32,
    pub height: u32,
    pub broken: bool,
    /// No decoder could make a picture of it (videos in formats nothing here reads).
    pub thumb_failed: bool,
}

/// An asset still waiting for its timeline thumbnail.
pub type ThumbJob = AssetFile;

pub(super) const FILE_COLUMNS: &str =
    "a.id, a.path, a.kind, a.size, a.mtime, a.width, a.height, a.broken, a.thumb_ok = 2";

pub(super) fn file_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AssetFile> {
    let kind: String = row.get(2)?;
    Ok(AssetFile {
        id: row.get(0)?,
        path: row.get(1)?,
        kind: AssetKind::parse(&kind).unwrap_or(AssetKind::Image),
        size: row.get(3)?,
        mtime: row.get(4)?,
        width: row.get(5)?,
        height: row.get(6)?,
        broken: row.get(7)?,
        thumb_failed: row.get(8)?,
    })
}

/// Thumbnail state stored in `assets.thumb_ok`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThumbState {
    Pending = 0,
    Ready = 1,
    Failed = 2,
}

impl Db {
    pub fn timeline_buckets(&self, filter: &AssetFilter) -> KhoResult<Vec<TimelineBucket>> {
        let (condition, params) = filter::where_clause(filter);
        let sql = format!(
            "SELECT COALESCE(substr(a.taken_at, 1, 7), 'undated') AS bucket, count(*) FROM assets a WHERE {condition} \
             GROUP BY bucket ORDER BY bucket = 'undated', bucket DESC"
        );
        self.with(|conn| {
            let mut stmt = conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(params), |row| {
                Ok(TimelineBucket {
                    key: row.get(0)?,
                    count: row.get(1)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn bucket_assets(&self, key: &str, filter: &AssetFilter) -> KhoResult<Vec<AssetSummary>> {
        let (bucket, bucket_params) = filter::bucket_condition(key)
            .ok_or_else(|| KhoError::Message(format!("Nhóm thời gian không hợp lệ: {key}")))?;
        let (condition, mut params) = filter::where_clause(filter);
        params.extend(bucket_params);
        let sql = format!(
            "SELECT {SUMMARY_COLUMNS} FROM assets a WHERE {condition} AND {bucket} \
             ORDER BY a.taken_at DESC, a.file_name DESC, a.id DESC"
        );
        self.query_summaries(&sql, params)
    }

    pub fn query_summaries(&self, sql: &str, params: Vec<Value>) -> KhoResult<Vec<AssetSummary>> {
        self.with(|conn| {
            let mut stmt = conn.prepare_cached(sql)?;
            let rows = stmt.query_map(params_from_iter(params), summary_from_row)?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn asset_detail(&self, id: i64) -> KhoResult<AssetDetail> {
        self.with(|conn| {
            let sql = format!(
                "SELECT {SUMMARY_COLUMNS}, a.path, a.file_name, a.size, a.mtime, a.date_source, a.make, a.model, a.lens, \
                 a.f_number, a.exposure, a.iso, a.focal, a.lat, a.lon, a.trashed_at FROM assets a WHERE a.id = ?"
            );
            let detail = conn
                .query_row(&sql, [id], |row| {
                    let date_source: Option<String> = row.get(14)?;
                    let mtime: i64 = row.get(13)?;
                    Ok(AssetDetail {
                        summary: summary_from_row(row)?,
                        path: row.get(10)?,
                        file_name: row.get(11)?,
                        size: row.get(12)?,
                        modified_at: local_time_from_nanos(mtime),
                        date_source: date_source.as_deref().and_then(DateSource::parse),
                        make: row.get(15)?,
                        model: row.get(16)?,
                        lens: row.get(17)?,
                        f_number: row.get(18)?,
                        exposure_time: row.get(19)?,
                        iso: row.get(20)?,
                        focal_length: row.get(21)?,
                        latitude: row.get(22)?,
                        longitude: row.get(23)?,
                        trashed_at: row.get(24)?,
                        albums: Vec::new(),
                        people: Vec::new(),
                        // Filled in by `Library::asset_detail`, which knows the backup.
                        backup_state: crate::backup::BackupState::None,
                    })
                })
                .optional()?
                .ok_or_else(|| KhoError::NotFound(format!("ảnh #{id}")))?;
            let mut albums_stmt = conn.prepare_cached(
                "SELECT al.id, al.name FROM albums al JOIN album_assets aa ON aa.album_id = al.id \
                 WHERE aa.asset_id = ? ORDER BY al.name",
            )?;
            let albums = albums_stmt
                .query_map([id], |row| {
                    Ok(AlbumRef {
                        id: row.get(0)?,
                        name: row.get(1)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            let mut people_stmt = conn.prepare_cached(
                "SELECT p.id, p.name, f.id FROM faces f JOIN people p ON p.id = f.person_id \
                 WHERE f.asset_id = ? AND p.hidden = 0 ORDER BY f.x1",
            )?;
            let people = people_stmt
                .query_map([id], |row| {
                    Ok(AssetPerson {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        face_id: row.get(2)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            Ok(AssetDetail {
                albums,
                people,
                ..detail
            })
        })
    }

    pub fn asset_file(&self, id: i64) -> KhoResult<AssetFile> {
        self.with(|conn| {
            let sql = format!("SELECT {FILE_COLUMNS} FROM assets a WHERE a.id = ?");
            conn.query_row(&sql, [id], file_from_row)
                .optional()?
                .ok_or_else(|| KhoError::NotFound(format!("ảnh #{id}")))
        })
    }

    /// Visible, readable assets whose timeline thumbnail was never made.
    pub fn pending_thumbs(&self) -> KhoResult<Vec<ThumbJob>> {
        self.with(|conn| {
            let sql = format!(
                "SELECT {FILE_COLUMNS} FROM assets a WHERE a.thumb_ok = 0 AND a.broken = 0 AND a.offline = 0 \
                 AND a.hidden_live_video = 0 ORDER BY a.taken_at IS NULL, a.taken_at DESC, a.id DESC"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map([], file_from_row)?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Records a thumbnail attempt; `dimensions` fills in a size the metadata pass could not read.
    pub fn set_thumb_state(
        &self,
        id: i64,
        state: ThumbState,
        broken: bool,
        dimensions: Option<(u32, u32)>,
    ) -> KhoResult<()> {
        self.with(|conn| {
            conn.execute(
                "UPDATE assets SET thumb_ok = ?2, broken = ?3 WHERE id = ?1",
                params![id, state as i64, broken],
            )?;
            Ok(())
        })?;
        dimensions.map_or(Ok(()), |size| self.fill_dimensions(id, size))
    }

    pub fn fill_dimensions(&self, id: i64, (width, height): (u32, u32)) -> KhoResult<()> {
        self.with(|conn| {
            conn.execute(
                "UPDATE assets SET width = ?2, height = ?3 WHERE id = ?1 AND (width = 0 OR height = 0)",
                params![id, width, height],
            )?;
            Ok(())
        })
    }

    pub fn set_favorite(&self, ids: &[i64], favorite: bool) -> KhoResult<()> {
        self.update_ids(
            "UPDATE assets SET favorite = ? WHERE id IN",
            vec![Value::Integer(i64::from(favorite))],
            ids,
        )
    }

    /// Trashing a Live Photo trashes its hidden video too, so the pair stays together.
    pub fn trash_assets(&self, ids: &[i64]) -> KhoResult<()> {
        let ids = self.with_live_videos(ids)?;
        self.update_ids(
            "UPDATE assets SET trashed_at = ? WHERE trashed_at IS NULL AND id IN",
            vec![Value::Text(now_local())],
            &ids,
        )
    }

    pub fn restore_assets(&self, ids: &[i64]) -> KhoResult<()> {
        let ids = self.with_live_videos(ids)?;
        self.update_ids("UPDATE assets SET trashed_at = NULL WHERE id IN", Vec::new(), &ids)
    }

    fn update_ids(&self, sql_prefix: &str, mut params: Vec<Value>, ids: &[i64]) -> KhoResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let sql = format!("{sql_prefix} ({})", placeholders(ids.len()));
        params.extend(ids.iter().map(|id| Value::Integer(*id)));
        self.with(|conn| {
            conn.execute(&sql, params_from_iter(params))?;
            Ok(())
        })
    }

    fn with_live_videos(&self, ids: &[i64]) -> KhoResult<Vec<i64>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT live_photo_video_id FROM assets WHERE live_photo_video_id IS NOT NULL AND id IN ({})",
            placeholders(ids.len())
        );
        self.with(|conn| {
            let mut stmt = conn.prepare(&sql)?;
            let videos = stmt.query_map(params_from_iter(ids), |row| row.get::<_, i64>(0))?;
            let mut all = ids.to_vec();
            for video in videos {
                all.push(video?);
            }
            all.sort_unstable();
            all.dedup();
            Ok(all)
        })
    }

    /// Trashed assets (all, or only `ids`) with their paths, Live Photo videos included.
    pub fn trashed_files(&self, ids: Option<&[i64]>) -> KhoResult<Vec<(i64, String)>> {
        let (condition, params) = match ids {
            Some(ids) => (format!("AND id IN ({})", placeholders(ids.len())), ids.to_vec()),
            None => (String::new(), Vec::new()),
        };
        let sql = format!(
            "SELECT id, path FROM assets WHERE trashed_at IS NOT NULL {condition} \
             UNION SELECT v.id, v.path FROM assets v JOIN assets i ON i.live_photo_video_id = v.id \
             WHERE i.trashed_at IS NOT NULL {}",
            condition.replace("id IN", "i.id IN")
        );
        let all_params: Vec<i64> = params.iter().chain(params.iter()).copied().collect();
        self.with(|conn| {
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(all_params), |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    pub fn delete_assets(&self, ids: &[i64]) -> KhoResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let sql = format!("DELETE FROM assets WHERE id IN ({})", placeholders(ids.len()));
        self.with(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                &format!(
                    "UPDATE assets SET live_photo_video_id = NULL WHERE live_photo_video_id IN ({})",
                    placeholders(ids.len())
                ),
                params_from_iter(ids),
            )?;
            tx.execute(&sql, params_from_iter(ids))?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Same month and day in earlier years; only dates read from the file itself count, a folder year is not a day.
    pub fn memories(&self, today: &str) -> KhoResult<Vec<Memory>> {
        let date = chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d")
            .map_err(|_| KhoError::Message(format!("Ngày không hợp lệ: {today}")))?;
        let current_year = chrono::Datelike::year(&date);
        let month_day = date.format("%m-%d").to_string();
        let sql = format!(
            "SELECT {SUMMARY_COLUMNS} FROM assets a WHERE a.trashed_at IS NULL AND a.hidden_live_video = 0 \
             AND a.date_source IN ('exif', 'fileName') AND substr(a.taken_at, 6, 5) = ? \
             AND CAST(substr(a.taken_at, 1, 4) AS INTEGER) < ? ORDER BY a.taken_at DESC"
        );
        let assets = self.query_summaries(
            &sql,
            vec![Value::Text(month_day), Value::Integer(i64::from(current_year))],
        )?;
        let mut memories: Vec<Memory> = Vec::new();
        for asset in assets {
            let Some(year) = asset
                .taken_at
                .as_deref()
                .and_then(|t| t.get(..4))
                .and_then(|y| y.parse::<i32>().ok())
            else {
                continue;
            };
            match memories.last_mut() {
                Some(memory) if memory.year == year => memory.assets.push(asset),
                _ => memories.push(Memory {
                    year,
                    years_ago: current_year - year,
                    assets: vec![asset],
                }),
            }
        }
        Ok(memories)
    }

    pub fn map_points(&self, filter: &AssetFilter) -> KhoResult<Vec<MapPoint>> {
        let (condition, params) = filter::where_clause(filter);
        let sql = format!(
            "SELECT a.id, a.lat, a.lon FROM assets a WHERE {condition} AND a.lat IS NOT NULL AND a.lon IS NOT NULL \
             ORDER BY a.taken_at DESC"
        );
        self.with(|conn| {
            let mut stmt = conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(params), |row| {
                Ok(MapPoint {
                    id: row.get(0)?,
                    lat: row.get(1)?,
                    lon: row.get(2)?,
                })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Assets shown in the timeline (not trashed, not hidden Live Photo videos).
    pub fn visible_asset_count(&self) -> KhoResult<i64> {
        self.with(|conn| {
            Ok(conn.query_row(
                "SELECT count(*) FROM assets WHERE trashed_at IS NULL AND hidden_live_video = 0",
                [],
                |row| row.get(0),
            )?)
        })
    }
}

/// Modification time stored as nanoseconds since the epoch, shown as local wall-clock time.
pub fn local_time_from_nanos(nanos: i64) -> String {
    chrono::DateTime::from_timestamp_nanos(nanos)
        .with_timezone(&chrono::Local)
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string()
}
