use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

use tempfile::TempDir;

use crate::{
    common::{tool_data::CommonData, traits::Search},
    tools::broken_files::{BrokenEntry, BrokenFiles, BrokenFilesParameters, CheckedTypes, CheckedTypesSingle},
};

fn run_check(dir: &TempDir, checked_types: CheckedTypes) -> Vec<BrokenEntry> {
    let params = BrokenFilesParameters::new(checked_types);
    let mut finder = BrokenFiles::new(params);
    finder.set_included_paths(vec![dir.path().to_path_buf()]);
    finder.set_recursive_search(true);
    finder.set_use_cache(false);
    let stop_flag = Arc::new(AtomicBool::new(false));
    finder.search(&stop_flag, None);
    finder.get_broken_files().clone()
}

fn get_test_resources_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test_resources");
    assert!(
        path.exists(),
        "Test resources not found at \"{}\"",
        path.to_string_lossy()
    );
    path
}

fn corrupt_file(source: &PathBuf, dest: &PathBuf, bytes_to_corrupt: usize) {
    let mut content = fs::read(source).unwrap();
    for byte in content.iter_mut().take(bytes_to_corrupt) {
        *byte = 0x11;
    }
    fs::write(dest, content).unwrap();
}

#[test]
fn test_find_broken_image() {
    let temp_dir = TempDir::new().unwrap();
    let test_resources = get_test_resources_path();

    let source_image = test_resources.join("images").join("normal.jpg");
    let broken_image = temp_dir.path().join("broken.jpg");
    corrupt_file(&source_image, &broken_image, 10);

    let params = BrokenFilesParameters::new(CheckedTypes::IMAGE);
    let mut finder = BrokenFiles::new(params);
    finder.set_included_paths(vec![temp_dir.path().to_path_buf()]);
    finder.set_recursive_search(true);
    finder.set_use_cache(false);

    let stop_flag = Arc::new(AtomicBool::new(false));
    finder.search(&stop_flag, None);

    let broken_files = finder.get_broken_files();
    assert_eq!(broken_files.len(), 1, "Should find 1 broken image file");
    assert!(broken_files[0].has_errors(), "Errors should not be empty");
}

#[test]
fn test_valid_image() {
    let temp_dir = TempDir::new().unwrap();
    let test_resources = get_test_resources_path();

    let source_image = test_resources.join("images").join("normal.jpg");
    let valid_image = temp_dir.path().join("valid.jpg");
    fs::copy(&source_image, &valid_image).unwrap();

    let params = BrokenFilesParameters::new(CheckedTypes::IMAGE);
    let mut finder = BrokenFiles::new(params);
    finder.set_included_paths(vec![temp_dir.path().to_path_buf()]);
    finder.set_recursive_search(true);
    finder.set_use_cache(false);

    let stop_flag = Arc::new(AtomicBool::new(false));
    finder.search(&stop_flag, None);

    let broken_files = finder.get_broken_files();
    assert_eq!(broken_files.len(), 0, "Should find no broken image files");
}

#[test]
fn test_broken_audio() {
    let temp_dir = TempDir::new().unwrap();
    let test_resources = get_test_resources_path();

    let source_audio = test_resources.join("audio").join("base.mp3");
    let broken_audio = temp_dir.path().join("broken.mp3");
    let file_len = fs::metadata(&source_audio).unwrap().len();
    corrupt_file(&source_audio, &broken_audio, file_len as usize);

    let good_audio = temp_dir.path().join("good.mp3");
    fs::copy(&source_audio, &good_audio).unwrap();

    let params = BrokenFilesParameters::new(CheckedTypes::AUDIO);
    let mut finder = BrokenFiles::new(params);
    finder.set_included_paths(vec![temp_dir.path().to_path_buf()]);
    finder.set_recursive_search(true);
    finder.set_use_cache(false);

    let stop_flag = Arc::new(AtomicBool::new(false));
    finder.search(&stop_flag, None);

    let broken_files = finder.get_broken_files();
    assert_eq!(broken_files.len(), 1, "Should find 1 broken audio file");
    assert!(broken_files[0].has_errors(), "Errors should not be empty");
}

