//! Text search used until the on-device AI is ready: file and folder names, camera, and dates written as
//! `2023`, `2023-05`, `5/2023`, `tháng 5 2023`, `tháng năm năm 2023`. Accents are ignored on both sides.

use std::sync::LazyLock;

use regex::Regex;
use rusqlite::types::Value;

use crate::{
    db::{Db, SUMMARY_COLUMNS},
    error::KhoResult,
    model::AssetSummary,
};

pub const MAX_LIMIT: u32 = 5000;

/// Lowercase without Vietnamese (and other Latin) diacritics; works on composed and decomposed text,
/// since macOS file names are often stored decomposed.
pub fn fold(text: &str) -> String {
    text.chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .flat_map(char::to_lowercase)
        .map(base_letter)
        .collect()
}

fn base_letter(c: char) -> char {
    match c {
        'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ' | 'ẩ' | 'ẫ' | 'ậ' | 'ä'
        | 'å' => 'a',
        'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' | 'ë' => 'e',
        'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' | 'ï' | 'î' => 'i',
        'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ' | 'ở' | 'ỡ' | 'ợ' | 'ö' => {
            'o'
        }
        'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' | 'ü' | 'û' => 'u',
        'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' => 'y',
        'đ' => 'd',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

const MONTH_WORDS: &[(&str, u32)] = &[
    ("muoi mot", 11),
    ("muoi hai", 12),
    ("muoi", 10),
    ("gieng", 1),
    ("mot", 1),
    ("hai", 2),
    ("ba", 3),
    ("tu", 4),
    ("bon", 4),
    ("nam", 5),
    ("sau", 6),
    ("bay", 7),
    ("tam", 8),
    ("chin", 9),
    ("chap", 12),
];

const YEAR: &str = r"((?:19|20)\d{2})";

static MONTH_PHRASE: LazyLock<Regex> = LazyLock::new(|| {
    let words: Vec<&str> = MONTH_WORDS.iter().map(|(word, _)| *word).collect();
    Regex::new(&format!(
        r"\bthang\s+(\d{{1,2}}|{})\b(?:\s*(?:nam\s+|/|-)?\s*{YEAR}\b)?",
        words.join("|")
    ))
    .expect("valid regex")
});
static YEAR_MONTH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"\b{YEAR}-(\d{{1,2}})\b")).expect("valid regex"));
static MONTH_SLASH_YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"\b(\d{{1,2}})/{YEAR}\b")).expect("valid regex"));
static YEAR_ALONE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"\b(?:nam\s+)?{YEAR}\b")).expect("valid regex"));

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedQuery {
    pub year: Option<i32>,
    pub month: Option<u32>,
    pub words: Vec<String>,
}

fn month_number(text: &str) -> Option<u32> {
    let month = text
        .parse()
        .ok()
        .or_else(|| MONTH_WORDS.iter().find(|(word, _)| *word == text).map(|(_, n)| *n))?;
    (1..=12).contains(&month).then_some(month)
}

pub fn parse_query(query: &str) -> ParsedQuery {
    let mut text = fold(query);
    let mut parsed = ParsedQuery::default();
    let take = |regex: &Regex, text: &mut String| -> Option<Vec<Option<String>>> {
        let caps = regex.captures(text)?;
        let groups = caps.iter().skip(1).map(|g| g.map(|m| m.as_str().to_string())).collect();
        let whole = caps.get(0)?.range();
        text.replace_range(whole, " ");
        Some(groups)
    };
    if let Some(groups) = take(&MONTH_PHRASE, &mut text) {
        parsed.month = groups.first().cloned().flatten().as_deref().and_then(month_number);
        parsed.year = groups.get(1).cloned().flatten().and_then(|y| y.parse().ok());
    } else if let Some(groups) = take(&YEAR_MONTH, &mut text) {
        parsed.year = groups.first().cloned().flatten().and_then(|y| y.parse().ok());
        parsed.month = groups.get(1).cloned().flatten().as_deref().and_then(month_number);
    } else if let Some(groups) = take(&MONTH_SLASH_YEAR, &mut text) {
        parsed.month = groups.first().cloned().flatten().as_deref().and_then(month_number);
        parsed.year = groups.get(1).cloned().flatten().and_then(|y| y.parse().ok());
    }
    if parsed.year.is_none()
        && let Some(groups) = take(&YEAR_ALONE, &mut text)
    {
        parsed.year = groups.first().cloned().flatten().and_then(|y| y.parse().ok());
    }
    parsed.words = text.split_whitespace().map(str::to_string).collect();
    parsed
}

