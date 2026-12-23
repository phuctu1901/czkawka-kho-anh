//! The single owner account, login sessions and API keys. Passwords are stored as Argon2id hashes, tokens and
//! keys as SHA-256 of 256 random bits; neither secret is ever logged or kept in memory longer than a request.

use std::sync::OnceLock;

use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{Store, next_update_seq, now_wire, parse_wire};
use crate::{DeviceInfo, ServerError, error::MIN_PASSWORD_LENGTH};

/// The account the phone logs in with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerInfo {
    pub id: String,
    pub email: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Owner {
    pub(crate) id: String,
    pub(crate) email: String,
    pub(crate) name: String,
    password_hash: String,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
    pub(crate) update_seq: i64,
}

/// A logged-in device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub device: DeviceInfo,
    pub created_at: String,
    pub last_seen_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyInfo {
    pub id: String,
    pub name: String,
    pub created_at: String,
}

/// A fresh API key; `secret` is shown once and cannot be recovered.
#[derive(Clone, PartialEq, Eq)]
pub struct NewApiKey {
    pub info: ApiKeyInfo,
    pub secret: String,
}

/// What a request authenticated with.
#[derive(Clone, Debug)]
pub(crate) enum Credential {
    Session(SessionInfo),
    ApiKey(ApiKeyInfo),
}

fn random_bytes<const N: usize>() -> Result<[u8; N], ServerError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|e| ServerError::PasswordHash(e.to_string()))?;
    Ok(bytes)
}

fn new_secret() -> Result<String, ServerError> {
    Ok(URL_SAFE_NO_PAD.encode(random_bytes::<32>()?))
}

fn secret_hash(secret: &str) -> Vec<u8> {
    Sha256::digest(secret.as_bytes()).to_vec()
}

fn hash_password(password: &str) -> Result<String, ServerError> {
    let failed = |e: argon2::password_hash::Error| ServerError::PasswordHash(e.to_string());
    let salt = SaltString::encode_b64(&random_bytes::<16>()?).map_err(failed)?;
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(failed)?
        .to_string())
}

fn password_matches(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok())
}

/// Verified against when no account matches, so a wrong e-mail costs the same time as a wrong password.
fn dummy_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| hash_password("no such account").unwrap_or_default())
}

fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty() && !domain.is_empty() && !email.contains(char::is_whitespace) && !domain.contains('@')
}

fn owner_from(row: &Row<'_>) -> rusqlite::Result<Owner> {
    Ok(Owner {
        id: row.get(0)?,
        email: row.get(1)?,
        name: row.get(2)?,
        password_hash: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        update_seq: row.get(6)?,
    })
}

fn session_from(row: &Row<'_>) -> rusqlite::Result<SessionInfo> {
    Ok(SessionInfo {
        device: DeviceInfo {
            session_id: row.get(0)?,
            device_type: row.get(1)?,
            device_model: row.get(2)?,
            app_version: row.get(3)?,
        },
        created_at: row.get(4)?,
        last_seen_at: row.get(5)?,
    })
}

fn api_key_from(row: &Row<'_>) -> rusqlite::Result<ApiKeyInfo> {
    Ok(ApiKeyInfo {
        id: row.get(0)?,
        name: row.get(1)?,
        created_at: row.get(2)?,
    })
}

const OWNER_COLUMNS: &str = "id, email, name, password_hash, created_at, updated_at, update_seq";
const SESSION_COLUMNS: &str = "id, device_type, device_model, app_version, created_at, last_seen_at";
/// `last_seen_at` is rewritten at most this often, so reads do not turn into a write per request.
const TOUCH_INTERVAL_SECONDS: i64 = 60;

impl Store {
    /// Creates the owner account, or changes its e-mail, name and password. Existing sessions stay valid.
    pub fn set_owner(&self, email: &str, password: &str, name: &str) -> Result<OwnerInfo, ServerError> {
        let email = email.trim();
        if !valid_email(email) {
            return Err(ServerError::InvalidEmail(email.to_string()));
        }
        if password.chars().count() < MIN_PASSWORD_LENGTH {
            return Err(ServerError::WeakPassword);
        }
        let hash = hash_password(password)?;
        let connection = self.lock();
        let update_seq = next_update_seq(&connection)?;
        let now = now_wire();
        let changed = connection.execute(
            "UPDATE owner SET email = ?1, name = ?2, password_hash = ?3, updated_at = ?4, update_seq = ?5",
            params![email, name, hash, now, update_seq],
        )?;
        if changed == 0 {
            connection.execute(
                "INSERT INTO owner (id, email, name, password_hash, created_at, updated_at, update_seq)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
                params![uuid::Uuid::new_v4().to_string(), email, name, hash, now, update_seq],
            )?;
        }
        drop(connection);
        self.owner_info()?.ok_or(ServerError::NoOwner)
    }