#[test]
fn test_mixed_valid_and_broken_images() {
    let temp_dir = TempDir::new().unwrap();
    let test_resources = get_test_resources_path();

    let source_image1 = test_resources.join("images").join("normal.jpg");
    fs::copy(&source_image1, temp_dir.path().join("valid.jpg")).unwrap();

    let source_image2 = test_resources.join("images").join("normal2.jpg");
    corrupt_file(&source_image2, &temp_dir.path().join("broken.jpg"), 10);

    let params = BrokenFilesParameters::new(CheckedTypes::IMAGE);
    let mut finder = BrokenFiles::new(params);
    finder.set_included_paths(vec![temp_dir.path().to_path_buf()]);
    finder.set_recursive_search(true);
    finder.set_use_cache(false);

    let stop_flag = Arc::new(AtomicBool::new(false));
    finder.search(&stop_flag, None);

    let broken_files = finder.get_broken_files();
    let info = finder.get_information();

    assert_eq!(broken_files.len(), 1, "Should find only 1 broken file out of 2 total");
    assert_eq!(info.number_of_broken_files, 1, "Info should report 1 broken file");
}

#[test]
fn test_multiple_file_types() {
    let temp_dir = TempDir::new().unwrap();
    let test_resources = get_test_resources_path();

    let source_image = test_resources.join("images").join("normal.jpg");
    corrupt_file(&source_image, &temp_dir.path().join("broken.jpg"), 10);

    let source_audio = test_resources.join("audio").join("base.mp3");
    let file_len = fs::metadata(&source_audio).unwrap().len();
    corrupt_file(&source_audio, &temp_dir.path().join("broken.mp3"), file_len as usize);

    let params = BrokenFilesParameters::new(CheckedTypes::IMAGE | CheckedTypes::AUDIO);
    let mut finder = BrokenFiles::new(params);
    finder.set_included_paths(vec![temp_dir.path().to_path_buf()]);
    finder.set_recursive_search(true);
    finder.set_use_cache(false);

    let stop_flag = Arc::new(AtomicBool::new(false));
    finder.search(&stop_flag, None);

    let broken_files = finder.get_broken_files();
    assert_eq!(broken_files.len(), 2, "Should find 2 broken files");
}

#[test]
fn test_empty_directory() {
    let temp_dir = TempDir::new().unwrap();

    let params = BrokenFilesParameters::new(CheckedTypes::IMAGE);
    let mut finder = BrokenFiles::new(params);
    finder.set_included_paths(vec![temp_dir.path().to_path_buf()]);
    finder.set_recursive_search(true);
    finder.set_use_cache(false);

    let stop_flag = Arc::new(AtomicBool::new(false));
    finder.search(&stop_flag, None);

    let broken_files = finder.get_broken_files();
    assert_eq!(broken_files.len(), 0, "Should find no broken files in empty directory");
}

//  JSON

#[test]
fn test_valid_json() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("valid.json"),
        r#"{"key": "value", "number": 42, "arr": [1, 2, 3]}"#,
    )
    .unwrap();
    assert_eq!(
        run_check(&dir, CheckedTypes::MARKUP).len(),
        0,
        "valid JSON should not be flagged"
    );
}

#[test]
fn test_broken_json_unclosed_brace() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("broken.json"), r#"{"key": "value""#).unwrap();
    let results = run_check(&dir, CheckedTypes::MARKUP);
    assert_eq!(results.len(), 1);
    assert!(results[0].has_errors());
}

#[test]
fn test_broken_json_invalid_value() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("broken.json"), r#"{"key": undefined}"#).unwrap();
    let results = run_check(&dir, CheckedTypes::MARKUP);
    assert_eq!(results.len(), 1);
    assert!(results[0].has_errors());
}

//  TOML

#[test]
fn test_valid_toml() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("valid.toml"),
        "[section]\nkey = \"value\"\nnumber = 42\n",
    )
    .unwrap();
    assert_eq!(
        run_check(&dir, CheckedTypes::MARKUP).len(),
        0,
        "valid TOML should not be flagged"
    );
}

#[test]
fn test_broken_toml_missing_value() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("broken.toml"), "[section]\nkey =\n").unwrap();
    let results = run_check(&dir, CheckedTypes::MARKUP);
    assert_eq!(results.len(), 1);
    assert!(results[0].has_errors());
}

#[test]
fn test_broken_toml_duplicate_key() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("broken.toml"), "key = 1\nkey = 2\n").unwrap();
    let results = run_check(&dir, CheckedTypes::MARKUP);
    assert_eq!(results.len(), 1);
    assert!(results[0].has_errors());
}

//  YAML

#[test]
fn test_valid_yaml() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("valid.yaml"),
        "key: value\nnumber: 42\nlist:\n  - a\n  - b\n",
    )
    .unwrap();
    assert_eq!(
        run_check(&dir, CheckedTypes::MARKUP).len(),
        0,
        "valid YAML should not be flagged"
    );
}

