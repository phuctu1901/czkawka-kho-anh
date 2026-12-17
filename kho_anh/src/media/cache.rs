//! On-disk JPEG cache. Names carry the file size and modification time, so an edited file gets a fresh
//! rendition and the stale one is removed when the new one is written.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::Variant;
use crate::{
    db::AssetFile,
    error::{KhoError, KhoResult},
};

#[derive(Clone, Debug)]
pub struct MediaCache {
    thumbs: PathBuf,
    faces: PathBuf,
}

impl MediaCache {
    pub fn new(cache_dir: &Path) -> Self {
        Self {
            thumbs: cache_dir.join("thumbs"),
            faces: cache_dir.join("faces"),
        }
    }

    /// Spreads files over 256 folders so none grows huge.
    fn bucket(root: &Path, id: i64) -> PathBuf {
        root.join(format!("{:02x}", id & 0xff))
    }

    pub fn rendition_path(&self, file: &AssetFile, variant: Variant) -> PathBuf {
        Self::bucket(&self.thumbs, file.id).join(format!(
            "{}-{}-{}-{}.jpg",
            file.id,
            variant.name(),
            file.size,
            file.mtime
        ))
    }

    pub fn face_path(&self, face_id: i64, file: &AssetFile, bbox: [f32; 4]) -> PathBuf {
        let [x1, y1, x2, y2] = bbox.map(|v| v.round() as i64);
        Self::bucket(&self.faces, face_id).join(format!(
            "{face_id}-face-{}-{}-{x1}_{y1}_{x2}_{y2}.jpg",
            file.size, file.mtime
        ))
    }

    pub fn read(path: &Path) -> Option<Vec<u8>> {
        fs::read(path).ok()
    }

    /// Writes through a temporary file so a concurrent reader never sees half a JPEG, then drops older
    /// renditions of the same item (same name up to the size/mtime part).
    pub fn write(path: &Path, bytes: &[u8]) -> KhoResult<()> {
        let folder = path
            .parent()
            .ok_or_else(|| KhoError::Message(format!("{path:?} has no folder")))?;
        fs::create_dir_all(folder).map_err(|e| KhoError::io(folder, e))?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let temporary = folder.join(format!(".{name}.{}.tmp", std::process::id()));
        fs::write(&temporary, bytes).map_err(|e| KhoError::io(&temporary, e))?;
        fs::rename(&temporary, path).map_err(|e| KhoError::io(path, e))?;
        remove_stale(folder, name);
        Ok(())
    }
}

fn stale_prefix(name: &str) -> Option<&str> {
    let mut dashes = name.match_indices('-').map(|(i, _)| i);
    let second = dashes.nth(1)?;
    name.get(..=second)
}

fn remove_stale(folder: &Path, current: &str) {
    let Some(prefix) = stale_prefix(current) else { return };
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name != current
            && name.starts_with(prefix)
            && let Err(e) = fs::remove_file(entry.path())
        {
            log::warn!("Cannot remove stale cache file {:?}: {e}", entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AssetKind;

    fn file(size: i64, mtime: i64) -> AssetFile {
        AssetFile {
            id: 513,
            path: "/x/a.jpg".to_string(),
            kind: AssetKind::Image,
            size,
            mtime,
            width: 10,
            height: 10,
            broken: false,
            thumb_failed: false,
        }
    }

    #[test]
    fn key_changes_with_size_and_mtime() {
        let cache = MediaCache::new(Path::new("/c"));
        let path = cache.rendition_path(&file(100, 7), Variant::Thumb);
        assert_eq!(path, PathBuf::from("/c/thumbs/01/513-thumb-100-7.jpg"));
        assert_ne!(path, cache.rendition_path(&file(101, 7), Variant::Thumb));
        assert_ne!(path, cache.rendition_path(&file(100, 8), Variant::Thumb));
        assert_ne!(path, cache.rendition_path(&file(100, 7), Variant::Preview));
    }

    #[test]
    fn writing_a_new_rendition_removes_the_stale_one() {
        let dir = tempfile::tempdir().unwrap();
        let cache = MediaCache::new(dir.path());
        let old = cache.rendition_path(&file(100, 7), Variant::Thumb);
        let preview = cache.rendition_path(&file(100, 7), Variant::Preview);
        MediaCache::write(&old, b"old").unwrap();
        MediaCache::write(&preview, b"preview").unwrap();
        let new = cache.rendition_path(&file(200, 9), Variant::Thumb);
        MediaCache::write(&new, b"new").unwrap();
        assert!(!old.exists());
        assert_eq!(MediaCache::read(&new).unwrap(), b"new");
        assert!(preview.exists(), "other variants stay");
    }
}