    pub fn owner_info(&self) -> Result<Option<OwnerInfo>, ServerError> {
        Ok(self.owner()?.map(|owner| OwnerInfo {
            id: owner.id,
            email: owner.email,
            name: owner.name,
        }))
    }

    pub(crate) fn owner(&self) -> Result<Option<Owner>, ServerError> {
        Ok(self
            .lock()
            .query_row(&format!("SELECT {OWNER_COLUMNS} FROM owner"), [], owner_from)
            .optional()?)
    }

    /// The owner when e-mail (case-insensitive) and password match. Takes as long for a wrong e-mail.
    pub(crate) fn verify_login(&self, email: &str, password: &str) -> Result<Option<Owner>, ServerError> {
        let owner = self
            .owner()?
            .filter(|owner| owner.email.eq_ignore_ascii_case(email.trim()));
        let hash = match &owner {
            Some(owner) => owner.password_hash.clone(),
            None => dummy_hash().to_string(),
        };
        Ok(owner.filter(|_| password_matches(password, &hash)))
    }

    /// Replaces the password when `current` is right; `false` otherwise.
    pub(crate) fn change_password(&self, current: &str, new: &str) -> Result<bool, ServerError> {
        let Some(owner) = self.owner()? else {
            return Ok(false);
        };
        if !password_matches(current, &owner.password_hash) {
            return Ok(false);
        }
        self.set_owner(&owner.email, new, &owner.name)?;
        Ok(true)
    }

