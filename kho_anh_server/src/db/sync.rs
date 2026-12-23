//! Per-session sync checkpoints and the asset metadata the phone stores on the server (its iCloud ids).

use std::collections::HashMap;

use rusqlite::params;

use super::{Store, next_update_seq, now_wire};
use crate::ServerError;

/// One stored metadata item: `(update_seq, asset id, key, value as JSON text, updated at)`.
pub(crate) type MetadataItem = (i64, String, String, String, String);

impl Store {
    /// Entity type to the last acknowledgement the session sent for it.
    pub(crate) fn checkpoints(&self, session_id: &str) -> Result<HashMap<String, String>, ServerError> {
        let connection = self.lock();
        let mut statement = connection.prepare("SELECT type, ack FROM checkpoints WHERE session_id = ?1")?;
        let rows = statement
            .query_map([session_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    pub(crate) fn set_checkpoints(&self, session_id: &str, acks: &[(String, String)]) -> Result<(), ServerError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        for (entity_type, ack) in acks {
            transaction.execute(
                "INSERT INTO checkpoints (session_id, type, ack) VALUES (?1, ?2, ?3)
                 ON CONFLICT (session_id, type) DO UPDATE SET ack = excluded.ack",
                params![session_id, entity_type, ack],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Drops the checkpoints of the given types, or all of them, so the next stream sends those again.
    pub(crate) fn delete_checkpoints(&self, session_id: &str, types: Option<&[String]>) -> Result<(), ServerError> {
        let connection = self.lock();
        match types {
            None => {
                connection.execute("DELETE FROM checkpoints WHERE session_id = ?1", [session_id])?;
            }
            Some(types) => {
                for entity_type in types {
                    connection.execute(
                        "DELETE FROM checkpoints WHERE session_id = ?1 AND type = ?2",
                        params![session_id, entity_type],
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Stores a metadata value for an existing asset; `None` when the asset is unknown.
    pub(crate) fn upsert_metadata(
        &self,
        asset_id: &str,
        key: &str,
        value: &str,
    ) -> Result<Option<String>, ServerError> {
        let connection = self.lock();
        let known: bool = connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM assets WHERE id = ?1)",
            [asset_id],
            |row| row.get(0),
        )?;
        if !known {
            return Ok(None);
        }
        let updated_at = now_wire();
        let update_seq = next_update_seq(&connection)?;
        connection.execute(
            "INSERT INTO asset_metadata (asset_id, key, value, updated_at, update_seq) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (asset_id, key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at,
                 update_seq = excluded.update_seq",
            params![asset_id, key, value, updated_at, update_seq],
        )?;
        Ok(Some(updated_at))
    }

    pub(crate) fn metadata_after(&self, update_seq: i64, limit: usize) -> Result<Vec<MetadataItem>, ServerError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT update_seq, asset_id, key, value, updated_at FROM asset_metadata WHERE update_seq > ?1
             ORDER BY update_seq LIMIT ?2",
        )?;
        let rows = statement
            .query_map(params![update_seq, limit as i64], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    pub(crate) fn metadata_of(&self, asset_id: &str) -> Result<Vec<MetadataItem>, ServerError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT update_seq, asset_id, key, value, updated_at FROM asset_metadata WHERE asset_id = ?1 ORDER BY key",
        )?;
        let rows = statement
            .query_map([asset_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }
}
