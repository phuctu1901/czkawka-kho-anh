//! The remote index: which library file is which encrypted object on Drive.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    crypto::{self, EncryptOutcome},
    error::{BackupError, Result},
    keys::{BackupKey, ObjectId},
};

pub const MANIFEST_FORMAT: &str = "kho-anh-backup-manifest";
/// Bump only for changes old readers would misread; new optional fields do not need it.
pub const MANIFEST_VERSION: u32 = 1;

const MANIFEST_NAME_PREFIX: &str = "manifest-";
const MANIFEST_NAME_SUFFIX: &str = ".age";

/// One encrypted object stored on Drive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestObject {
    pub object_id: ObjectId,
    /// BLAKE3 of the plaintext, lowercase hex.
    pub blake3: String,
    /// Plaintext size in bytes.
    pub size: u64,
    pub drive_file_id: String,
    pub cipher_size: u64,
    /// MD5 of the ciphertext as Drive reports it, lowercase hex.
    pub cipher_md5: String,
}

/// One backed-up library file. Files with identical content share an object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFile {
    /// Path relative to the library root, `/` separated.
    pub path: String,
    /// Modification time in nanoseconds since the Unix epoch.
    pub mtime_ns: i64,
    pub object: ManifestObject,
}

/// Encrypted copy of the app database (albums, people, favorites).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbSnapshot {
    /// Seconds since the Unix epoch.
    pub taken_at: i64,
    pub object: ManifestObject,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    /// Grows by one with every uploaded manifest; the highest one on Drive wins.
    pub generation: u64,
    /// Seconds since the Unix epoch.
    pub created_at: i64,
    pub files: Vec<ManifestFile>,
    /// Objects still on Drive that no current file points to (replaced or deleted locally).
    #[serde(default)]
    pub unreferenced: Vec<ManifestObject>,
    #[serde(default)]
    pub db_snapshot: Option<DbSnapshot>,
}

#[derive(Deserialize)]
struct ManifestHeader {
    format: String,
    version: u32,
}

impl Manifest {
    pub fn new(generation: u64, created_at: i64) -> Self {
        Self {
            format: MANIFEST_FORMAT.to_owned(),
            version: MANIFEST_VERSION,
            generation,
            created_at,
            files: Vec::new(),
            unreferenced: Vec::new(),
            db_snapshot: None,
        }
    }

    pub fn to_json(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(self).map_err(|error| BackupError::Manifest(error.to_string()))
    }

    /// Checks format and version before reading the body, so a newer manifest gives a clear error.
    pub fn from_json(json: &[u8]) -> Result<Self> {
        let invalid = |error: serde_json::Error| BackupError::Manifest(error.to_string());
        let header: ManifestHeader = serde_json::from_slice(json).map_err(invalid)?;
        if header.format != MANIFEST_FORMAT {
            return Err(BackupError::Manifest(format!("unknown format {:?}", header.format)));
        }
        if header.version == 0 || header.version > MANIFEST_VERSION {
            return Err(BackupError::UnsupportedManifestVersion {
                found: header.version,
                supported: MANIFEST_VERSION,
            });
        }
        serde_json::from_slice(json).map_err(invalid)
    }

    pub fn encrypt(&self, key: &BackupKey) -> Result<(Vec<u8>, EncryptOutcome)> {
        crypto::encrypt_bytes(key, &self.to_json()?)
    }

    pub fn decrypt(key: &BackupKey, ciphertext: &[u8]) -> Result<Self> {
        Self::from_json(&crypto::decrypt_bytes(key, ciphertext)?)
    }

    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|file| file.object.size).sum()
    }
}

/// Drive file name of a manifest generation; zero padded so names sort by generation.
pub fn manifest_file_name(generation: u64) -> String {
    format!("{MANIFEST_NAME_PREFIX}{generation:012}{MANIFEST_NAME_SUFFIX}")
}

pub fn parse_manifest_generation(file_name: &str) -> Option<u64> {
    file_name
        .strip_prefix(MANIFEST_NAME_PREFIX)?
        .strip_suffix(MANIFEST_NAME_SUFFIX)?
        .parse()
        .ok()
}

