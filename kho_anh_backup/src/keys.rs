//! The backup key: one age X25519 identity, plus the secret that names remote objects.

use std::{fmt, str::FromStr};

use age::{secrecy::ExposeSecret, x25519};

use crate::{
    error::{BackupError, Result},
    secrets::{ACCOUNT_BACKUP_KEY, SecretStore},
};

const OBJECT_ID_CONTEXT: &str = "vn.khoanh.app 2026-12-17 backup object id v1";
const OBJECT_ID_HEX_LEN: usize = 64;

/// Opaque remote name of one encrypted object: 64 lowercase hex characters.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ObjectId(String);

impl ObjectId {
    pub fn parse(text: &str) -> Option<Self> {
        let valid = text.len() == OBJECT_ID_HEX_LEN && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        valid.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Name of the Drive subfolder holding this object: the first two hex characters.
    pub fn shard(&self) -> &str {
        self.0.get(..2).unwrap_or_default()
    }

    /// File name on Drive.
    pub fn remote_name(&self) -> String {
        format!("{}.age", self.0)
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for ObjectId {
    type Error = String;

    fn try_from(text: String) -> std::result::Result<Self, Self::Error> {
        Self::parse(&text).ok_or_else(|| format!("invalid object id {text:?}"))
    }
}

impl From<ObjectId> for String {
    fn from(id: ObjectId) -> Self {
        id.0
    }
}

/// The age identity every object is encrypted to. Losing it loses the backup.
#[derive(Clone)]
pub struct BackupKey {
    identity: x25519::Identity,
    recipient: x25519::Recipient,
    name_key: [u8; blake3::KEY_LEN],
}

impl fmt::Debug for BackupKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackupKey")
            .field("recipient", &self.recipient.to_string())
            .finish_non_exhaustive()
    }
}

impl BackupKey {
    pub fn generate() -> Self {
        Self::from_identity(x25519::Identity::generate())
    }

    fn from_identity(identity: x25519::Identity) -> Self {
        let name_key = blake3::derive_key(OBJECT_ID_CONTEXT, identity.to_string().expose_secret().as_bytes());
        Self {
            recipient: identity.to_public(),
            identity,
            name_key,
        }
    }

    /// Accepts the `AGE-SECRET-KEY-1...` string in any letter case, with any whitespace or dashes
    /// a person added while copying it.
    pub fn from_recovery_code(code: &str) -> Result<Self> {
        let prefix_dash_count = "AGE-SECRET-KEY-1".matches('-').count();
        let compact: String = code
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_uppercase();
        let mut dashes_seen = 0;
        let canonical: String = compact
            .chars()
            .filter(|&c| {
                if c != '-' {
                    return true;
                }
                dashes_seen += 1;
                dashes_seen <= prefix_dash_count
            })
            .collect();
        x25519::Identity::from_str(&canonical)
            .map(Self::from_identity)
            .map_err(|_| BackupError::InvalidRecoveryCode)
    }

    /// The canonical `AGE-SECRET-KEY-1...` string, usable as an identity file for the `age` CLI.
    /// Show it once and never log it.
    pub fn recovery_code(&self) -> String {
        self.identity.to_string().expose_secret().to_owned()
    }

    /// The recovery code in groups of five characters, easier to copy by hand.
    pub fn recovery_code_grouped(&self) -> String {
        let code = self.recovery_code();
        let (prefix, body) = code
            .split_at_checked("AGE-SECRET-KEY-1".len())
            .unwrap_or((code.as_str(), ""));
        let groups: Vec<String> = body
            .as_bytes()
            .chunks(5)
            .map(|group| String::from_utf8_lossy(group).into_owned())
            .collect();
        format!("{prefix} {}", groups.join(" "))
    }

    /// The public `age1...` recipient.
    pub fn recipient(&self) -> &x25519::Recipient {
        &self.recipient
    }

    pub(crate) fn identity(&self) -> &x25519::Identity {
        &self.identity
    }

    /// Keyed BLAKE3 of the plaintext hash. Without the key nobody can tell whether a known file
    /// is in the backup, and the name says nothing about the content.
    pub fn object_id(&self, plain_blake3: &blake3::Hash) -> ObjectId {
        ObjectId(
            blake3::keyed_hash(&self.name_key, plain_blake3.as_bytes())
                .to_hex()
                .to_string(),
        )
    }

    pub fn load(store: &dyn SecretStore) -> Result<Self> {
        let code = store.get(ACCOUNT_BACKUP_KEY)?.ok_or(BackupError::KeyMissing)?;
        Self::from_recovery_code(&code)
    }

    pub fn exists(store: &dyn SecretStore) -> Result<bool> {
        Ok(store.get(ACCOUNT_BACKUP_KEY)?.is_some())
    }

