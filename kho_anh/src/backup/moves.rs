//! Keeps the backup state in step with files the organizer moved inside the library.

use std::sync::Arc;

use kho_anh_backup::{BackupEngine, StateStore};

use super::{lock, paths::RootLabels};
use crate::library::Library;

enum State {
    Engine(Arc<BackupEngine>),
    /// Backup was set up once but cannot run now (no key, no OAuth client): the state database still names
    /// the uploaded files and must follow the moves all the same.
    Detached(StateStore),
}

/// Renames files in the backup state as the organizer moves them. Objects on Drive are named by content, so
/// a moved file needs no upload and no second read: its record follows it and the next manifest lists the new
/// path only, which keeps a full restore from recreating the old place.
pub(crate) struct BackupMoves {
    state: State,
    labels: RootLabels,
    renamed: usize,
}

impl BackupMoves {
    fn store(&self) -> &StateStore {
        match &self.state {
            State::Engine(engine) => engine.state(),
            State::Detached(store) => store,
        }
    }

    /// The library file `from` is now at `to` (absolute paths).
    pub(crate) fn note(&mut self, from: &str, to: &str) {
        let (Some(old), Some(new)) = (self.labels.relative(from), self.labels.relative(to)) else {
            return;
        };
        match self.store().rename_file(&old, &new) {
            Ok(true) => self.renamed += 1,
            Ok(false) => {}
            Err(e) => log::warn!("Cannot record the move of {old} in the backup state: {e}"),
        }
    }
}

impl Library {
    /// The backup state to keep in step during an organize or undo run; `None` when nothing was ever backed
    /// up. Must not be used during a backup run.
    pub(crate) fn backup_moves(&self) -> Option<BackupMoves> {
        let engine = lock(&self.backup.engine).clone();
        let state = match engine {
            Some(engine) => State::Engine(engine),
            None if self.backup.state_path.is_file() => match StateStore::open(&self.backup.state_path) {
                Ok(store) => State::Detached(store),
                Err(e) => {
                    log::warn!("Cannot open the backup state to follow moved files: {e}");
                    return None;
                }
            },
            None => return None,
        };
        match self.db.roots() {
            Ok(roots) => Some(BackupMoves {
                state,
                labels: RootLabels::new(&roots),
                renamed: 0,
            }),
            Err(e) => {
                log::warn!("Cannot tell the backup about moved files: {e}");
                None
            }
        }
    }

    /// Refreshes the per-file backup state shown in the app after `moves` followed a run.
    pub(crate) fn backup_moves_done(&self, moves: Option<BackupMoves>) {
        let Some(moves) = moves.filter(|moves| moves.renamed > 0) else {
            return;
        };
        log::info!(
            "Backup: {} moved files keep their backup under the new path",
            moves.renamed
        );
        if let State::Engine(engine) = &moves.state
            && let Err(e) = self.load_backup_state(engine)
        {
            log::warn!("Cannot read the backup state: {e}");
        }
    }
}