    /// Starts a session and returns its bearer token, the only time it exists in clear.
    pub(crate) fn create_session(&self, device: DeviceInfo) -> Result<(String, SessionInfo), ServerError> {
        let token = new_secret()?;
        let now = now_wire();
        let session = SessionInfo {
            device: DeviceInfo {
                session_id: uuid::Uuid::new_v4().to_string(),
                ..device
            },
            created_at: now.clone(),
            last_seen_at: now,
        };
        self.lock().execute(
            "INSERT INTO sessions (id, token_hash, device_type, device_model, app_version, created_at, last_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![
                session.device.session_id,
                secret_hash(&token),
                session.device.device_type,
                session.device.device_model,
                session.device.app_version,
                session.created_at
            ],
        )?;
        Ok((token, session))
    }

    pub(crate) fn session_by_token(&self, token: &str) -> Result<Option<SessionInfo>, ServerError> {
        let connection = self.lock();
        let session = connection
            .query_row(
                &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE token_hash = ?1"),
                [secret_hash(token)],
                session_from,
            )
            .optional()?;
        let Some(mut session) = session else {
            return Ok(None);
        };
        let now = chrono::Utc::now();
        let stale =
            parse_wire(&session.last_seen_at).is_none_or(|seen| (now - seen).num_seconds() >= TOUCH_INTERVAL_SECONDS);
        if stale {
            session.last_seen_at = super::to_wire(now);
            connection.execute(
                "UPDATE sessions SET last_seen_at = ?1 WHERE id = ?2",
                params![session.last_seen_at, session.device.session_id],
            )?;
        }
        Ok(Some(session))
    }

    pub(crate) fn api_key_by_secret(&self, secret: &str) -> Result<Option<ApiKeyInfo>, ServerError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT id, name, created_at FROM api_keys WHERE key_hash = ?1",
                [secret_hash(secret)],
                api_key_from,
            )
            .optional()?)
    }

    /// Devices that are logged in, most recently seen first.
    pub fn sessions(&self) -> Result<Vec<SessionInfo>, ServerError> {
        let connection = self.lock();
        let mut statement = connection.prepare(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions ORDER BY last_seen_at DESC"
        ))?;
        let sessions = statement.query_map([], session_from)?.collect::<Result<_, _>>()?;
        Ok(sessions)
    }

    /// Logs a device out; its next request gets `401`. `false` when there is no such session.
    pub fn revoke_session(&self, session_id: &str) -> Result<bool, ServerError> {
        let connection = self.lock();
        connection.execute("DELETE FROM checkpoints WHERE session_id = ?1", [session_id])?;
        Ok(connection.execute("DELETE FROM sessions WHERE id = ?1", [session_id])? > 0)
    }

    /// Logs every device out.
    pub fn revoke_all_sessions(&self) -> Result<usize, ServerError> {
        let connection = self.lock();
        connection.execute("DELETE FROM checkpoints", [])?;
        Ok(connection.execute("DELETE FROM sessions", [])?)
    }

    /// Creates a key for tools such as the Immich CLI (`x-api-key`). Keys cannot use the sync endpoints.
    pub fn create_api_key(&self, name: &str) -> Result<NewApiKey, ServerError> {
        let secret = new_secret()?;
        let info = ApiKeyInfo {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            created_at: now_wire(),
        };
        self.lock().execute(
            "INSERT INTO api_keys (id, name, key_hash, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![info.id, info.name, secret_hash(&secret), info.created_at],
        )?;
        Ok(NewApiKey { info, secret })
    }

    pub fn api_keys(&self) -> Result<Vec<ApiKeyInfo>, ServerError> {
        let connection = self.lock();
        let mut statement = connection.prepare("SELECT id, name, created_at FROM api_keys ORDER BY created_at")?;
        let keys = statement.query_map([], api_key_from)?.collect::<Result<_, _>>()?;
        Ok(keys)
    }

    pub fn revoke_api_key(&self, id: &str) -> Result<bool, ServerError> {
        Ok(self.lock().execute("DELETE FROM api_keys WHERE id = ?1", [id])? > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        (folder, store)
    }

    #[test]
    fn owner_is_validated_hashed_and_updatable() {
        let (_folder, store) = store();
        assert!(matches!(
            store.set_owner("nobody", "long enough", "A"),
            Err(ServerError::InvalidEmail(_))
        ));
        assert!(matches!(
            store.set_owner("a@b.c", "short", "A"),
            Err(ServerError::WeakPassword)
        ));
        assert_eq!(store.owner_info().unwrap(), None);

        let owner = store.set_owner("Owner@Example.com", "correct horse", "Chủ").unwrap();
        let stored: String = store
            .lock()
            .query_row("SELECT password_hash FROM owner", [], |row| row.get(0))
            .unwrap();
        assert!(stored.starts_with("$argon2id$"));
        assert!(!stored.contains("correct horse"));

        assert!(
            store
                .verify_login("owner@example.com", "correct horse")
                .unwrap()
                .is_some()
        );
        assert!(store.verify_login("owner@example.com", "wrong").unwrap().is_none());
        assert!(
            store
                .verify_login("other@example.com", "correct horse")
                .unwrap()
                .is_none()
        );

        assert!(!store.change_password("wrong", "another password").unwrap());
        assert!(store.change_password("correct horse", "another password").unwrap());
        assert!(
            store
                .verify_login("owner@example.com", "another password")
                .unwrap()
                .is_some()
        );
        assert_eq!(store.owner_info().unwrap().unwrap().id, owner.id);
    }

    #[test]
    fn tokens_and_keys_are_stored_hashed_and_can_be_revoked() {
        let (_folder, store) = store();
        let (token, session) = store.create_session(DeviceInfo::default()).unwrap();
        let key = store.create_api_key("cli").unwrap();
        let dump: Vec<Vec<u8>> = {
            let connection = store.lock();
            let mut statement = connection
                .prepare("SELECT token_hash FROM sessions UNION ALL SELECT key_hash FROM api_keys")
                .unwrap();
            statement
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(dump.len(), 2);
        assert!(dump.iter().all(|hash| hash.len() == 32));
        assert!(!dump.contains(&token.as_bytes().to_vec()));

        let found = store.session_by_token(&token).unwrap().unwrap();
        assert_eq!(found.device.session_id, session.device.session_id);
        assert!(store.session_by_token("not a token").unwrap().is_none());
        assert_eq!(store.api_key_by_secret(&key.secret).unwrap().unwrap().id, key.info.id);
        assert!(store.api_key_by_secret(&token).unwrap().is_none());

        assert!(store.revoke_session(&session.device.session_id).unwrap());
        assert!(store.session_by_token(&token).unwrap().is_none());
        assert!(store.revoke_api_key(&key.info.id).unwrap());
        assert!(store.api_key_by_secret(&key.secret).unwrap().is_none());
    }
}