fn escape_like(word: &str) -> String {
    word.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// SQL condition and parameters for a parsed query; `None` when it asks for nothing.
pub fn conditions(parsed: &ParsedQuery) -> Option<(String, Vec<Value>)> {
    let mut conditions = Vec::new();
    let mut params = Vec::new();
    match (parsed.year, parsed.month) {
        (Some(year), Some(month)) => {
            let prefix = format!("{year:04}-{month:02}");
            conditions.push("a.taken_at >= ? AND a.taken_at < ?".to_string());
            params.push(Value::Text(prefix.clone()));
            params.push(Value::Text(format!("{prefix}~")));
        }
        (Some(year), None) => {
            conditions.push("a.taken_at >= ? AND a.taken_at < ?".to_string());
            params.push(Value::Text(format!("{year:04}")));
            params.push(Value::Text(format!("{year:04}~")));
        }
        (None, Some(month)) => {
            conditions.push("substr(a.taken_at, 6, 2) = ?".to_string());
            params.push(Value::Text(format!("{month:02}")));
        }
        (None, None) => {}
    }
    for word in &parsed.words {
        conditions.push("a.search_text LIKE ? ESCAPE '\\'".to_string());
        params.push(Value::Text(format!("%{}%", escape_like(word))));
    }
    (!conditions.is_empty()).then(|| (conditions.join(" AND "), params))
}

pub fn search_text(db: &Db, query: &str, limit: u32) -> KhoResult<Vec<AssetSummary>> {
    let Some((condition, mut params)) = conditions(&parse_query(query)) else {
        return Ok(Vec::new());
    };
    params.push(Value::Integer(i64::from(limit.clamp(1, MAX_LIMIT))));
    let sql = format!(
        "SELECT {SUMMARY_COLUMNS} FROM assets a WHERE a.trashed_at IS NULL AND a.hidden_live_video = 0 \
         AND {condition} ORDER BY a.taken_at DESC, a.id DESC LIMIT ?"
    );
    db.query_summaries(&sql, params)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_ignores_accents_in_both_unicode_forms() {
        assert_eq!(fold("Hà Giang ĐÀ LẠT"), "ha giang da lat");
        assert_eq!(fold("Ha\u{300} Giang"), "ha giang");
        assert_eq!(fold("Tháng Năm"), "thang nam");
    }

    fn parsed(year: Option<i32>, month: Option<u32>, words: &[&str]) -> ParsedQuery {
        ParsedQuery {
            year,
            month,
            words: words.iter().map(|w| (*w).to_string()).collect(),
        }
    }

    #[test]
    fn dates_in_queries() {
        assert_eq!(parse_query("2023"), parsed(Some(2023), None, &[]));
        assert_eq!(parse_query("2023-05"), parsed(Some(2023), Some(5), &[]));
        assert_eq!(parse_query("5/2023"), parsed(Some(2023), Some(5), &[]));
        assert_eq!(parse_query("tháng 5 2023"), parsed(Some(2023), Some(5), &[]));
        assert_eq!(parse_query("tháng 5 năm 2023"), parsed(Some(2023), Some(5), &[]));
        assert_eq!(parse_query("Tháng Năm năm 2023"), parsed(Some(2023), Some(5), &[]));
        assert_eq!(parse_query("tháng mười hai"), parsed(None, Some(12), &[]));
        assert_eq!(parse_query("tháng 10"), parsed(None, Some(10), &[]));
        assert_eq!(parse_query("năm 2019 iphone"), parsed(Some(2019), None, &["iphone"]));
        assert_eq!(
            parse_query("Đà Lạt tháng 4 2021"),
            parsed(Some(2021), Some(4), &["da", "lat"])
        );
        assert_eq!(parse_query("IMG_1234"), parsed(None, None, &["img_1234"]));
    }

    #[test]
    fn like_wildcards_are_escaped() {
        let (_, params) = conditions(&parsed(None, None, &["50%_x"])).unwrap();
        assert_eq!(params, vec![Value::Text("%50\\%\\_x%".to_string())]);
        assert!(conditions(&ParsedQuery::default()).is_none());
    }
}
