//! File helpers mirrored from `kho_anh_iphone/src/fsutil.rs` (private there): free space, a rename that never
//! replaces, content comparison.

use std::{
    fs::{self, File},
    io::{self, ErrorKind},
    path::Path,
    time::SystemTime,
};

/// Bytes an unprivileged process may still write on the volume holding `path` (or its nearest existing parent).
pub fn available_bytes(path: &Path) -> io::Result<u64> {
    let existing = path
        .ancestors()
        .find(|ancestor| ancestor.exists())
        .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "no existing parent folder"))?;
    Ok(volume_bytes(existing)?.0)
}

/// `(available, total)` bytes of the volume holding `path`, which must exist.
#[cfg(unix)]
pub(crate) fn volume_bytes(path: &Path) -> io::Result<(u64, u64)> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};

    let c_path = CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)?;
    let mut stats = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `c_path` is a valid NUL-terminated string and `stats` points to writable memory of the right size.
    let result = unsafe { libc::statvfs(c_path.as_ptr(), stats.as_mut_ptr()) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: statvfs returned 0, so it filled the whole structure.
    let stats = unsafe { stats.assume_init() };
    let block = stats.f_frsize;
    Ok((
        (stats.f_bavail as u64).saturating_mul(block),
        (stats.f_blocks as u64).saturating_mul(block),
    ))
}

#[cfg(not(unix))]
pub(crate) fn volume_bytes(_: &Path) -> io::Result<(u64, u64)> {
    Err(io::Error::new(
        ErrorKind::Unsupported,
        "free space is not measured here",
    ))
}

/// Lowercase hex BLAKE3 of the whole file, and its length.
pub(crate) fn hash_file(path: &Path) -> io::Result<(String, u64)> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(File::open(path)?)?;
    Ok((hasher.finalize().to_hex().to_string(), hasher.count()))
}

/// Same length and same BLAKE3.
pub(crate) fn has_content(path: &Path, size: u64, blake3_hex: &str) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() == size)
        && hash_file(path).is_ok_and(|(hash, _)| hash == blake3_hex)
}

/// Sets the modification time when one is known and flushes the file to the disk itself.
pub(crate) fn finish_file(path: &Path, modified: Option<SystemTime>) -> io::Result<()> {
    let file = File::options().write(true).open(path)?;
    if let Some(modified) = modified {
        file.set_modified(modified)?;
    }
    file.sync_all()
}

/// Moves `from` to `to` on the same volume and fails with `AlreadyExists` instead of replacing `to`.
pub(crate) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    match rename_exclusive(from, to) {
        Err(error) if error.kind() == ErrorKind::Unsupported => {}
        result => return result,
    }
    // exFAT has no atomic exclusive rename; the server places one file at a time, so check then move.
    if to.symlink_metadata().is_ok() {
        return Err(io::Error::new(ErrorKind::AlreadyExists, "target already exists"));
    }
    fs::rename(from, to)
}

#[cfg(target_os = "macos")]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    let from = CString::new(from.as_os_str().as_bytes()).map_err(io::Error::other)?;
    let to = CString::new(to.as_os_str().as_bytes()).map_err(io::Error::other)?;
    // SAFETY: both pointers are valid NUL-terminated strings that outlive the call.
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENOTSUP | libc::EINVAL) => Err(io::Error::new(ErrorKind::Unsupported, error)),
        _ => Err(error),
    }
}

#[cfg(not(target_os = "macos"))]
fn rename_exclusive(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::new(ErrorKind::Unsupported, "no exclusive rename"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_never_replaces() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            folder.path().join("a"),
            folder.path().join("b"),
            folder.path().join("c"),
        );
        fs::write(&a, b"new").unwrap();
        fs::write(&b, b"old").unwrap();
        let error = rename_no_replace(&a, &b).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&b).unwrap(), b"old");
        rename_no_replace(&a, &c).unwrap();
        assert_eq!(fs::read(&c).unwrap(), b"new");
        assert!(!a.exists());
    }

    #[test]
    fn content_is_compared_by_size_and_hash() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a");
        fs::write(&path, b"hello").unwrap();
        let hash = blake3::hash(b"hello").to_hex().to_string();
        assert!(has_content(&path, 5, &hash));
        assert!(!has_content(&path, 4, &hash));
        assert!(available_bytes(&folder.path().join("not/yet/there")).unwrap() > 0);
    }
}
