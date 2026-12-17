use rusqlite::{OptionalExtension, params};

use super::Db;
use crate::error::{KhoError, KhoResult};

const ROOTS_KEY: &str = "roots";
const LAST_INDEXED_KEY: &str = "last_indexed_at";

impl Db {
    fn setting(&self, key: &str) -> KhoResult<Option<String>> {
        self.with(|conn| {
            Ok(conn
                .query_row("SELECT value FROM settings WHERE key = ?", [key], |row| row.get(0))
                .optional()?)
        })
    }

    fn set_setting(&self, key: &str, value: &str) -> KhoResult<()> {
        self.with(|conn| {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                params![key, value],
            )?;
            Ok(())
        })
    }

    pub fn roots(&self) -> KhoResult<Vec<String>> {
        match self.setting(ROOTS_KEY)? {
            Some(json) => {
                serde_json::from_str(&json).map_err(|e| KhoError::Message(format!("Cài đặt thư mục hỏng: {e}")))
            }
            None => Ok(Vec::new()),
        }
    }

    pub fn set_roots(&self, roots: &[String]) -> KhoResult<()> {
        let json = serde_json::to_string(roots).map_err(|e| KhoError::Message(e.to_string()))?;
        self.set_setting(ROOTS_KEY, &json)
    }

    pub fn last_indexed_at(&self) -> KhoResult<Option<String>> {
        self.setting(LAST_INDEXED_KEY)
    }

    pub fn set_last_indexed_at(&self, at: &str) -> KhoResult<()> {
        self.set_setting(LAST_INDEXED_KEY, at)
    }
}
