//! Smart search: rank every embedded picture by CLIP similarity to the query, with the text match as fallback.

use std::collections::HashSet;

use rayon::prelude::*;
use rusqlite::types::Value;

use super::{CLIP_MODEL, top_k};
use crate::{
    error::KhoResult,
    library::Library,
    model::AssetSummary,
    search::{MAX_LIMIT, ParsedQuery, conditions, parse_query, search_text},
};

/// A word that names a file rather than a scene: `IMG_0001`, `dsc01234.jpg`, `20200717`.
fn looks_like_file_name(query: &str) -> bool {
    query.split_whitespace().any(|word| {
        let digits = word.chars().filter(char::is_ascii_digit).count();
        word.contains(['.', '_']) || digits >= 4
    })
}

impl Library {
    /// Search results, best first. Smart search when the models and embeddings are there; queries that name a
    /// date or a file keep their exact text matches first, and a date also narrows the smart results.
    pub fn search(&self, query: &str, limit: u32) -> KhoResult<Vec<AssetSummary>> {
        let limit = limit.clamp(1, MAX_LIMIT);
        let parsed = parse_query(query);
        if parsed.words.is_empty() {
            return search_text(&self.db, query, limit);
        }
        let ranked = match self.smart_ranking(query, &parsed, limit) {
            Ok(Some(ranked)) => ranked,
            Ok(None) => return search_text(&self.db, query, limit),
            Err(e) => {
                log::warn!("Smart search failed, using the text match: {e}");
                return search_text(&self.db, query, limit);
            }
        };
        let text_first = parsed.year.is_some() || parsed.month.is_some() || looks_like_file_name(query);
        let mut results = if text_first {
            search_text(&self.db, query, limit)?
        } else {
            Vec::new()
        };
        let seen: HashSet<i64> = results.iter().map(|asset| asset.id).collect();
        let ids: Vec<i64> = ranked.into_iter().filter(|id| !seen.contains(id)).collect();
        results.extend(self.db.summaries_in_order(&ids)?);
        results.truncate(limit as usize);
        Ok(results)
    }

    /// Ids of the visible pictures most similar to the query; `None` when smart search is not available.
    fn smart_ranking(&self, query: &str, parsed: &ParsedQuery, limit: u32) -> KhoResult<Option<Vec<i64>>> {
        if !self.ml.models_ready() || !self.db.has_clip_embeddings(CLIP_MODEL)? {
            return Ok(None);
        }
        let index = self.ml.embedding_index(&self.db)?;
        let dated = parsed.year.is_some() || parsed.month.is_some();
        // A date is matched exactly; only the remaining words describe the scene.
        let scene = if dated {
            parsed.words.join(" ")
        } else {
            query.trim().to_string()
        };
        let text = self.ml.search_clip()?.embed_text(&scene)?;
        if index.dim != text.len() {
            return Ok(None);
        }
        let date_only = ParsedQuery {
            words: Vec::new(),
            ..parsed.clone()
        };
        let visible = self.db.visible_ids(conditions(&date_only))?;
        let scored: Vec<(i64, f32)> = index
            .ids
            .par_iter()
            .zip(index.vectors.par_chunks_exact(index.dim))
            .filter(|(id, _)| visible.contains(id))
            .map(|(id, vector)| (*id, vector.iter().zip(&text).map(|(a, b)| a * b).sum()))
            .collect();
        Ok(Some(
            top_k(scored, limit as usize).into_iter().map(|(id, _)| id).collect(),
        ))
    }
}

impl crate::db::Db {
    /// Ids that search may return: not trashed, not a hidden Live Photo video, and matching `condition`.
    pub fn visible_ids(&self, condition: Option<(String, Vec<Value>)>) -> KhoResult<HashSet<i64>> {
        let (condition, params) = condition.unwrap_or_else(|| ("1".to_string(), Vec::new()));
        self.with(|conn| {
            let sql = format!(
                "SELECT a.id FROM assets a WHERE a.trashed_at IS NULL AND a.hidden_live_video = 0 AND {condition}"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(params), |row| row.get(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    /// Summaries of `ids` in the given order.
    pub fn summaries_in_order(&self, ids: &[i64]) -> KhoResult<Vec<AssetSummary>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {} FROM assets a WHERE a.id IN ({})",
            crate::db::SUMMARY_COLUMNS,
            crate::db::placeholders(ids.len())
        );
        let mut found = self.query_summaries(&sql, ids.iter().map(|&id| Value::Integer(id)).collect())?;
        let position: std::collections::HashMap<i64, usize> = ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        found.sort_unstable_by_key(|asset| position.get(&asset.id).copied().unwrap_or(usize::MAX));
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::looks_like_file_name;

    #[test]
    fn file_name_queries() {
        assert!(looks_like_file_name("IMG_0001"));
        assert!(looks_like_file_name("dsc01234.jpg"));
        assert!(looks_like_file_name("20200717"));
        assert!(!looks_like_file_name("bãi biển"));
        assert!(!looks_like_file_name("dog on the beach"));
    }
}
