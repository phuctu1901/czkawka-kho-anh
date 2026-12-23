//! The server's own SQLite database in `data_dir`: the owner account, sessions, API keys, and one row per
//! uploaded asset so a phone is never asked for the same bytes twice.

mod accounts;
mod albums;
mod assets;
mod sync;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

pub use accounts::{ApiKeyInfo, NewApiKey, OwnerInfo, SessionInfo};
pub(crate) use accounts::{Credential, Owner};
pub(crate) use albums::{AlbumAdd, AlbumRow};
pub(crate) use assets::{AssetRow, NewAsset};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::Connection;

use crate::ServerError;

/// File name of the database inside `data_dir`.
pub const DATABASE_FILE: &str = "server.sqlite3";

const MIGRATIONS: &[&str] = &["
    CREATE TABLE owner (
        id TEXT PRIMARY KEY,
        email TEXT NOT NULL,
        name TEXT NOT NULL,
        password_hash TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        update_seq INTEGER NOT NULL
    );
    CREATE TABLE sessions (
        id TEXT PRIMARY KEY,
        token_hash BLOB NOT NULL UNIQUE,
        device_type TEXT,
        device_model TEXT,
        app_version TEXT,
        created_at TEXT NOT NULL,
        last_seen_at TEXT NOT NULL
    );
    CREATE TABLE api_keys (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        key_hash BLOB NOT NULL UNIQUE,
        created_at TEXT NOT NULL
    );
    CREATE TABLE assets (
        id TEXT PRIMARY KEY,
        sha1 BLOB NOT NULL UNIQUE,
        blake3 TEXT NOT NULL,
        size INTEGER NOT NULL,
        original_file_name TEXT NOT NULL,
        relative_path TEXT,
        kind TEXT NOT NULL,
        file_created_at TEXT,
        file_modified_at TEXT,
        uploaded_at TEXT NOT NULL,
        duration_ms INTEGER,
        is_favorite INTEGER NOT NULL,
        visibility TEXT NOT NULL,
        live_photo_video_id TEXT,
        device_id TEXT,
        device_asset_id TEXT,
        session_id TEXT,
        update_seq INTEGER NOT NULL
    );
    CREATE INDEX assets_by_update ON assets (update_seq);
    CREATE TABLE deleted_assets (
        update_seq INTEGER PRIMARY KEY,
        asset_id TEXT NOT NULL
    );
    CREATE TABLE asset_metadata (
        asset_id TEXT NOT NULL,
        key TEXT NOT NULL,
        value TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        update_seq INTEGER NOT NULL,
        PRIMARY KEY (asset_id, key)
    );
    CREATE INDEX asset_metadata_by_update ON asset_metadata (update_seq);
    CREATE TABLE albums (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        description TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        update_seq INTEGER NOT NULL
    );
    CREATE TABLE album_assets (
        album_id TEXT NOT NULL,
        asset_id TEXT NOT NULL,
        update_seq INTEGER NOT NULL,
        PRIMARY KEY (album_id, asset_id)
    );
    CREATE TABLE checkpoints (
        session_id TEXT NOT NULL,
        type TEXT NOT NULL,
        ack TEXT NOT NULL,
        PRIMARY KEY (session_id, type)
    );
    CREATE TABLE counters (
        name TEXT PRIMARY KEY,
        value INTEGER NOT NULL
    );
    INSERT INTO counters (name, value) VALUES ('update_seq', 0);
"];

/// Handle to the database; cheap to clone, usable while the server runs or without it (account setup).
#[derive(Clone)]
pub struct Store {
    connection: Arc<Mutex<Connection>>,
    path: PathBuf,
}

/// `2024-03-05T10:00:00.000Z`, the form every Immich date takes on the wire.
pub(crate) fn to_wire(instant: DateTime<Utc>) -> String {
    instant.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub(crate) fn now_wire() -> String {
    to_wire(Utc::now())
}

pub(crate) fn parse_wire(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|date| date.with_timezone(&Utc))
}

impl Store {
    /// Opens (creating and migrating as needed) the database in `data_dir`.
    pub fn open(data_dir: &Path) -> Result<Self, ServerError> {
        fs::create_dir_all(data_dir).map_err(|source| ServerError::io(data_dir, source))?;
        let path = data_dir.join(DATABASE_FILE);
        let mut connection = Connection::open(&path)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.busy_timeout(std::time::Duration::from_secs(10))?;
        migrate(&mut connection)?;
        restrict_permissions(&path);
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            path,
        })
    }

    /// Where the database file is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The next value of the counter that orders every change the sync stream reports.
pub(crate) fn next_update_seq(connection: &Connection) -> rusqlite::Result<i64> {
    connection.query_row(
        "UPDATE counters SET value = value + 1 WHERE name = 'update_seq' RETURNING value",
        [],
        |row| row.get(0),
    )
}

fn migrate(connection: &mut Connection) -> Result<(), ServerError> {
    let current: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let done = usize::try_from(current).map_err(|_| ServerError::SchemaTooNew(current))?;
    if done > MIGRATIONS.len() {
        return Err(ServerError::SchemaTooNew(current));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(done) {
        let transaction = connection.transaction()?;
        transaction.execute_batch(sql)?;
        transaction.pragma_update(None, "user_version", index + 1)?;
        transaction.commit()?;
    }
    Ok(())
}

/// The database holds password and token hashes; keep other local users out.
#[cfg(unix)]
fn restrict_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    if let Err(error) = fs::set_permissions(path, fs::Permissions::from_mode(0o600)) {
        log::warn!("Cannot restrict permissions of {path:?}: {error}");
    }
}

#[cfg(not(unix))]
fn restrict_permissions(_: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_migrates_and_reopens() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let version: i64 = store
            .lock()
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, MIGRATIONS.len() as i64);
        let mode: String = store
            .lock()
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        assert_eq!(next_update_seq(&store.lock()).unwrap(), 1);
        drop(store);
        let store = Store::open(folder.path()).unwrap();
        assert_eq!(next_update_seq(&store.lock()).unwrap(), 2);
    }

    #[test]
    fn a_newer_schema_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.lock().pragma_update(None, "user_version", 99).unwrap();
        drop(store);
        assert!(matches!(Store::open(folder.path()), Err(ServerError::SchemaTooNew(99))));
    }

    #[test]
    fn wire_dates_round_trip() {
        let date = parse_wire("2024-03-05T10:00:00.123+07:00").unwrap();
        assert_eq!(to_wire(date), "2024-03-05T03:00:00.123Z");
        assert_eq!(parse_wire("yesterday"), None);
    }
}
