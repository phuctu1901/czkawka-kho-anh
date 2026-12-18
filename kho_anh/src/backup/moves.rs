//! Keeps the backup state in step with files the organizer moved inside the library.

use std::sync::Arc;

use kho_anh_backup::{BackupEngine, FileState, Manifest, ManifestFile, ManifestObject};

use super::{lock, paths::RootLabels};
use crate::library::Library;

/// The backup's record of `old_path` under its new name, when that file is already on Drive.
fn moved_record(engine: &BackupEngine, old_path: &str, new_path: String) -> Option<ManifestFile> {
    let state = engine.state();
    let record = state.file(old_path).ok()??;
    if record.state != FileState::Uploaded {
        return None;
    }
    let object = state.object(&record.object_id?).ok()??;
    Some(ManifestFile {
        path: new_path,
        mtime_ns: record.mtime_ns,
        object: ManifestObject {
            object_id: object.object_id,
            blake3: object.blake3,
            size: object.plain_size,
            drive_file_id: object.drive_file_id?,
            cipher_size: object.cipher_size,
            cipher_md5: object.cipher_md5,
        },
    })
}

impl Library {
    /// Records `(old path, new path)` moves in the backup state. Objects on Drive are named by content, so a
    /// moved file needs no upload; registering its new name as uploaded also spares the next run from reading
    /// the file again just to recognize it. The old name stays in the backup (it is append-only).
    ///
    /// Does nothing when backup is not set up. Must not run during a backup run.
    pub(crate) fn backup_note_moves(&self, moves: &[(String, String)]) {
        let Some(engine): Option<Arc<BackupEngine>> = lock(&self.backup.engine).clone() else {
            return;
        };
        let roots = match self.db.roots() {
            Ok(roots) => roots,
            Err(e) => {
                log::warn!("Cannot tell the backup about moved files: {e}");
                return;
            }
        };
        let labels = RootLabels::new(&roots);
        let mut known = Manifest::new(0, 0);
        known.files = moves
            .iter()
            .filter_map(|(old, new)| moved_record(&engine, &labels.relative(old)?, labels.relative(new)?))
            .collect();
        if known.files.is_empty() {
            return;
        }
        log::info!("Backup: {} moved files keep their uploaded state", known.files.len());
        if let Err(e) = engine.state().import_manifest(&known) {
            log::warn!("Cannot record moved files in the backup state: {e}");
        }
        if let Err(e) = self.load_backup_state(&engine) {
            log::warn!("Cannot read the backup state: {e}");
        }
    }
}