    /// Refuses to replace a different key: that would orphan everything already uploaded.
    pub fn save(&self, store: &dyn SecretStore) -> Result<()> {
        if let Some(existing) = store.get(ACCOUNT_BACKUP_KEY)?
            && existing != self.recovery_code()
        {
            return Err(BackupError::SecretStore(
                "a different backup key is already stored; delete it explicitly first".to_owned(),
            ));
        }
        store.set(ACCOUNT_BACKUP_KEY, &self.recovery_code())
    }

    /// Removes the stored key. The caller is responsible for having shown the recovery code.
    pub fn delete(store: &dyn SecretStore) -> Result<()> {
        store.delete(ACCOUNT_BACKUP_KEY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemorySecretStore;

    #[test]
    fn recovery_code_round_trip() {
        let key = BackupKey::generate();
        let code = key.recovery_code();
        assert!(code.starts_with("AGE-SECRET-KEY-1"));
        let again = BackupKey::from_recovery_code(&code).unwrap();
        assert_eq!(again.recovery_code(), code);
        assert_eq!(again.recipient().to_string(), key.recipient().to_string());
    }

    #[test]
    fn recovery_code_accepts_whitespace_case_and_grouping() {
        let key = BackupKey::generate();
        let code = key.recovery_code();
        let (head, tail) = code.split_at(30);
        let messy = format!("  {}\n\t{} \r\n", head.to_lowercase(), tail);
        assert_eq!(BackupKey::from_recovery_code(&messy).unwrap().recovery_code(), code);

        let grouped = key.recovery_code_grouped();
        assert!(grouped.contains(' '));
        assert_eq!(BackupKey::from_recovery_code(&grouped).unwrap().recovery_code(), code);
        let dashed = grouped.replace(' ', "-");
        assert_eq!(BackupKey::from_recovery_code(&dashed).unwrap().recovery_code(), code);
    }

    #[test]
    fn recovery_code_rejects_garbage() {
        for bad in [
            "",
            "hello",
            "AGE-SECRET-KEY-1ABC",
            "age1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq",
        ] {
            assert!(
                matches!(
                    BackupKey::from_recovery_code(bad),
                    Err(BackupError::InvalidRecoveryCode)
                ),
                "{bad}"
            );
        }
        let mut code = BackupKey::generate().recovery_code();
        let last = code.pop().unwrap();
        code.push(if last == 'Q' { 'P' } else { 'Q' });
        assert!(
            matches!(
                BackupKey::from_recovery_code(&code),
                Err(BackupError::InvalidRecoveryCode)
            ),
            "checksum must catch a typo"
        );
    }

    #[test]
    fn object_id_is_keyed_stable_and_opaque() {
        let key = BackupKey::generate();
        let other = BackupKey::generate();
        let hash = blake3::hash(b"a well known file");
        let id = key.object_id(&hash);
        assert_eq!(
            id,
            BackupKey::from_recovery_code(&key.recovery_code())
                .unwrap()
                .object_id(&hash)
        );
        assert_ne!(id, other.object_id(&hash));
        assert_ne!(id, key.object_id(&blake3::hash(b"another file")));
        assert_ne!(id.as_str(), hash.to_hex().as_str());
        assert_eq!(id.as_str().len(), 64);
        assert!(id.as_str().starts_with(id.shard()));
        assert_eq!(id.shard().len(), 2);
        assert_eq!(id.remote_name(), format!("{id}.age"));
    }

    #[test]
    fn object_id_matches_documented_derivation() {
        let key = BackupKey::generate();
        let hash = blake3::hash(b"x");
        let name_key = blake3::derive_key(OBJECT_ID_CONTEXT, key.recovery_code().as_bytes());
        let expected = blake3::keyed_hash(&name_key, hash.as_bytes()).to_hex().to_string();
        assert_eq!(key.object_id(&hash).as_str(), expected);
    }

    #[test]
    fn object_id_parse_validates() {
        assert!(ObjectId::parse(&"a".repeat(64)).is_some());
        assert!(ObjectId::parse(&"A".repeat(64)).is_none());
        assert!(ObjectId::parse(&"a".repeat(63)).is_none());
        assert!(ObjectId::parse("../../etc").is_none());
        serde_json::from_str::<ObjectId>("\"nope\"").unwrap_err();
    }

    #[test]
    fn store_round_trip_and_no_silent_replace() {
        let store = MemorySecretStore::new();
        assert!(matches!(BackupKey::load(&store), Err(BackupError::KeyMissing)));
        assert!(!BackupKey::exists(&store).unwrap());
        let key = BackupKey::generate();
        key.save(&store).unwrap();
        key.save(&store).unwrap();
        assert!(BackupKey::exists(&store).unwrap());
        assert_eq!(BackupKey::load(&store).unwrap().recovery_code(), key.recovery_code());
        assert!(BackupKey::generate().save(&store).is_err());
        BackupKey::delete(&store).unwrap();
        BackupKey::generate().save(&store).unwrap();
    }

    #[test]
    fn debug_does_not_leak_the_secret() {
        let key = BackupKey::generate();
        let debug = format!("{key:?}");
        assert!(!debug.contains("AGE-SECRET-KEY"));
        assert!(debug.contains("age1"));
    }
}
