//! File names: what a client may call a file, and the ` (n)` suffix that keeps different files apart.

/// Longest name kept, in bytes; exFAT and APFS allow 255 UTF-16 units.
const MAX_NAME_BYTES: usize = 180;
const FALLBACK_NAME: &str = "upload";

/// `("IMG_1", "HEIC")` for `IMG_1.HEIC`; no extension gives `("name", "")`.
pub(crate) fn split_name(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, extension),
        _ => (name, ""),
    }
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

/// Lowercase extension with its dot (`.heic`), or an empty string.
pub(crate) fn dotted_extension(name: &str) -> String {
    match split_name(name).1 {
        "" => String::new(),
        extension => format!(".{}", extension.to_ascii_lowercase()),
    }
}

fn is_forbidden(c: char) -> bool {
    c.is_control() || matches!(c, '"' | '*' | '/' | ':' | '<' | '>' | '?' | '\\' | '|')
}

fn truncate_to(text: &str, max_bytes: usize) -> &str {
    let mut end = text.len().min(max_bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or(text)
}

/// Turns whatever a client sent as a file name into one harmless path component: the part after the last
/// slash or backslash, without characters exFAT rejects, never `.`/`..`, never hidden, never empty.
pub fn sanitize_file_name(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let cleaned: String = last.chars().map(|c| if is_forbidden(c) { '_' } else { c }).collect();
    let cleaned = cleaned
        .trim()
        .trim_end_matches(['.', ' '])
        .trim_start_matches('.')
        .trim_start();
    if cleaned.is_empty() {
        return FALLBACK_NAME.to_string();
    }
    let (stem, extension) = split_name(cleaned);
    let extension = truncate_to(extension, 16);
    let stem = truncate_to(stem, MAX_NAME_BYTES).trim_end_matches(['.', ' ']);
    match (stem.is_empty(), extension.is_empty()) {
        (true, true) => FALLBACK_NAME.to_string(),
        (true, false) => format!("{FALLBACK_NAME}.{extension}"),
        (false, true) => stem.to_string(),
        (false, false) => format!("{stem}.{extension}"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Component, Path};

    use super::*;

    #[test]
    fn suffix_goes_before_the_extension() {
        assert_eq!(suffixed("IMG_1.HEIC", 0), "IMG_1.HEIC");
        assert_eq!(suffixed("IMG_1.HEIC", 2), "IMG_1 (2).HEIC");
        assert_eq!(suffixed("README", 1), "README (1)");
        assert_eq!(dotted_extension("a.b.JPG"), ".jpg");
        assert_eq!(dotted_extension("plain"), "");
    }

    #[test]
    fn ordinary_names_pass_unchanged() {
        for name in ["IMG_0001.HEIC", "Ảnh chụp 2024.jpg", "a.b.mov", "IMG_1 (2).PNG"] {
            assert_eq!(sanitize_file_name(name), name);
        }
    }

    #[test]
    fn hostile_names_become_one_plain_component() {
        let cases = [
            ("../../etc/passwd", "passwd"),
            ("..\\..\\boot.ini", "boot.ini"),
            ("/abs/olute.jpg", "olute.jpg"),
            ("..", "upload"),
            (".", "upload"),
            ("", "upload"),
            ("   ", "upload"),
            (".hidden.jpg", "hidden.jpg"),
            ("....//....//x.png", "x.png"),
            ("a\0b.jpg", "a_b.jpg"),
            ("con:stream.jpg", "con_stream.jpg"),
            ("what?*.jpg", "what__.jpg"),
            ("trailing.jpg. . ", "trailing.jpg"),
            (".kho-anh-import", "kho-anh-import"),
            ("dir/", "upload"),
        ];
        for (raw, expected) in cases {
            let name = sanitize_file_name(raw);
            assert_eq!(name, expected, "for {raw:?}");
            let components: Vec<_> = Path::new(&name).components().collect();
            assert!(matches!(components.as_slice(), [Component::Normal(_)]), "for {raw:?}");
        }
    }

    #[test]
    fn long_names_are_cut_on_a_character_boundary() {
        let name = sanitize_file_name(&format!("{}.jpeg", "ả".repeat(300)));
        assert!(name.len() <= MAX_NAME_BYTES + 5);
        assert!(name.ends_with(".jpeg"));
    }
}
