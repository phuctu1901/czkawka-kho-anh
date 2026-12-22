//! Library paths as the backup names them, and where a restore may write.

use std::path::{Component, Path, PathBuf};

use crate::error::{KhoError, KhoResult};

/// Working folder the restore engine keeps inside its target while a restore is unfinished.
const RESTORE_WORK_DIR: &str = ".kho-anh-restore";

/// Maps absolute library paths to the relative paths stored in the backup.
///
/// With one library root the path relative to it is used as is. With several, each root gets a label in front
/// (its folder name, numbered when two roots share one) so files of different roots cannot collide. Going from
/// one root to several therefore renames every file in the backup: the next run reads them again, recognizes
/// the content and uploads nothing twice.
pub struct RootLabels {
    /// `(root with a trailing slash, label with a trailing slash or empty)`.
    roots: Vec<(String, String)>,
}

impl RootLabels {
    pub fn new(roots: &[String]) -> Self {
        let mut labels: Vec<String> = Vec::with_capacity(roots.len());
        for root in roots {
            let name = Path::new(root)
                .file_name()
                .map_or_else(|| "root".to_string(), |name| name.to_string_lossy().into_owned());
            let mut label = name.clone();
            let mut number = 2;
            while labels.contains(&label) {
                label = format!("{name}-{number}");
                number += 1;
            }
            labels.push(label);
        }
        let single = roots.len() == 1;
        Self {
            roots: roots
                .iter()
                .zip(labels)
                .map(|(root, label)| {
                    let prefix = if single { String::new() } else { format!("{label}/") };
                    (format!("{}/", root.trim_end_matches('/')), prefix)
                })
                .collect(),
        }
    }

    /// The backup name of a library file; `None` for a path outside every root.
    pub fn relative(&self, path: &str) -> Option<String> {
        self.roots.iter().find_map(|(root, label)| {
            path.strip_prefix(root.as_str())
                .map(|inside| format!("{label}{inside}"))
        })
    }
}

/// `path` with symlinks resolved as far as it exists, so `/tmp/x` and `/private/tmp/x` compare equal.
fn resolved(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        if let Ok(real) = existing.canonicalize() {
            return missing.iter().rev().fold(real, |joined, part| joined.join(part));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name);
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

fn is_empty_or_unfinished_restore(folder: &Path) -> KhoResult<bool> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(|e| KhoError::io(folder, e))? {
        names.push(entry.map_err(|e| KhoError::io(folder, e))?.file_name());
    }
    Ok(names.iter().any(|name| name == RESTORE_WORK_DIR) || names.iter().all(|name| name == ".DS_Store"))
}

/// Checks the folder a restore writes to: a new or empty folder (or one holding an unfinished restore, to go
/// on with it) that neither lies inside a library root nor contains one. A restore can then never touch the
/// library.
pub fn check_restore_target(target: &str, roots: &[String]) -> KhoResult<PathBuf> {
    let refuse = |reason: &str| Err(KhoError::Message(format!("{reason}: {target}")));
    let path = Path::new(target.trim());
    if !path.is_absolute() || path.components().any(|part| matches!(part, Component::ParentDir)) {
        return refuse("Thư mục khôi phục phải là đường dẫn đầy đủ");
    }
    let real = resolved(path);
    for root in roots {
        let real_root = resolved(Path::new(root));
        if real.starts_with(&real_root) || real_root.starts_with(&real) {
            return refuse("Không khôi phục vào thư mục thư viện hay thư mục chứa nó, hãy chọn một thư mục trống khác");
        }
    }
    if path.exists() && !(path.is_dir() && is_empty_or_unfinished_restore(path)?) {
        return refuse("Thư mục khôi phục phải là thư mục mới hoặc đang trống");
    }
    Ok(path.to_path_buf())
}

/// Checks the folder a database snapshot is restored into: an absolute path that is neither the app data
/// folder (the live database) nor inside it or a library root. The folder may be new.
pub fn check_snapshot_target(target: &str, data_dir: &Path, roots: &[String]) -> KhoResult<PathBuf> {
    let refuse = |reason: &str| Err(KhoError::Message(format!("{reason}: {target}")));
    let path = Path::new(target.trim());
    if !path.is_absolute() || path.components().any(|part| matches!(part, Component::ParentDir)) {
        return refuse("Thư mục lưu bản chụp phải là đường dẫn đầy đủ");
    }
    let real = resolved(path);
    if real.starts_with(resolved(data_dir)) {
        return refuse("Không khôi phục bản chụp vào thư mục dữ liệu của ứng dụng, hãy chọn thư mục khác");
    }
    if roots.iter().any(|root| real.starts_with(resolved(Path::new(root)))) {
        return refuse("Không khôi phục bản chụp vào thư mục thư viện, hãy chọn thư mục khác");
    }
    if path.exists() && !path.is_dir() {
        return refuse("Nơi lưu bản chụp phải là một thư mục");
    }
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_root_needs_no_label_several_get_distinct_ones() {
        let single = RootLabels::new(&["/Volumes/SSD/photos".to_string()]);
        assert_eq!(
            single.relative("/Volumes/SSD/photos/2024/a.jpg").as_deref(),
            Some("2024/a.jpg")
        );
        assert_eq!(single.relative("/Volumes/SSD/photos-old/a.jpg"), None);

        let roots = ["/a/photos".to_string(), "/b/photos".to_string(), "/c/phone".to_string()];
        let several = RootLabels::new(&roots);
        assert_eq!(several.relative("/a/photos/x.jpg").as_deref(), Some("photos/x.jpg"));
        assert_eq!(several.relative("/b/photos/x.jpg").as_deref(), Some("photos-2/x.jpg"));
        assert_eq!(
            several.relative("/c/phone/2024/x.jpg").as_deref(),
            Some("phone/2024/x.jpg")
        );
    }
}