#[test]
fn test_broken_yaml_bad_indent() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("broken.yaml"), "key: value\n  bad_indent: {\n").unwrap();
    let results = run_check(&dir, CheckedTypes::MARKUP);
    assert_eq!(results.len(), 1);
    assert!(results[0].has_errors());
}

//  XML

#[test]
fn test_valid_xml() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("valid.xml"),
        r#"<?xml version="1.0"?><root><child>value</child></root>"#,
    )
    .unwrap();
    assert_eq!(
        run_check(&dir, CheckedTypes::MARKUP).len(),
        0,
        "valid XML should not be flagged"
    );
}

#[test]
fn test_broken_xml_mismatched_tag() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("broken.xml"), "<root><child>value</root>").unwrap();
    let results = run_check(&dir, CheckedTypes::MARKUP);
    assert_eq!(results.len(), 1);
    assert!(results[0].has_errors());
}

#[test]
fn test_broken_xml_unclosed_tag() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("broken.xml"), "<root><unclosed").unwrap();
    let results = run_check(&dir, CheckedTypes::MARKUP);
    assert_eq!(results.len(), 1);
    assert!(results[0].has_errors());
}

//  SVG

#[test]
fn test_valid_svg() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("valid.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><rect width="10" height="10"/></svg>"#,
    )
    .unwrap();
    assert_eq!(
        run_check(&dir, CheckedTypes::MARKUP).len(),
        0,
        "valid SVG should not be flagged"
    );
}

#[test]
fn test_broken_svg_not_xml() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("broken.svg"), "this is not svg content at all <<<>>>").unwrap();
    let results = run_check(&dir, CheckedTypes::MARKUP);
    assert_eq!(results.len(), 1);
    assert!(results[0].has_errors());
}

//  No file types selected

#[test]
fn test_no_file_types_selected() {
    let temp_dir = TempDir::new().unwrap();
    let test_resources = get_test_resources_path();

    let source_image = test_resources.join("images").join("normal.jpg");
    corrupt_file(&source_image, &temp_dir.path().join("broken.jpg"), 10);

    let params = BrokenFilesParameters::new(CheckedTypes::NONE);
    let mut finder = BrokenFiles::new(params);
    finder.set_included_paths(vec![temp_dir.path().to_path_buf()]);
    finder.set_recursive_search(true);
    finder.set_use_cache(false);

    let stop_flag = Arc::new(AtomicBool::new(false));
    finder.search(&stop_flag, None);

    let broken_files = finder.get_broken_files();
    assert_eq!(broken_files.len(), 0, "Should find no files when no types are selected");
}

//  Video cache

fn make_broken_entry(name: &str, errors: &[(CheckedTypesSingle, Option<&str>)]) -> BrokenEntry {
    BrokenEntry {
        path: PathBuf::from(name),
        modified_date: 0,
        size: 0,
        errors: errors.iter().map(|(k, v)| (*k, v.map(str::to_string))).collect(),
        good_copy: None,
    }
}

#[test]
fn test_video_entry_checked_only_with_ffprobe_needs_recheck_when_both_methods_enabled() {
    let entry = make_broken_entry("a.mp4", &[(CheckedTypesSingle::VideoFfprobe, None)]);
    let both = CheckedTypes::VIDEO_FFPROBE | CheckedTypes::VIDEO_FFMPEG;
    assert!(BrokenFiles::video_entry_missing_required_checks(&entry, both));
}

#[test]
fn test_video_entry_checked_with_both_methods_does_not_need_recheck() {
    let entry = make_broken_entry(
        "a.mp4",
        &[
            (CheckedTypesSingle::VideoFfprobe, None),
            (CheckedTypesSingle::VideoFfmpeg, None),
        ],
    );
    let both = CheckedTypes::VIDEO_FFPROBE | CheckedTypes::VIDEO_FFMPEG;
    assert!(!BrokenFiles::video_entry_missing_required_checks(&entry, both));
}

#[test]
fn test_move_cached_video_entries_promotes_only_entries_missing_required_checks() {
    let mut records_already_cached = BTreeMap::from([
        (
            "ffprobe_only.mp4".to_string(),
            make_broken_entry("ffprobe_only.mp4", &[(CheckedTypesSingle::VideoFfprobe, None)]),
        ),
        (
            "both.mp4".to_string(),
            make_broken_entry(
                "both.mp4",
                &[
                    (CheckedTypesSingle::VideoFfprobe, None),
                    (CheckedTypesSingle::VideoFfmpeg, None),
                ],
            ),
        ),
    ]);
    let mut non_cached_files_to_check = BTreeMap::new();

    let both = CheckedTypes::VIDEO_FFPROBE | CheckedTypes::VIDEO_FFMPEG;
    BrokenFiles::move_cached_entries_missing_required_checks(
        &mut records_already_cached,
        &mut non_cached_files_to_check,
        both,
    );

    assert!(
        records_already_cached.contains_key("both.mp4"),
        "fully checked entry should stay cached"
    );
    assert!(
        !records_already_cached.contains_key("ffprobe_only.mp4"),
        "partially checked entry should be promoted"
    );
    assert!(non_cached_files_to_check.contains_key("ffprobe_only.mp4"));

    let promoted = &non_cached_files_to_check["ffprobe_only.mp4"];
    assert!(promoted.errors.contains_key(&CheckedTypesSingle::VideoFfprobe));
    assert!(!promoted.errors.contains_key(&CheckedTypesSingle::VideoFfmpeg));
}