/// Turns a manifest path into a path that cannot escape the restore target.
pub fn safe_relative_path(path: &str) -> Result<PathBuf> {
    let unsafe_path = || BackupError::UnsafePath(path.to_owned());
    if path.is_empty() || path.contains('\0') {
        return Err(unsafe_path());
    }
    let mut safe = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => safe.push(part),
            _ => return Err(unsafe_path()),
        }
    }
    Ok(safe)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_object(seed: u8) -> ManifestObject {
        ManifestObject {
            object_id: ObjectId::parse(&format!("{seed:02x}").repeat(32)).unwrap(),
            blake3: "b3".repeat(32),
            size: 1234 + seed as u64,
            drive_file_id: format!("drive-{seed}"),
            cipher_size: 1500,
            cipher_md5: "d4".repeat(16),
        }
    }

    fn sample() -> Manifest {
        let mut manifest = Manifest::new(7, 1_797_000_000);
        manifest.files.push(ManifestFile {
            path: "2024/05/Ảnh đẹp.heic".to_owned(),
            mtime_ns: 1_716_000_000_123_456_789,
            object: sample_object(1),
        });
        manifest.unreferenced.push(sample_object(2));
        manifest.db_snapshot = Some(DbSnapshot {
            taken_at: 1_797_000_001,
            object: sample_object(3),
        });
        manifest
    }

    #[test]
    fn json_round_trip() {
        let manifest = sample();
        let json = manifest.to_json().unwrap();
        assert_eq!(Manifest::from_json(&json).unwrap(), manifest);
        assert_eq!(manifest.total_bytes(), 1235);
    }

    #[test]
    fn encrypted_round_trip_needs_the_key() {
        let key = BackupKey::generate();
        let manifest = sample();
        let (cipher, outcome) = manifest.encrypt(&key).unwrap();
        assert_eq!(outcome.cipher_size, cipher.len() as u64);
        assert!(!cipher.windows(4).any(|window| window == b"2024"));
        assert_eq!(Manifest::decrypt(&key, &cipher).unwrap(), manifest);
        assert!(matches!(
            Manifest::decrypt(&BackupKey::generate(), &cipher),
            Err(BackupError::Decrypt(_))
        ));
    }

    #[test]
    fn version_one_wire_format_is_stable() {
        let object = r#"{"object_id":"0101010101010101010101010101010101010101010101010101010101010101","blake3":"aa","size":3,"drive_file_id":"f1","cipher_size":300,"cipher_md5":"bb"}"#;
        let json = format!(
            r#"{{"format":"kho-anh-backup-manifest","version":1,"generation":2,"created_at":5,"files":[{{"path":"a/b.jpg","mtime_ns":9,"object":{object}}}]}}"#
        );
        let manifest = Manifest::from_json(json.as_bytes()).unwrap();
        assert_eq!(manifest.generation, 2);
        assert_eq!(manifest.files[0].path, "a/b.jpg");
        assert_eq!(manifest.files[0].object.drive_file_id, "f1");
        assert!(manifest.unreferenced.is_empty());
        assert_eq!(manifest.db_snapshot, None);
    }

    #[test]
    fn unknown_fields_are_ignored_but_newer_versions_are_refused() {
        let with_extra = r#"{"format":"kho-anh-backup-manifest","version":1,"generation":1,"created_at":0,"files":[],"future":{"x":1}}"#;
        assert_eq!(Manifest::from_json(with_extra.as_bytes()).unwrap().generation, 1);

        let newer = r#"{"format":"kho-anh-backup-manifest","version":2,"layout":"something else"}"#;
        assert!(matches!(
            Manifest::from_json(newer.as_bytes()),
            Err(BackupError::UnsupportedManifestVersion { found: 2, supported: 1 })
        ));
        let zero = r#"{"format":"kho-anh-backup-manifest","version":0}"#;
        assert!(matches!(
            Manifest::from_json(zero.as_bytes()),
            Err(BackupError::UnsupportedManifestVersion { .. })
        ));
    }

    #[test]
    fn wrong_format_and_garbage_are_refused() {
        let other = r#"{"format":"something","version":1}"#;
        assert!(matches!(
            Manifest::from_json(other.as_bytes()),
            Err(BackupError::Manifest(_))
        ));
        assert!(matches!(
            Manifest::from_json(b"not json"),
            Err(BackupError::Manifest(_))
        ));
        let bad_id = r#"{"format":"kho-anh-backup-manifest","version":1,"generation":1,"created_at":0,"files":[{"path":"a","mtime_ns":0,"object":{"object_id":"../x","blake3":"","size":0,"drive_file_id":"","cipher_size":0,"cipher_md5":""}}]}"#;
        assert!(matches!(
            Manifest::from_json(bad_id.as_bytes()),
            Err(BackupError::Manifest(_))
        ));
    }

    #[test]
    fn manifest_names_sort_by_generation() {
        assert_eq!(manifest_file_name(42), "manifest-000000000042.age");
        assert_eq!(parse_manifest_generation("manifest-000000000042.age"), Some(42));
        assert_eq!(parse_manifest_generation("manifest-x.age"), None);
        assert_eq!(parse_manifest_generation("other.age"), None);
        assert!(manifest_file_name(9) < manifest_file_name(10));
    }

    #[test]
    fn relative_paths_cannot_escape() {
        assert_eq!(
            safe_relative_path("2024/05/a.jpg").unwrap(),
            PathBuf::from("2024/05/a.jpg")
        );
        for bad in ["", "/etc/passwd", "../a", "a/../../b", "./a", "a\0b"] {
            assert!(
                matches!(safe_relative_path(bad), Err(BackupError::UnsafePath(_))),
                "{bad:?}"
            );
        }
    }
}
