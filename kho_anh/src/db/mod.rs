//! SQLite index: a small connection pool over one WAL database, schema migrations through `user_version`.

mod albums;
mod assets;
mod cleanup;
mod cleanup_ignore;
#[cfg(test)]
mod cleanup_tests;
mod filter;
mod import;
mod ml;
mod organize;
mod people;
mod schema;
mod settings;
#[cfg(test)]
mod tests;
mod watch;

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::Duration,
};

pub use assets::{AssetFile, ThumbJob, ThumbState};
pub use cleanup::{BrokenRecord, HashCandidate, ImageRow, Member, NewGroup, StoredGroup};
pub use ml::{FaceRecord, MlJob, MlResult};
pub use organize::OrganizeRow;
use rusqlite::{Connection, OpenFlags};
pub use settings::{BackupSettings, WifiSettings};
pub use watch::{DEFAULT_FULL_SCAN_DAYS, WatchRoot};

use crate::{
    error::{KhoError, KhoResult},
    model::{AssetKind, AssetSummary},
};

const MAX_IDLE_CONNECTIONS: usize = 8;

/// Columns read by [`summary_from_row`], in order; queries alias the assets table as `a`.
pub const SUMMARY_COLUMNS: &str = "a.id, a.kind, a.width, a.height, a.taken_at, a.duration_ms, a.favorite, a.broken, a.offline, a.live_photo_video_id";

pub struct Db {
    path: PathBuf,
    idle: Mutex<Vec<Connection>>,
}

impl Db {
    pub fn open(path: &Path) -> KhoResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| KhoError::io(parent, e))?;
        }
        let mut conn = connect(path)?;
        schema::migrate(&mut conn)?;
        Ok(Self {
            path: path.to_path_buf(),
            idle: Mutex::new(vec![conn]),
        })
    }

    /// Runs `f` on a pooled connection; connections are opened on demand so readers never wait for each other.
    pub fn with<T>(&self, f: impl FnOnce(&mut Connection) -> KhoResult<T>) -> KhoResult<T> {
        let pooled = self.idle.lock().unwrap_or_else(PoisonError::into_inner).pop();
        let mut conn = match pooled {
            Some(conn) => conn,
            None => connect(&self.path)?,
        };
        let result = f(&mut conn);
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        if idle.len() < MAX_IDLE_CONNECTIONS {
            idle.push(conn);
        }
        result
    }
}

fn connect(path: &Path) -> KhoResult<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_secs(10))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(conn)
}

pub fn summary_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AssetSummary> {
    let kind: String = row.get(1)?;
    Ok(AssetSummary {
        id: row.get(0)?,
        kind: AssetKind::parse(&kind).unwrap_or(AssetKind::Image),
        width: row.get(2)?,
        height: row.get(3)?,
        taken_at: row.get(4)?,
        duration_ms: row.get(5)?,
        favorite: row.get(6)?,
        broken: row.get(7)?,
        offline: row.get(8)?,
        live_photo_video_id: row.get(9)?,
    })
}

/// Local wall-clock time in the format used everywhere in the database.
pub fn now_local() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// `?, ?, ?` for an `IN (...)` list.
pub fn placeholders(count: usize) -> String {
    let mut text = "?, ".repeat(count);
    text.truncate(text.len().saturating_sub(2));
    text
}