#[test]
fn test_non_video_entry_never_needs_recheck_when_video_modes_enabled() {
    let entry = make_broken_entry("image.jpg", &[(CheckedTypesSingle::Image, None)]);
    let both = CheckedTypes::VIDEO_FFPROBE | CheckedTypes::VIDEO_FFMPEG;
    assert!(!BrokenFiles::video_entry_missing_required_checks(&entry, both));
}

#[test]
fn test_move_cached_entries_keeps_non_video_entries_cached_when_video_modes_enabled() {
    let mut records_already_cached = BTreeMap::from([
        (
            "image.jpg".to_string(),
            make_broken_entry("image.jpg", &[(CheckedTypesSingle::Image, None)]),
        ),
        (
            "archive.zip".to_string(),
            make_broken_entry("archive.zip", &[(CheckedTypesSingle::Archive, None)]),
        ),
    ]);
    let mut non_cached_files_to_check = BTreeMap::new();

    let both = CheckedTypes::VIDEO_FFPROBE | CheckedTypes::VIDEO_FFMPEG;
    BrokenFiles::move_cached_entries_missing_required_checks(
        &mut records_already_cached,
        &mut non_cached_files_to_check,
        both,
    );

    assert!(
        records_already_cached.contains_key("image.jpg"),
        "non-video entries should stay cached"
    );
    assert!(
        records_already_cached.contains_key("archive.zip"),
        "non-video entries should stay cached"
    );
    assert!(
        non_cached_files_to_check.is_empty(),
        "no non-video entry should be promoted for recheck"
    );
}

fn get_heif_images_path() -> std::path::PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("test_resources")
        .join("heif_images");
    assert!(
        path.exists(),
        "HEIF test resources not found at \"{}\"",
        path.to_string_lossy()
    );
    path
}

#[test]
fn test_valid_avif_not_flagged_as_broken() {
    let temp_dir = TempDir::new().unwrap();
    let src = get_heif_images_path().join("small_red.avif");
    fs::copy(&src, temp_dir.path().join("small_red.avif")).unwrap();

    let results = run_check(&temp_dir, CheckedTypes::IMAGE);
    assert_eq!(results.len(), 0, "Valid AVIF should not be flagged as broken");
}

#[test]
fn test_corrupt_avif_is_flagged_as_broken() {
    let temp_dir = TempDir::new().unwrap();
    let src = get_heif_images_path().join("small_red.avif");
    let dest = temp_dir.path().join("broken.avif");
    corrupt_file(&src, &dest, 20);

    let results = run_check(&temp_dir, CheckedTypes::IMAGE);
    assert_eq!(results.len(), 1, "Corrupt AVIF should be detected as broken");
    assert!(results[0].has_errors(), "Broken AVIF entry should have errors");
}

#[test]
fn test_multiple_avif_valid_and_broken() {
    let temp_dir = TempDir::new().unwrap();
    let heif_path = get_heif_images_path();

    fs::copy(heif_path.join("large_red.avif"), temp_dir.path().join("valid.avif")).unwrap();
    fs::copy(heif_path.join("small_blue.avif"), temp_dir.path().join("valid2.avif")).unwrap();
    corrupt_file(
        &heif_path.join("small_red.avif"),
        &temp_dir.path().join("broken.avif"),
        20,
    );

    let results = run_check(&temp_dir, CheckedTypes::IMAGE);
    assert_eq!(results.len(), 1, "Only the corrupted AVIF should be detected");
    assert!(results[0].has_errors());
}

fn get_heic_image_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("test_resources")
        .join("heic")
        .join("small.heic")
}

