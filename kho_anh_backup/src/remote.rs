//! Layout of the backup on Drive and the manifest's journey to and from it.
//!
//! ```text
//! <folder name>/            appProperties khoAnhRole=root
//!   objects/<2 hex>/<object id>.age
//!   manifests/manifest-<generation>.age   (the two newest are kept)
//!   db/<object id>.age                    (latest database snapshot only)
//! ```

use std::sync::atomic::AtomicBool;

use crate::{
    drive::{DriveClient, DriveFile, UploadRequest},
    error::{BackupError, Result},
    keys::BackupKey,
    manifest::{Manifest, manifest_file_name, parse_manifest_generation},
};

pub const DEFAULT_FOLDER_NAME: &str = "Kho Anh Backup";

pub(crate) const ROLE_KEY: &str = "khoAnhRole";
pub(crate) const ROLE_ROOT: &str = "root";
pub(crate) const OBJECTS_FOLDER: &str = "objects";
pub(crate) const MANIFESTS_FOLDER: &str = "manifests";
pub(crate) const DB_FOLDER: &str = "db";
/// Older generations are removed once this many newer ones exist.
const MANIFESTS_KEPT: usize = 2;
/// How many generations to try when the newest one does not decrypt.
const MANIFEST_FALLBACKS: usize = 3;

/// The app folder on Drive, found by its private marker so it survives being moved.
pub(crate) fn find_root(drive: &DriveClient, folder_name: &str, stop: &AtomicBool) -> Result<Option<DriveFile>> {
    let mut roots = drive.find_by_property(ROLE_KEY, ROLE_ROOT, stop)?;
    roots.retain(|folder| folder.name == folder_name);
    // RFC 3339 timestamps in UTC sort as text; the oldest folder is the original one.
    roots.sort_by(|a, b| a.created_time.cmp(&b.created_time));
    Ok(roots.into_iter().next())
}

pub(crate) fn find_folder(
    drive: &DriveClient,
    parent: &str,
    name: &str,
    stop: &AtomicBool,
) -> Result<Option<DriveFile>> {
    let mut folders = drive.find_child(parent, name, stop)?;
    folders.sort_by(|a, b| a.created_time.cmp(&b.created_time));
    Ok(folders.into_iter().next())
}

pub(crate) fn ensure_folder(drive: &DriveClient, parent: &str, name: &str, stop: &AtomicBool) -> Result<String> {
    match find_folder(drive, parent, name, stop)? {
        Some(folder) => Ok(folder.id),
        None => Ok(drive.create_folder(name, Some(parent), &[], stop)?.id),
    }
}

/// Manifest files in the manifests folder, newest generation first.
fn list_manifests(drive: &DriveClient, manifests_folder: &str, stop: &AtomicBool) -> Result<Vec<(u64, DriveFile)>> {
    let mut manifests: Vec<(u64, DriveFile)> = drive
        .list_children(manifests_folder, stop)?
        .into_iter()
        .filter_map(|file| Some((parse_manifest_generation(&file.name)?, file)))
        .collect();
    manifests.sort_by_key(|(generation, _)| std::cmp::Reverse(*generation));
    Ok(manifests)
}

/// Downloads and decrypts the newest readable manifest. `None` when none was uploaded yet.
pub(crate) fn fetch_latest_manifest(
    drive: &DriveClient,
    key: &BackupKey,
    manifests_folder: &str,
    stop: &AtomicBool,
) -> Result<Option<Manifest>> {
    let mut first_error = None;
    for (generation, file) in list_manifests(drive, manifests_folder, stop)?
        .into_iter()
        .take(MANIFEST_FALLBACKS)
    {
        let size = file
            .size
            .ok_or_else(|| BackupError::Protocol("manifest without a size".to_owned()))?;
        let read = drive
            .download_bytes(&file.id, size, stop)
            .and_then(|bytes| Manifest::decrypt(key, &bytes));
        match read {
            Ok(manifest) => return Ok(Some(manifest)),
            Err(error @ BackupError::Stopped) => return Err(error),
            Err(error) => {
                log::warn!("manifest generation {generation} is unreadable: {error}");
                first_error.get_or_insert(error);
            }
        }
    }
    first_error.map_or(Ok(None), Err)
}

/// Encrypts and uploads a manifest as a new generation, then drops generations that are no longer
/// needed as a fallback. A failed cleanup is only logged: the upload already succeeded.
pub(crate) fn upload_manifest(
    drive: &DriveClient,
    key: &BackupKey,
    manifests_folder: &str,
    manifest: &Manifest,
    stop: &AtomicBool,
) -> Result<()> {
    let (ciphertext, outcome) = manifest.encrypt(key)?;
    let name = manifest_file_name(manifest.generation);
    let request = UploadRequest {
        name: &name,
        parent: manifests_folder,
        total: outcome.cipher_size,
        properties: &[(ROLE_KEY, "manifest")],
    };
    drive.upload_bytes(&request, &ciphertext, &outcome.cipher_md5, stop)?;
    let cleanup = list_manifests(drive, manifests_folder, stop).and_then(|manifests| {
        let mut outdated = manifests
            .iter()
            .filter(|(generation, _)| *generation < manifest.generation)
            .skip(MANIFESTS_KEPT - 1);
        outdated.try_for_each(|(_, file)| drive.delete(&file.id, stop))
    });
    if let Err(error) = cleanup {
        log::warn!("could not remove old manifest generations: {error}");
    }
    Ok(())
}
