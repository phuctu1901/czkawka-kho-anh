use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use tempfile::TempDir;

use crate::{
    common::{tool_data::CommonData, traits::Search},
    tools::photo_organizer::{
        FolderLayout, OrganizeEntry, PhotoOrganizer, PhotoOrganizerParameters, PlannedAction,
        apply::{OrganizeReport, Transfer, TransferMode, latest_journal, organize_files, undo_journal},
        date::{DateSource, TakenDate, date_from_file_name, date_from_unix_seconds, parse_exif_date},
    },
};

const fn date(year: u16, month: u8, day: u8) -> TakenDate {
    TakenDate {
        year,
        month: Some(month),
        day: Some(day),
    }
}

fn plan(input: &Path, output: &Path, layout: FolderLayout) -> Vec<OrganizeEntry> {
    let mut params = PhotoOrganizerParameters::new(output.to_path_buf());
    params.layout = layout;
    let mut organizer = PhotoOrganizer::new(params);
    organizer.set_included_paths(vec![input.to_path_buf()]);
    organizer.set_use_cache(false);
    organizer.search(&Arc::new(AtomicBool::new(false)), None);
    let mut entries = organizer.get_entries().clone();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}

fn apply(entries: &[OrganizeEntry], output: &Path, mode: TransferMode) -> OrganizeReport {
    let transfers: Vec<Transfer> = entries
        .iter()
        .filter(|e| e.action == PlannedAction::Transfer)
        .map(|e| Transfer {
            source: e.path.clone(),
            target: e.target.clone(),
        })
        .collect();
    organize_files(&transfers, mode, output, &Arc::new(AtomicBool::new(false)))
}

