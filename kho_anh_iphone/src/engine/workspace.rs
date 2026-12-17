//! The folders a run works in: `<destination>/.kho-anh-import/<import id>/`, plus an optional staging folder on
//! another volume for the raw downloads.

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use log::{debug, warn};

use crate::{PhoneError, journal};

pub(crate) struct Workspace {
    pub(crate) import_id: u64,
    /// On the destination volume, so the final move is a rename.
    pub(crate) work_dir: PathBuf,
    /// Where the device layer writes; the work folder unless staging elsewhere was asked for.
    pub(crate) download_dir: PathBuf,
}

impl Workspace {
    pub(crate) fn create(destination: &Path, staging_dir: Option<&Path>) -> Result<Self, PhoneError> {
        let root = destination.join(journal::WORK_FOLDER);
        fs::create_dir_all(&root).map_err(|e| PhoneError::io(&root, e))?;
        remove_stale_work_dirs(&root);
        let import_id = journal::new_import_id(destination);
        let work_dir = root.join(import_id.to_string());
        fs::create_dir(&work_dir).map_err(|e| PhoneError::io(&work_dir, e))?;
        let download_dir = match staging_dir {
            Some(staging) => {
                let folder = staging.join(format!("kho-anh-import-{import_id}"));
                fs::create_dir_all(&folder).map_err(|e| PhoneError::io(&folder, e))?;
                folder
            }
            None => work_dir.clone(),
        };
        Ok(Self {
            import_id,
            work_dir,
            download_dir,
        })
    }

    pub(crate) fn is_staged(&self) -> bool {
        self.download_dir != self.work_dir
    }

    /// Drops whatever is left of unfinished downloads.
    pub(crate) fn remove(&self) {
        for folder in [&self.download_dir, &self.work_dir] {
            match fs::remove_dir_all(folder) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => warn!("Cannot remove import work folder {folder:?}: {e}"),
            }
        }
    }
}

/// Work folders of runs that crashed; only one import runs per destination, so every numbered folder is stale.
fn remove_stale_work_dirs(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let is_work_dir = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.parse::<u64>().is_ok())
            && entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !is_work_dir {
            continue;
        }
        match fs::remove_dir_all(entry.path()) {
            Ok(()) => debug!("Removed stale import work folder {:?}", entry.path()),
            Err(e) => warn!("Cannot remove stale import work folder {:?}: {e}", entry.path()),
        }
    }
}
