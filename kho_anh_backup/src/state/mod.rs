//! Local record of what is on Drive and what is still to do. A cache of the remote truth:
//! losing it costs a manifest download and re-hashing, never a re-upload.

mod queries;
#[cfg(test)]
mod tests;

use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    error::{BackupError, Result},
    keys::ObjectId,
};

const SCHEMA_VERSION: i32 = 2;
/// Meta flag: the remote manifest no longer matches the state and must be published again.
pub(crate) const META_DIRTY: &str = "manifest_dirty";

const SCHEMA: &str = "
CREATE TABLE files (
    rel_path TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    mtime_ns INTEGER NOT NULL,
    object_id TEXT,
    status INTEGER NOT NULL,
    error TEXT,
    last_seen_run INTEGER NOT NULL DEFAULT 0,
    error_kind TEXT
) WITHOUT ROWID;
CREATE INDEX files_object ON files (object_id);
CREATE TABLE objects (
    object_id TEXT PRIMARY KEY,
    blake3 TEXT NOT NULL,
    plain_size INTEGER NOT NULL,
    cipher_size INTEGER NOT NULL,
    cipher_md5 TEXT NOT NULL,
    drive_file_id TEXT,
    session_uri TEXT,
    upload_offset INTEGER NOT NULL DEFAULT 0,
    temp_name TEXT
) WITHOUT ROWID;
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
";

pub(crate) const STATUS_PENDING: i64 = 0;
pub(crate) const STATUS_UPLOADING: i64 = 1;
pub(crate) const STATUS_UPLOADED: i64 = 2;
pub(crate) const STATUS_FAILED: i64 = 3;

/// A file the caller wants backed up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    pub absolute_path: std::path::PathBuf,
    /// Path relative to the library root, `/` separated; the identity of the file in the backup.
    pub relative_path: String,
    pub size: u64,
    /// Modification time in nanoseconds since the Unix epoch.
    pub mtime_ns: i64,
}

/// Backup state of one library file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileState {
    Pending,
    /// A resumable session is open; `offset` bytes of ciphertext are known to be on Drive.
    Uploading {
        session_uri: String,
        offset: u64,
    },
    Uploaded,
    Failed(String),
}

/// `FileState` without its payload, for bulk listings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileStatus {
    Pending,
    Uploading,
    Uploaded,
    Failed,
}

impl FileStatus {
    pub(crate) fn from_code(code: i64) -> Self {
        match code {
            STATUS_UPLOADING => Self::Uploading,
            STATUS_UPLOADED => Self::Uploaded,
            STATUS_FAILED => Self::Failed,
            _ => Self::Pending,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRecord {
    pub relative_path: String,
    pub size: u64,
    pub mtime_ns: i64,
    pub object_id: Option<ObjectId>,
    pub state: FileState,
}

/// An open resumable upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadSession {
    pub session_uri: String,
    pub offset: u64,
    /// File name of the ciphertext inside the cache directory.
    pub temp_name: String,
}

/// One encrypted object, uploaded (`drive_file_id`) or in flight (`upload`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectRecord {
    pub object_id: ObjectId,
    pub blake3: String,
    pub plain_size: u64,
    pub cipher_size: u64,
    pub cipher_md5: String,
    pub drive_file_id: Option<String>,
    pub upload: Option<UploadSession>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StateCounts {
    pub pending: u64,
    pub uploading: u64,
    pub uploaded: u64,
    pub failed: u64,
    pub uploaded_bytes: u64,
    pub total_bytes: u64,
}

impl StateCounts {
    pub fn total(&self) -> u64 {
        self.pending + self.uploading + self.uploaded + self.failed
    }
}

/// What a run has to do with one input file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Already uploaded with the same size and mtime.
    Skip,
    /// Needs encrypting, unless `resume` names an interrupted upload of the same content.
    Work { resume: Option<ObjectId> },
}

/// SQLite-backed state. All methods are safe to call from several threads.
pub struct StateStore {
    conn: Mutex<Connection>,
}

impl StateStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(BackupError::io(format!("create {parent:?}")))?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let version: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        match version {
            0 => {
                conn.execute_batch(SCHEMA)?;
                conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            1 => {
                conn.execute_batch("ALTER TABLE files ADD COLUMN error_kind TEXT;")?;
                conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            SCHEMA_VERSION => {}
            other => {
                return Err(BackupError::Protocol(format!(
                    "state database schema {other} is newer than this build ({SCHEMA_VERSION})"
                )));
            }
        }
        Ok(Self { conn: Mutex::new(conn) })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .lock()
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| row.get(0))
            .optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.lock().execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete_meta(&self, key: &str) -> Result<()> {
        self.lock().execute("DELETE FROM meta WHERE key = ?1", [key])?;
        Ok(())
    }

    pub(crate) fn meta_u64(&self, key: &str) -> Result<u64> {
        Ok(self.meta(key)?.and_then(|value| value.parse().ok()).unwrap_or(0))
    }

    /// Starts a run and returns its number, used to tell which files the caller still lists.
    pub fn begin_run(&self) -> Result<u64> {
        let run = self.meta_u64("run")? + 1;
        self.set_meta("run", &run.to_string())?;
        Ok(run)
    }

    /// Forgets everything: the state belonged to another Drive folder or account.
    pub fn reset(&self) -> Result<()> {
        self.lock()
            .execute_batch("DELETE FROM files; DELETE FROM objects; DELETE FROM meta;")?;
        Ok(())
    }

