//! One running app per data folder. Two would both index, organize, import into and back up the same library,
//! each unaware of what the other moves.

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::Path,
};

const LOCK_FILE: &str = "app.lock";

/// Held for the life of the process; the system releases it when the process ends, however it ends.
pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    /// Takes the lock of `data_dir`. `None` when another running app holds it.
    pub fn acquire(data_dir: &Path) -> io::Result<Option<Self>> {
        fs::create_dir_all(data_dir)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data_dir.join(LOCK_FILE))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }
}

/// Tells the user why the second app closes; the message goes away by itself after a while.
#[cfg(target_os = "macos")]
pub fn tell_already_running() {
    use objc2_core_foundation::{CFString, CFUserNotification};

    const TIMEOUT_SECONDS: f64 = 20.0;
    let header = CFString::from_static_str("Kho Ảnh đang chạy");
    let message = CFString::from_static_str(
        "Một cửa sổ Kho Ảnh khác đang dùng thư viện này. Hãy chuyển sang cửa sổ đó; bản vừa mở sẽ tự đóng.",
    );
    let mut response = 0;
    // SAFETY: every pointer is valid for the call, which blocks until the alert is closed or times out.
    unsafe {
        CFUserNotification::display_alert(
            TIMEOUT_SECONDS,
            0,
            None,
            None,
            None,
            Some(&header),
            Some(&message),
            None,
            None,
            None,
            &raw mut response,
        );
    }
}

#[cfg(not(target_os = "macos"))]
pub fn tell_already_running() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_folder_is_held_by_one_instance_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let first = InstanceLock::acquire(&data).unwrap();
        assert!(first.is_some());
        assert!(
            InstanceLock::acquire(&data).unwrap().is_none(),
            "a second app is refused"
        );
        assert!(InstanceLock::acquire(&dir.path().join("other")).unwrap().is_some());
        drop(first);
        assert!(
            InstanceLock::acquire(&data).unwrap().is_some(),
            "free again once the first app is gone"
        );
    }
}
