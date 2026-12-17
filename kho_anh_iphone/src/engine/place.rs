//! Final names inside a `<YYYY>/<MM>` folder: never replace a file, add ` (n)` when a different file holds the
//! name, and skip what is already there byte for byte.

use std::path::{Path, PathBuf};

use crate::{fsutil, model::split_name};

/// Enough for any real folder; past it something else is wrong.
const MAX_SUFFIX: u32 = 10_000;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    /// Place the file under this name.
    Free(String),
    /// The folder already holds this exact content here.
    Identical(PathBuf),
}

/// What a downloaded file needs to be given a name.
pub(crate) struct Candidate<'a> {
    pub(crate) name: &'a str,
    pub(crate) size: u64,
    pub(crate) blake3: &'a str,
}

/// `IMG_1.HEIC` with suffix 2 is `IMG_1 (2).HEIC`; suffix 0 is the name itself.
pub(crate) fn suffixed(name: &str, suffix: u32) -> String {
    if suffix == 0 {
        return name.to_string();
    }
    match split_name(name) {
        (stem, "") => format!("{stem} ({suffix})"),
        (stem, extension) => format!("{stem} ({suffix}).{extension}"),
    }
}

/// One slot per candidate, all with the same suffix so a group keeps one stem. `None` when no suffix works.
pub(crate) fn assign_names(folder: &Path, candidates: &[Candidate<'_>]) -> Option<Vec<Slot>> {
    (0..MAX_SUFFIX).find_map(|suffix| {
        candidates
            .iter()
            .map(|candidate| slot_for(folder, candidate, suffix))
            .collect()
    })
}

fn slot_for(folder: &Path, candidate: &Candidate<'_>, suffix: u32) -> Option<Slot> {
    let name = suffixed(candidate.name, suffix);
    let path = folder.join(&name);
    if path.symlink_metadata().is_err() {
        Some(Slot::Free(name))
    } else if fsutil::has_content(&path, candidate.size, candidate.blake3) {
        Some(Slot::Identical(path))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn hash(bytes: &[u8]) -> String {
        blake3::hash(bytes).to_hex().to_string()
    }

    #[test]
    fn suffix_goes_before_the_extension() {
        assert_eq!(suffixed("IMG_1.HEIC", 0), "IMG_1.HEIC");
        assert_eq!(suffixed("IMG_1.HEIC", 2), "IMG_1 (2).HEIC");
        assert_eq!(suffixed("README", 1), "README (1)");
    }

    #[test]
    fn a_different_file_pushes_the_whole_group_to_the_next_suffix() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("IMG_1.MOV"), b"someone else").unwrap();
        let (photo, video) = (hash(b"photo"), hash(b"video"));
        let candidates = [
            Candidate {
                name: "IMG_1.HEIC",
                size: 5,
                blake3: &photo,
            },
            Candidate {
                name: "IMG_1.MOV",
                size: 5,
                blake3: &video,
            },
        ];
        assert_eq!(
            assign_names(folder.path(), &candidates),
            Some(vec![
                Slot::Free("IMG_1 (1).HEIC".into()),
                Slot::Free("IMG_1 (1).MOV".into())
            ])
        );
    }

    #[test]
    fn identical_content_is_recognized_at_any_suffix() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("IMG_1.HEIC"), b"other").unwrap();
        fs::write(folder.path().join("IMG_1 (1).HEIC"), b"photo").unwrap();
        let photo = hash(b"photo");
        let candidates = [Candidate {
            name: "IMG_1.HEIC",
            size: 5,
            blake3: &photo,
        }];
        assert_eq!(
            assign_names(folder.path(), &candidates),
            Some(vec![Slot::Identical(folder.path().join("IMG_1 (1).HEIC"))])
        );
    }
}
