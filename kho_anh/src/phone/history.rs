//! Past imports, read from the journals in `<destination>/.kho-anh-import/`, and undoing one.

use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

use kho_anh_iphone::{ImportRecord, list_imports, undo_import};

use super::{UndoResult, phone_error};
use crate::{
    error::{KhoError, KhoResult},
    library::{Library, trash_context},
};

impl Library {
    /// Every folder an import may have been placed in: the library roots and the folders chosen inside them.
    fn import_destinations(&self) -> KhoResult<Vec<PathBuf>> {
        let mut destinations = self.db.roots()?;
        for destination in self.db.import_destinations()? {
            if !destinations.contains(&destination) {
                destinations.push(destination);
            }
        }
        Ok(destinations.into_iter().map(PathBuf::from).collect())
    }

    /// Imports into every known destination, newest first. A destination that cannot be read (unplugged
    /// drive) contributes nothing.
    pub fn import_history(&self) -> KhoResult<Vec<ImportRecord>> {
        let mut records = Vec::new();
        for destination in self.import_destinations()? {
            match list_imports(&destination) {
                Ok(found) => records.extend(found),
                Err(e) => log::warn!("Cannot read the import history of {}: {e}", destination.display()),
            }
        }
        records.sort_by_key(|record| std::cmp::Reverse(record.id));
        Ok(records)
    }

    /// Moves the files of import `id` to the macOS Trash and drops them from the index.
    pub fn undo_import(&self, id: u64) -> KhoResult<UndoResult> {
        let context = trash_context();
        self.undo_import_with(id, &mut |path| context.delete(path).map_err(io::Error::other))
    }

    /// [`Library::undo_import`] with the way a file is removed left to the caller.
    pub fn undo_import_with(&self, id: u64, remove: &mut dyn FnMut(&Path) -> io::Result<()>) -> KhoResult<UndoResult> {
        if self.phone.running.load(Ordering::Acquire) {
            return Err(KhoError::Message(
                "Đang nhập ảnh, hãy đợi xong rồi mới hoàn tác".to_string(),
            ));
        }
        if self.wifi.receiving() {
            return Err(KhoError::Message(
                "Điện thoại đang gửi ảnh qua Wi-Fi, hãy đợi xong rồi mới hoàn tác".to_string(),
            ));
        }
        let destination = self
            .import_destinations()?
            .into_iter()
            .find(|destination| {
                list_imports(destination)
                    .is_ok_and(|records| records.iter().any(|record| record.id == id && !record.undone))
            })
            .ok_or_else(|| KhoError::NotFound(format!("lần nhập #{id} (ổ đĩa chưa được cắm, hoặc đã hoàn tác?)")))?;
        let report = undo_import(&destination, id, remove).map_err(phone_error)?;
        let removed: Vec<String> = report
            .removed
            .iter()
            .filter_map(|path| path.to_str().map(str::to_string))
            .collect();
        for chunk in self.db.ids_of_paths(&removed)?.chunks(500) {
            self.db.delete_assets(chunk)?;
        }
        self.ml.forget_embeddings();
        self.wifi_import_undone();
        log::info!(
            "Import {id} undone: {} files moved to the Trash, {} errors",
            report.moved,
            report.errors.len()
        );
        Ok(UndoResult::from(&report))
    }
}
