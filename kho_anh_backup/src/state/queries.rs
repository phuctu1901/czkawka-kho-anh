//! Read side of the state store, run planning and manifest exchange.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Row, params};

use super::{
    FileRecord, FileState, FileStatus, ObjectRecord, Plan, STATUS_FAILED, STATUS_PENDING, STATUS_UPLOADED,
    STATUS_UPLOADING, SourceFile, StateCounts, StateStore, UploadSession,
};
use crate::{
    error::{ErrorKind, FileFailure, Result},
    keys::ObjectId,
    manifest::{Manifest, ManifestFile, ManifestObject},
};

const OBJECT_COLUMNS: &str = "o.object_id, o.blake3, o.plain_size, o.cipher_size, o.cipher_md5, o.drive_file_id, o.session_uri, o.upload_offset, o.temp_name";

fn parse_object_id(text: &str) -> rusqlite::Result<ObjectId> {
    ObjectId::parse(text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("bad object id {text:?}").into(),
        )
    })
}

fn object_from_row(row: &Row<'_>, first: usize) -> rusqlite::Result<ObjectRecord> {
    let session_uri: Option<String> = row.get(first + 6)?;
    let temp_name: Option<String> = row.get(first + 8)?;
    let offset: i64 = row.get(first + 7)?;
    Ok(ObjectRecord {
        object_id: parse_object_id(&row.get::<_, String>(first)?)?,
        blake3: row.get(first + 1)?,
        plain_size: row.get::<_, i64>(first + 2)? as u64,
        cipher_size: row.get::<_, i64>(first + 3)? as u64,
        cipher_md5: row.get(first + 4)?,
        drive_file_id: row.get(first + 5)?,
        upload: session_uri
            .zip(temp_name)
            .map(|(session_uri, temp_name)| UploadSession {
                session_uri,
                offset: offset as u64,
                temp_name,
            }),
    })
}

fn manifest_object(object: ObjectRecord) -> Option<ManifestObject> {
    Some(ManifestObject {
        object_id: object.object_id,
        blake3: object.blake3,
        size: object.plain_size,
        drive_file_id: object.drive_file_id?,
        cipher_size: object.cipher_size,
        cipher_md5: object.cipher_md5,
    })
}

struct KnownFile {
    size: i64,
    mtime_ns: i64,
    status: i64,
    /// Object with an open session, when the file was interrupted mid-upload.
    resumable: Option<String>,
}

