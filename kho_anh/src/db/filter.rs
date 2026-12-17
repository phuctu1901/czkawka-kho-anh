use rusqlite::types::Value;

use crate::model::AssetFilter;

/// `WHERE` clause (without the keyword) for assets aliased `a`, plus its parameters.
pub fn where_clause(filter: &AssetFilter) -> (String, Vec<Value>) {
    let mut conditions = vec!["a.hidden_live_video = 0"];
    let mut params = Vec::new();
    if filter.trashed == Some(true) {
        conditions.push("a.trashed_at IS NOT NULL");
    } else {
        conditions.push("a.trashed_at IS NULL");
    }
    if filter.favorites == Some(true) {
        conditions.push("a.favorite = 1");
    }
    if filter.undated == Some(true) {
        conditions.push("a.taken_at IS NULL");
    }
    if let Some(kind) = filter.kind {
        conditions.push("a.kind = ?");
        params.push(Value::Text(kind.as_str().to_string()));
    }
    if let Some(album_id) = filter.album_id {
        conditions.push("EXISTS (SELECT 1 FROM album_assets aa WHERE aa.asset_id = a.id AND aa.album_id = ?)");
        params.push(Value::Integer(album_id));
    }
    if let Some(person_id) = filter.person_id {
        conditions.push("EXISTS (SELECT 1 FROM faces f WHERE f.asset_id = a.id AND f.person_id = ?)");
        params.push(Value::Integer(person_id));
    }
    (conditions.join(" AND "), params)
}

/// Condition selecting one timeline bucket: `YYYY-MM` or `undated`.
pub fn bucket_condition(key: &str) -> Option<(String, Vec<Value>)> {
    if key == "undated" {
        return Some(("a.taken_at IS NULL".to_string(), Vec::new()));
    }
    let valid = key.len() == 7
        && key
            .bytes()
            .enumerate()
            .all(|(i, b)| if i == 4 { b == b'-' } else { b.is_ascii_digit() });
    valid.then(|| {
        (
            "a.taken_at >= ? AND a.taken_at < ?".to_string(),
            vec![Value::Text(key.to_string()), Value::Text(format!("{key}~"))],
        )
    })
}
