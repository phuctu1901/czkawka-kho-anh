//! Dismissed cleanup groups: hiding one, listing them and bringing one back.

use rusqlite::{Transaction, params, types::Value};

use super::{
    Db, StoredGroup,
    cleanup::{members_key, members_of},
};
use crate::{
    cleanup::types::CleanupTool,
    error::{KhoError, KhoResult},
};

/// Sets the dismissed flag of a group and returns what it is remembered by: the key of all its members.
fn mark_group(tx: &Transaction<'_>, tool: CleanupTool, group_id: i64, ignored: bool) -> KhoResult<String> {
    let members: Vec<i64> = tx
        .prepare("SELECT asset_id FROM cleanup_group_assets WHERE group_id = ?")?
        .query_map([group_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let marked = tx.execute(
        "UPDATE cleanup_groups SET ignored = ?3 WHERE id = ?1 AND tool = ?2",
        params![group_id, tool.as_str(), ignored],
    )?;
    if marked == 0 {
        return Err(KhoError::NotFound(format!("nhóm #{group_id}")));
    }
    Ok(members_key(members))
}

impl Db {
    /// Hides a group for good: it stays hidden when a later run finds the same assets together again.
    pub fn ignore_cleanup_group(&self, tool: CleanupTool, group_id: i64) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            let key = mark_group(&tx, tool, group_id, true)?;
            tx.execute(
                "INSERT OR IGNORE INTO cleanup_ignored (tool, members) VALUES (?1, ?2)",
                params![tool.as_str(), key],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Shows a dismissed group again, now and when a later run finds the same assets together.
    pub fn unignore_cleanup_group(&self, tool: CleanupTool, group_id: i64) -> KhoResult<()> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            let key = mark_group(&tx, tool, group_id, false)?;
            tx.execute(
                "DELETE FROM cleanup_ignored WHERE tool = ?1 AND members = ?2",
                params![tool.as_str(), key],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    /// The dismissed groups of `tool` that still have two visible members, in the order of the group lists:
    /// most wasted bytes first, then most members.
    pub fn ignored_cleanup_groups(&self, tool: CleanupTool) -> KhoResult<Vec<StoredGroup>> {
        let mut groups = self.with(|conn| {
            members_of(
                conn,
                "g.tool = ? AND g.ignored = 1",
                vec![Value::Text(tool.as_str().to_string())],
            )
        })?;
        groups.retain(|group| group.members.len() >= 2);
        groups.sort_by_key(|group| {
            let members = group.members.len() as i64;
            (-group.size * (members - 1), -members, group.id)
        });
        Ok(groups)
    }
}