impl StateStore {
    /// Registers the caller's file list and decides what each file needs. Changed files (size or
    /// mtime) and failed files go back to pending. Output order matches the input.
    pub fn plan_run(&self, files: &[SourceFile], run: u64) -> Result<Vec<Plan>> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let mut known: HashMap<String, KnownFile> = HashMap::new();
        {
            let mut select = tx.prepare(
                "SELECT f.rel_path, f.size, f.mtime_ns, f.status, o.object_id FROM files f \
                 LEFT JOIN objects o ON o.object_id = f.object_id AND o.session_uri IS NOT NULL",
            )?;
            let rows = select.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    KnownFile {
                        size: row.get(1)?,
                        mtime_ns: row.get(2)?,
                        status: row.get(3)?,
                        resumable: row.get(4)?,
                    },
                ))
            })?;
            for row in rows {
                let (path, file) = row?;
                known.insert(path, file);
            }
        }
        let mut plans = Vec::with_capacity(files.len());
        {
            let mut seen = tx.prepare("UPDATE files SET last_seen_run = ?2 WHERE rel_path = ?1")?;
            let mut retry =
                tx.prepare("UPDATE files SET last_seen_run = ?2, status = ?3, error = NULL WHERE rel_path = ?1")?;
            let mut upsert = tx.prepare(
                "INSERT INTO files (rel_path, size, mtime_ns, object_id, status, error, last_seen_run) \
                 VALUES (?1, ?2, ?3, NULL, ?4, NULL, ?5) ON CONFLICT (rel_path) DO UPDATE SET \
                 size = ?2, mtime_ns = ?3, object_id = NULL, status = ?4, error = NULL, last_seen_run = ?5",
            )?;
            for file in files {
                let unchanged = known
                    .get(&file.relative_path)
                    .filter(|known| known.size == file.size as i64 && known.mtime_ns == file.mtime_ns);
                let plan = match unchanged {
                    Some(known) if known.status == STATUS_UPLOADED => {
                        seen.execute(params![file.relative_path, run as i64])?;
                        Plan::Skip
                    }
                    Some(known) if known.status == STATUS_UPLOADING => {
                        seen.execute(params![file.relative_path, run as i64])?;
                        Plan::Work {
                            resume: known.resumable.as_deref().and_then(ObjectId::parse),
                        }
                    }
                    Some(_) => {
                        retry.execute(params![file.relative_path, run as i64, STATUS_PENDING])?;
                        Plan::Work { resume: None }
                    }
                    None => {
                        upsert.execute(params![
                            file.relative_path,
                            file.size as i64,
                            file.mtime_ns,
                            STATUS_PENDING,
                            run as i64
                        ])?;
                        Plan::Work { resume: None }
                    }
                };
                plans.push(plan);
            }
        }
        tx.commit()?;
        Ok(plans)
    }

    pub fn file(&self, rel_path: &str) -> Result<Option<FileRecord>> {
        let conn = self.lock();
        let record = conn
            .query_row(
                "SELECT f.rel_path, f.size, f.mtime_ns, f.object_id, f.status, f.error, o.session_uri, o.upload_offset \
                 FROM files f LEFT JOIN objects o ON o.object_id = f.object_id WHERE f.rel_path = ?1",
                [rel_path],
                |row| {
                    let object_id: Option<String> = row.get(3)?;
                    let session_uri: Option<String> = row.get(6)?;
                    let state = match (FileStatus::from_code(row.get(4)?), session_uri) {
                        (FileStatus::Uploaded, _) => FileState::Uploaded,
                        (FileStatus::Failed, _) => {
                            FileState::Failed(row.get::<_, Option<String>>(5)?.unwrap_or_default())
                        }
                        (FileStatus::Uploading, Some(session_uri)) => FileState::Uploading {
                            session_uri,
                            offset: row.get::<_, i64>(7)? as u64,
                        },
                        _ => FileState::Pending,
                    };
                    Ok(FileRecord {
                        relative_path: row.get(0)?,
                        size: row.get::<_, i64>(1)? as u64,
                        mtime_ns: row.get(2)?,
                        object_id: object_id.as_deref().map(parse_object_id).transpose()?,
                        state,
                    })
                },
            )
            .optional()?;
        Ok(record)
    }

    /// Status of every known file, for the app's per-asset backup badge.
    pub fn file_statuses(&self) -> Result<Vec<(String, FileStatus)>> {
        let conn = self.lock();
        let mut select = conn.prepare("SELECT rel_path, status FROM files ORDER BY rel_path")?;
        let rows = select.query_map([], |row| Ok((row.get(0)?, FileStatus::from_code(row.get(1)?))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every failed file with the kind and English text of its error.
    pub fn failures(&self) -> Result<Vec<FileFailure>> {
        let conn = self.lock();
        let mut select = conn.prepare(
            "SELECT rel_path, COALESCE(error_kind, ''), COALESCE(error, '') FROM files WHERE status = ?1 \
             ORDER BY rel_path",
        )?;
        let rows = select.query_map([STATUS_FAILED], |row| {
            Ok(FileFailure {
                path: row.get(0)?,
                kind: ErrorKind::from_code(&row.get::<_, String>(1)?),
                message: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn counts(&self) -> Result<StateCounts> {
        let conn = self.lock();
        let mut select = conn.prepare("SELECT status, COUNT(*), COALESCE(SUM(size), 0) FROM files GROUP BY status")?;
        let mut counts = StateCounts::default();
        let rows = select.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?))
        })?;
        for row in rows {
            let (status, files, bytes) = row?;
            let (files, bytes) = (files as u64, bytes as u64);
            counts.total_bytes += bytes;
            match status {
                STATUS_UPLOADED => {
                    counts.uploaded = files;
                    counts.uploaded_bytes = bytes;
                }
                STATUS_UPLOADING => counts.uploading = files,
                STATUS_FAILED => counts.failed = files,
                _ => counts.pending = files,
            }
        }
        Ok(counts)
    }

    pub fn object(&self, object_id: &ObjectId) -> Result<Option<ObjectRecord>> {
        let conn = self.lock();
        let sql = format!("SELECT {OBJECT_COLUMNS} FROM objects o WHERE o.object_id = ?1");
        Ok(conn
            .query_row(&sql, [object_id.as_str()], |row| object_from_row(row, 0))
            .optional()?)
    }

    pub fn is_empty(&self) -> Result<bool> {
        let objects: i64 = self
            .lock()
            .query_row("SELECT COUNT(*) FROM objects", [], |row| row.get(0))?;
        Ok(objects == 0)
    }

    /// Cache file names that belong to an open upload and must survive cleanup.
    pub fn live_temp_names(&self) -> Result<Vec<String>> {
        let conn = self.lock();
        let mut select = conn.prepare("SELECT temp_name FROM objects WHERE temp_name IS NOT NULL")?;
        let rows = select.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Uploaded files that the caller did not list in run `run`: deleted or moved locally.
    /// Candidates for `BackupEngine::prune`, which stays an explicit decision.
    pub fn files_not_seen_in(&self, run: u64) -> Result<Vec<FileRecord>> {
        let conn = self.lock();
        let mut select = conn.prepare(
            "SELECT rel_path, size, mtime_ns, object_id FROM files WHERE status = ?1 AND last_seen_run < ?2 ORDER BY rel_path",
        )?;
        let rows = select.query_map(params![STATUS_UPLOADED, run as i64], |row| {
            let object_id: Option<String> = row.get(3)?;
            Ok(FileRecord {
                relative_path: row.get(0)?,
                size: row.get::<_, i64>(1)? as u64,
                mtime_ns: row.get(2)?,
                object_id: object_id.as_deref().map(parse_object_id).transpose()?,
                state: FileState::Uploaded,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every uploaded file with its object, sorted by path.
    pub fn manifest_files(&self) -> Result<Vec<ManifestFile>> {
        let conn = self.lock();
        let sql = format!(
            "SELECT f.rel_path, f.mtime_ns, {OBJECT_COLUMNS} FROM files f JOIN objects o ON o.object_id = f.object_id \
             WHERE f.status = ?1 AND o.drive_file_id IS NOT NULL ORDER BY f.rel_path"
        );
        let mut select = conn.prepare(&sql)?;
        let rows = select.query_map([STATUS_UPLOADED], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                object_from_row(row, 2)?,
            ))
        })?;
        let mut files = Vec::new();
        for row in rows {
            let (path, mtime_ns, object) = row?;
            if let Some(object) = manifest_object(object) {
                files.push(ManifestFile { path, mtime_ns, object });
            }
        }
        Ok(files)
    }

    /// Objects on Drive that no uploaded file points to any more.
    pub fn unreferenced_objects(&self) -> Result<Vec<ManifestObject>> {
        let conn = self.lock();
        let sql = format!(
            "SELECT {OBJECT_COLUMNS} FROM objects o WHERE o.drive_file_id IS NOT NULL AND NOT EXISTS \
             (SELECT 1 FROM files f WHERE f.object_id = o.object_id AND f.status = ?1) ORDER BY o.object_id"
        );
        let mut select = conn.prepare(&sql)?;
        let rows = select.query_map([STATUS_UPLOADED], |row| object_from_row(row, 0))?;
        let mut objects = Vec::new();
        for row in rows {
            objects.extend(manifest_object(row?));
        }
        Ok(objects)
    }

    /// Adopts what a remote manifest knows without overriding local knowledge: used on a fresh
    /// state database (new Mac, lost cache) so existing objects are never uploaded twice.
    pub fn import_manifest(&self, manifest: &Manifest) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        {
            let mut insert_object = tx.prepare(
                "INSERT INTO objects (object_id, blake3, plain_size, cipher_size, cipher_md5, drive_file_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (object_id) DO UPDATE SET drive_file_id = ?6, \
                 cipher_size = ?4, cipher_md5 = ?5, session_uri = NULL, temp_name = NULL, upload_offset = 0 \
                 WHERE drive_file_id IS NULL",
            )?;
            let mut insert_file = tx.prepare(
                "INSERT INTO files (rel_path, size, mtime_ns, object_id, status) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT (rel_path) DO NOTHING",
            )?;
            let objects = manifest
                .files
                .iter()
                .map(|file| &file.object)
                .chain(&manifest.unreferenced);
            for object in objects {
                insert_object.execute(params![
                    object.object_id.as_str(),
                    object.blake3,
                    object.size as i64,
                    object.cipher_size as i64,
                    object.cipher_md5,
                    object.drive_file_id
                ])?;
            }
            for file in &manifest.files {
                insert_file.execute(params![
                    file.path,
                    file.object.size as i64,
                    file.mtime_ns,
                    file.object.object_id.as_str(),
                    STATUS_UPLOADED
                ])?;
            }
            // Files that were waiting on an object the manifest proves uploaded are done.
            tx.execute(
                "UPDATE files SET status = ?1 WHERE status = ?2 AND object_id IN \
                 (SELECT object_id FROM objects WHERE drive_file_id IS NOT NULL)",
                params![STATUS_UPLOADED, STATUS_UPLOADING],
            )?;
        }
        tx.commit()?;
        drop(conn);
        if manifest.generation > self.meta_u64("manifest_generation")? {
            self.set_meta("manifest_generation", &manifest.generation.to_string())?;
        }
        Ok(())
    }
}
