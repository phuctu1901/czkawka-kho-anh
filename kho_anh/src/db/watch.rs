//! What the folder watcher remembers between runs.

use rusqlite::{OptionalExtension, params};

use super::Db;
use crate::error::KhoResult;

const FULL_SCAN_DAYS_KEY: &str = "full_scan_interval_days";
const LAST_CHANGE_KEY: &str = "last_change_at";
pub const DEFAULT_FULL_SCAN_DAYS: u32 = 7;
pub const MAX_FULL_SCAN_DAYS: u32 = 90;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WatchRoot {
    /// Identifies the volume's event history; a new value means older event ids cannot be replayed.
    pub volume_uuid: Option<String>,
    /// Last event whose changes are in the index.
    pub event_id: Option<u64>,
    /// Unix seconds of the last full comparison of the root with the index.
    pub full_scan_at: Option<i64>,
}

impl Db {
    pub fn watch_root(&self, root: &str) -> KhoResult<Option<WatchRoot>> {
        self.with(|conn| {
            Ok(conn
                .query_row(
                    "SELECT volume_uuid, event_id, full_scan_at FROM watch_roots WHERE root = ?",
                    [root],
                    |row| {
                        Ok(WatchRoot {
                            volume_uuid: row.get(0)?,
                            event_id: row.get::<_, Option<i64>>(1)?.and_then(|id| u64::try_from(id).ok()),
                            full_scan_at: row.get(2)?,
                        })
                    },
                )
                .optional()?)
        })
    }

    /// Records that every event up to `event_id` of the history `volume_uuid` is in the index.
    pub fn save_watch_position(&self, root: &str, volume_uuid: Option<&str>, event_id: u64) -> KhoResult<()> {
        let event_id = i64::try_from(event_id).unwrap_or(i64::MAX);
        self.with(|conn| {
            conn.execute(
                "INSERT INTO watch_roots (root, volume_uuid, event_id) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (root) DO UPDATE SET volume_uuid = ?2, event_id = ?3",
                params![root, volume_uuid, event_id],
            )?;
            Ok(())
        })
    }

    pub fn note_full_scan(&self, roots: &[String], at: i64) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            for root in roots {
                tx.execute(
                    "INSERT INTO watch_roots (root, full_scan_at) VALUES (?1, ?2) \
                     ON CONFLICT (root) DO UPDATE SET full_scan_at = ?2",
                    params![root, at],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Days between two full comparisons of a root with the index, the watcher's safety net.
    pub fn full_scan_interval_days(&self) -> KhoResult<u32> {
        Ok(self
            .setting(FULL_SCAN_DAYS_KEY)?
            .and_then(|days| days.parse().ok())
            .map_or(DEFAULT_FULL_SCAN_DAYS, |days: u32| days.clamp(1, MAX_FULL_SCAN_DAYS)))
    }

    pub fn set_full_scan_interval_days(&self, days: u32) -> KhoResult<()> {
        self.set_setting(FULL_SCAN_DAYS_KEY, &days.clamp(1, MAX_FULL_SCAN_DAYS).to_string())
    }

    pub fn last_change_at(&self) -> KhoResult<Option<String>> {
        self.setting(LAST_CHANGE_KEY)
    }

    pub fn set_last_change_at(&self, at: &str) -> KhoResult<()> {
        self.set_setting(LAST_CHANGE_KEY, at)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::schema, *};

    /// A database written before the watcher existed: four migrations applied, no `watch_roots` table.
    #[test]
    fn database_without_watch_state_is_upgraded_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let old = rusqlite::Connection::open(&path).unwrap();
        for sql in schema::MIGRATIONS.iter().take(4) {
            old.execute_batch(sql).unwrap();
        }
        old.pragma_update(None, "user_version", 4).unwrap();
        old.execute(
            "INSERT INTO assets (path, folder, file_name, stem_key, ext, size, mtime, kind) \
             VALUES ('/lib/a.jpg', '/lib', 'a.jpg', 'a', 'jpg', 10, 1, 'image')",
            [],
        )
        .unwrap();
        old.execute("INSERT INTO settings (key, value) VALUES ('roots', '[\"/lib\"]')", [])
            .unwrap();
        drop(old);

        let db = Db::open(&path).unwrap();
        let version: usize = db
            .with(|conn| Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?))
            .unwrap();
        assert_eq!(version, schema::MIGRATIONS.len());
        assert_eq!(version, 5);
        assert_eq!(db.roots().unwrap(), ["/lib"]);
        assert_eq!(db.visible_asset_count().unwrap(), 1);
        assert_eq!(db.watch_root("/lib").unwrap(), None);
        assert_eq!(db.full_scan_interval_days().unwrap(), DEFAULT_FULL_SCAN_DAYS);
    }

    #[test]
    fn watch_position_and_full_scan_time_are_kept_per_root() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("library.db")).unwrap();
        db.note_full_scan(&["/a".to_string(), "/b".to_string()], 100).unwrap();
        db.save_watch_position("/a", Some("UUID-1"), 42).unwrap();
        db.save_watch_position("/a", Some("UUID-1"), 50).unwrap();
        assert_eq!(
            db.watch_root("/a").unwrap(),
            Some(WatchRoot {
                volume_uuid: Some("UUID-1".to_string()),
                event_id: Some(50),
                full_scan_at: Some(100),
            })
        );
        assert_eq!(
            db.watch_root("/b").unwrap(),
            Some(WatchRoot {
                full_scan_at: Some(100),
                ..WatchRoot::default()
            })
        );
        db.set_full_scan_interval_days(0).unwrap();
        assert_eq!(db.full_scan_interval_days().unwrap(), 1);
        db.set_full_scan_interval_days(30).unwrap();
        assert_eq!(db.full_scan_interval_days().unwrap(), 30);
    }
}