    /// Records that this content is encrypted in the cache and a resumable session is open.
    pub fn begin_upload(&self, rel_path: &str, object: &ObjectRecord) -> Result<()> {
        let session = object
            .upload
            .as_ref()
            .ok_or_else(|| BackupError::Protocol("begin_upload needs an upload session".to_owned()))?;
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO objects (object_id, blake3, plain_size, cipher_size, cipher_md5, drive_file_id, session_uri, \
             upload_offset, temp_name) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, ?8) \
             ON CONFLICT (object_id) DO UPDATE SET blake3 = ?2, plain_size = ?3, cipher_size = ?4, cipher_md5 = ?5, \
             session_uri = ?6, upload_offset = ?7, temp_name = ?8 WHERE drive_file_id IS NULL",
            params![
                object.object_id.as_str(),
                object.blake3,
                object.plain_size as i64,
                object.cipher_size as i64,
                object.cipher_md5,
                session.session_uri,
                session.offset as i64,
                session.temp_name
            ],
        )?;
        tx.execute(
            "UPDATE files SET object_id = ?2, status = ?3, error = NULL WHERE rel_path = ?1",
            params![rel_path, object.object_id.as_str(), STATUS_UPLOADING],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_upload_offset(&self, object_id: &ObjectId, offset: u64) -> Result<()> {
        self.lock().execute(
            "UPDATE objects SET upload_offset = ?2 WHERE object_id = ?1 AND drive_file_id IS NULL",
            params![object_id.as_str(), offset as i64],
        )?;
        Ok(())
    }

    /// The object is on Drive and verified. Every file waiting on it becomes uploaded.
    pub fn finish_upload(&self, object_id: &ObjectId, drive_file_id: &str) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE objects SET drive_file_id = ?2, session_uri = NULL, upload_offset = 0, temp_name = NULL \
             WHERE object_id = ?1",
            params![object_id.as_str(), drive_file_id],
        )?;
        tx.execute(
            "UPDATE files SET status = ?2, error = NULL WHERE object_id = ?1 AND status = ?3",
            params![object_id.as_str(), STATUS_UPLOADED, STATUS_UPLOADING],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Drops an unfinished upload (expired session, bad checksum). Its files go back to pending.
    pub fn abandon_upload(&self, object_id: &ObjectId) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let deleted = tx.execute(
            "DELETE FROM objects WHERE object_id = ?1 AND drive_file_id IS NULL",
            [object_id.as_str()],
        )?;
        if deleted > 0 {
            tx.execute(
                "UPDATE files SET status = ?2, object_id = NULL WHERE object_id = ?1",
                params![object_id.as_str(), STATUS_PENDING],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The file's content is already on Drive as `object_id` (deduplicated).
    pub fn mark_file_uploaded(&self, rel_path: &str, object_id: &ObjectId) -> Result<()> {
        self.lock().execute(
            "UPDATE files SET object_id = ?2, status = ?3, error = NULL WHERE rel_path = ?1",
            params![rel_path, object_id.as_str(), STATUS_UPLOADED],
        )?;
        Ok(())
    }

    pub fn mark_file_failed(&self, rel_path: &str, error: &BackupError) -> Result<()> {
        self.lock().execute(
            "UPDATE files SET status = ?2, error = ?3, error_kind = ?4 WHERE rel_path = ?1",
            params![rel_path, STATUS_FAILED, error.to_string(), error.kind().code()],
        )?;
        Ok(())
    }

    /// The library file `old_rel` now lives at `new_rel` with the same content: its record (uploaded, or an
    /// upload in flight) follows it, so the next manifest lists only the new path and nothing is read or
    /// uploaded again. A record already at `new_rel` is replaced. Returns false when `old_rel` is unknown.
    pub fn rename_file(&self, old_rel: &str, new_rel: &str) -> Result<bool> {
        if old_rel == new_rel {
            return Ok(self.file(old_rel)?.is_some());
        }
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let status: Option<i64> = tx
            .query_row("SELECT status FROM files WHERE rel_path = ?1", [old_rel], |row| {
                row.get(0)
            })
            .optional()?;
        let Some(status) = status else {
            return Ok(false);
        };
        let replaced_uploaded = tx.execute(
            "DELETE FROM files WHERE rel_path = ?1 AND status = ?2",
            params![new_rel, STATUS_UPLOADED],
        )?;
        tx.execute("DELETE FROM files WHERE rel_path = ?1", [new_rel])?;
        tx.execute(
            "UPDATE files SET rel_path = ?2 WHERE rel_path = ?1",
            params![old_rel, new_rel],
        )?;
        if status == STATUS_UPLOADED || replaced_uploaded > 0 {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES (?1, '1') ON CONFLICT (key) DO UPDATE SET value = '1'",
                [META_DIRTY],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Forgets unfinished work for files the caller no longer lists (deleted or moved before
    /// their upload completed), so their sessions and cached ciphertext do not linger.
    pub fn drop_unfinished_not_seen_in(&self, run: u64) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM files WHERE status != ?1 AND last_seen_run < ?2",
            params![STATUS_UPLOADED, run as i64],
        )?;
        tx.execute(
            "DELETE FROM objects WHERE drive_file_id IS NULL AND NOT EXISTS \
             (SELECT 1 FROM files f WHERE f.object_id = objects.object_id)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Removes objects and the files stored in them, after they were deleted on Drive.
    pub fn remove_objects(&self, object_ids: &[ObjectId]) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        for object_id in object_ids {
            tx.execute("DELETE FROM files WHERE object_id = ?1", [object_id.as_str()])?;
            tx.execute("DELETE FROM objects WHERE object_id = ?1", [object_id.as_str()])?;
        }
        tx.commit()?;
        Ok(())
    }
}