#[test]
fn test_heic_valid_and_truncated() {
    let temp_dir = TempDir::new().unwrap();
    let source = get_heic_image_path();
    fs::copy(&source, temp_dir.path().join("valid.heic")).unwrap();
    let mut content = fs::read(&source).unwrap();
    content.truncate(content.len() * 6 / 10);
    fs::write(temp_dir.path().join("cut.heic"), content).unwrap();

    let results = run_check(&temp_dir, CheckedTypes::IMAGE);
    assert_eq!(results.len(), 1, "Only the truncated HEIC should be detected");
    assert!(results[0].path.ends_with("cut.heic"));
}

#[test]
fn test_jpeg_with_appended_picture_not_flagged_as_broken() {
    let temp_dir = TempDir::new().unwrap();
    let original = fs::read(get_test_resources_path().join("images").join("normal.jpg")).unwrap();
    fs::write(
        temp_dir.path().join("mpf.jpg"),
        [original.as_slice(), &original].concat(),
    )
    .unwrap();

    let results = run_check(&temp_dir, CheckedTypes::IMAGE);
    assert_eq!(
        results.len(),
        0,
        "A complete JPEG with an appended picture is not broken"
    );
}

//  Good copies of broken images

fn scramble_after_header(source: &[u8]) -> Vec<u8> {
    let mut bytes = source.to_vec();
    for byte in bytes.iter_mut().take(64) {
        *byte = 0x11;
    }
    bytes
}

fn good_copy_of<'a>(
    results: &'a [BrokenEntry],
    name: &str,
) -> Option<&'a crate::tools::broken_files::good_copy::GoodCopy> {
    results
        .iter()
        .find(|entry| entry.path.file_name().is_some_and(|n| n == name))
        .and_then(|entry| entry.good_copy.as_ref())
}

#[test]
fn test_broken_image_gets_readable_copy_with_same_name_and_size() {
    use crate::tools::broken_files::good_copy::GoodCopyMatch;

    let temp_dir = TempDir::new().unwrap();
    let original = fs::read(get_test_resources_path().join("images").join("normal.jpg")).unwrap();
    let other = fs::read(get_test_resources_path().join("images").join("normal2.jpg")).unwrap();
    fs::write(temp_dir.path().join("IMG_0001.JPG"), scramble_after_header(&original)).unwrap();
    fs::write(temp_dir.path().join("IMG_0001 - Copy (2).jpeg"), &original).unwrap();
    // Twin of the broken file stored under a generated name, as photo libraries do
    fs::write(temp_dir.path().join("0f3a9c.jpg"), scramble_after_header(&original)).unwrap();
    // Same name, readable but re-encoded
    fs::write(temp_dir.path().join("IMG_0002.jpg"), scramble_after_header(&other)).unwrap();
    fs::write(temp_dir.path().join("IMG_0002 copy.jpg"), &original).unwrap();
    // Nothing related
    fs::write(
        temp_dir.path().join("lonely.jpg"),
        scramble_after_header(&original[..original.len() - 7]),
    )
    .unwrap();

    let results = run_check(&temp_dir, CheckedTypes::IMAGE);
    assert_eq!(results.len(), 4);

    let first = good_copy_of(&results, "IMG_0001.JPG").unwrap();
    assert!(first.path.ends_with("IMG_0001 - Copy (2).jpeg"));
    assert_eq!(first.matched_by, GoodCopyMatch::NameAndSize);

    let twin = good_copy_of(&results, "0f3a9c.jpg").unwrap();
    assert!(twin.path.ends_with("IMG_0001 - Copy (2).jpeg"));
    assert_eq!(twin.matched_by, GoodCopyMatch::NameAndSize);

    let second = good_copy_of(&results, "IMG_0002.jpg").unwrap();
    assert!(second.path.ends_with("IMG_0002 copy.jpg"));
    assert_eq!(second.matched_by, GoodCopyMatch::Name);

    assert!(good_copy_of(&results, "lonely.jpg").is_none());
}

#[test]
fn test_normalized_stem_removes_copy_markers() {
    use crate::tools::broken_files::good_copy::normalized_stem;

    let stem = |name: &str| normalized_stem(&PathBuf::from(name));
    assert_eq!(stem("IMG_1.JPG").as_deref(), Some("img_1"));
    assert_eq!(stem("IMG_1 - Copy.JPG").as_deref(), Some("img_1"));
    assert_eq!(stem("DSC03040 - Copy - Copy (2).JPG").as_deref(), Some("dsc03040"));
    assert_eq!(stem("On phuc tra (1).JPG").as_deref(), Some("on phuc tra"));
    assert_eq!(stem("anh (moi).jpg").as_deref(), Some("anh (moi)"));
    // A burst counter is a different photo, it must stay
    assert_eq!(
        stem("IMG_20160209_154407_1.jpg").as_deref(),
        Some("img_20160209_154407_1")
    );
}