fn write(path: &Path, content: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn test_jpeg() -> Vec<u8> {
    fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test_resources/images/normal.jpg")).unwrap()
}

#[test]
fn test_dates_from_names_and_exif_text() {
    assert_eq!(date_from_file_name("IMG_20160209_161249.jpg"), Some(date(2016, 2, 9)));
    assert_eq!(
        date_from_file_name("photo_2023-05-12_10-11-12.jpg"),
        Some(date(2023, 5, 12))
    );
    assert_eq!(date_from_file_name("IMG-20190101-WA0001.jpeg"), Some(date(2019, 1, 1)));
    assert_eq!(
        date_from_file_name("Screenshot 2019.01.02 at 10.00.png"),
        Some(date(2019, 1, 2))
    );
    assert_eq!(date_from_file_name("1639471234567.jpg"), Some(date(2021, 12, 14)));
    // Ids of chat apps are not dates
    assert_eq!(date_from_file_name("received_123456789012345.jpeg"), None);
    assert_eq!(date_from_file_name("DSC03040.JPG"), None);
    assert_eq!(date_from_file_name("IMG_20161340_000000.jpg"), None);

    assert_eq!(parse_exif_date("2015:09:13 08:01:02"), Some(date(2015, 9, 13)));
    assert_eq!(parse_exif_date("0000:00:00 00:00:00"), None);
    assert_eq!(date_from_unix_seconds(0), None);
    assert_eq!(date_from_unix_seconds(1_455_007_996), Some(date(2016, 2, 9)));
}

#[test]
fn test_plan_uses_name_then_folder_and_resolves_conflicts() {
    let dir = TempDir::new().unwrap();
    // Scanned paths are canonical (`/private/var` on macOS)
    let root = dir.path().canonicalize().unwrap();
    let input = root.join("in");
    let output = root.join("out");
    let jpeg = test_jpeg();
    write(&input.join("a/IMG_20160209_161249.jpg"), b"first");
    write(&input.join("b/IMG_20160209_161249.jpg"), b"second");
    write(&input.join("Ha Giang 2015/DSC0001.jpg"), b"third");
    write(&input.join("misc/no_date.png"), b"fourth");
    write(&input.join("misc/notes.txt"), b"not a photo");
    // Identical file already in the library
    write(&output.join("2016/02/IMG_20160209_161250.jpg"), &jpeg);
    write(&input.join("c/IMG_20160209_161250.jpg"), &jpeg);

    let entries = plan(&input, &output, FolderLayout::YearMonth);
    let targets: Vec<(String, PathBuf, PlannedAction, Option<DateSource>)> = entries
        .iter()
        .map(|e| {
            (
                e.path.strip_prefix(&input).unwrap().to_string_lossy().to_string(),
                e.target.strip_prefix(&output).unwrap().to_path_buf(),
                e.action,
                e.date_source,
            )
        })
        .collect();
    assert_eq!(
        targets,
        vec![
            (
                "Ha Giang 2015/DSC0001.jpg".to_string(),
                PathBuf::from("2015/DSC0001.jpg"),
                PlannedAction::Transfer,
                Some(DateSource::FolderName)
            ),
            (
                "a/IMG_20160209_161249.jpg".to_string(),
                PathBuf::from("2016/02/IMG_20160209_161249.jpg"),
                PlannedAction::Transfer,
                Some(DateSource::FileName)
            ),
            (
                "b/IMG_20160209_161249.jpg".to_string(),
                PathBuf::from("2016/02/IMG_20160209_161249 (2).jpg"),
                PlannedAction::Transfer,
                Some(DateSource::FileName)
            ),
            (
                "c/IMG_20160209_161250.jpg".to_string(),
                PathBuf::from("2016/02/IMG_20160209_161250.jpg"),
                PlannedAction::AlreadyAtTarget,
                Some(DateSource::FileName)
            ),
            (
                "misc/no_date.png".to_string(),
                PathBuf::from("Undated/no_date.png"),
                PlannedAction::Transfer,
                None
            ),
        ]
    );
}

#[test]
fn test_move_and_undo_restore_every_file() {
    let dir = TempDir::new().unwrap();
    let library = dir.path().join("library");
    write(&library.join("old/IMG_20160209_161249.jpg"), b"one");
    write(&library.join("old/deeper/IMG_20170101_000000.heic"), b"two");
    write(&library.join("2016/02/IMG_20160209_000000.jpg"), b"already in place");

    // Organizing a library into itself
    let entries = plan(&library, &library, FolderLayout::YearMonthDay);
    assert_eq!(entries.len(), 3, "{entries:?}");
    let report = apply(&entries, &library, TransferMode::Move);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(report.done, 3);
    assert_eq!(
        fs::read(library.join("2016/02/09/IMG_20160209_161249.jpg")).unwrap(),
        b"one"
    );
    assert_eq!(
        fs::read(library.join("2017/01/01/IMG_20170101_000000.heic")).unwrap(),
        b"two"
    );
    assert_eq!(
        fs::read(library.join("2016/02/09/IMG_20160209_000000.jpg")).unwrap(),
        b"already in place"
    );
    assert!(!library.join("old/IMG_20160209_161249.jpg").exists());

    let journal = latest_journal(&library).unwrap();
    assert_eq!(journal, report.journal.unwrap());
    let undo = undo_journal(&journal);
    assert!(undo.errors.is_empty(), "{:?}", undo.errors);
    assert_eq!(undo.done, 3);
    assert_eq!(fs::read(library.join("old/IMG_20160209_161249.jpg")).unwrap(), b"one");
    assert_eq!(
        fs::read(library.join("old/deeper/IMG_20170101_000000.heic")).unwrap(),
        b"two"
    );
    assert_eq!(
        fs::read(library.join("2016/02/IMG_20160209_000000.jpg")).unwrap(),
        b"already in place"
    );
    assert!(
        latest_journal(&library).is_none(),
        "An undone journal is not offered again"
    );
    assert!(
        !library.join("2017").exists(),
        "Dated folders emptied by undo are removed"
    );
    assert!(
        library.join("2016/02").exists(),
        "A folder that held files before stays"
    );
}

#[test]
fn test_copy_mode_keeps_sources_and_undo_removes_copies() {
    let dir = TempDir::new().unwrap();
    let input = dir.path().join("in");
    let output = dir.path().join("out");
    write(&input.join("IMG_20200101_000000.jpg"), b"photo");

    let entries = plan(&input, &output, FolderLayout::Year);
    let report = apply(&entries, &output, TransferMode::Copy);
    assert_eq!(report.done, 1);
    assert!(input.join("IMG_20200101_000000.jpg").exists());
    assert_eq!(fs::read(output.join("2020/IMG_20200101_000000.jpg")).unwrap(), b"photo");

    let undo = undo_journal(&report.journal.unwrap());
    assert!(undo.errors.is_empty(), "{:?}", undo.errors);
    assert!(!output.join("2020/IMG_20200101_000000.jpg").exists());
    assert!(input.join("IMG_20200101_000000.jpg").exists());
}

#[test]
fn test_existing_target_is_never_overwritten() {
    let dir = TempDir::new().unwrap();
    write(&dir.path().join("a.jpg"), b"source");
    write(&dir.path().join("b.jpg"), b"someone else");
    let transfers = [Transfer {
        source: dir.path().join("a.jpg"),
        target: dir.path().join("b.jpg"),
    }];
    let report = organize_files(
        &transfers,
        TransferMode::Move,
        dir.path(),
        &Arc::new(AtomicBool::new(false)),
    );
    assert_eq!(report.done, 0);
    assert_eq!(report.errors.len(), 1);
    assert_eq!(fs::read(dir.path().join("b.jpg")).unwrap(), b"someone else");
    assert_eq!(fs::read(dir.path().join("a.jpg")).unwrap(), b"source");
    assert!(report.journal.is_none());
}
