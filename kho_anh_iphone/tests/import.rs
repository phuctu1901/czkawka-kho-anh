//! The engine end to end against a fake phone and temporary folders.
#![expect(clippy::unwrap_used, reason = "test helpers, a failure should abort the test")]
#![expect(clippy::indexing_slicing, reason = "test helpers, a failure should abort the test")]

mod common;

use std::{
    fs, io,
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, UNIX_EPOCH},
};

use common::{DEVICE_ID, FakePhone, jpeg_with_exif_date, unix};
use kho_anh_iphone::{
    Decision, FailureKind, ImportOptions, ImportOutcome, ImportStage, ImportStatus, Importer, MemoryLibraryIndex,
    PhoneError, WORK_FOLDER, imported_files, list_imports, undo_import,
};

const ROLL: &str = "DCIM/100APPLE";

fn import(phone: &FakePhone, index: &MemoryLibraryIndex, destination: &Path) -> ImportOutcome {
    Importer::new(phone, index)
        .run(DEVICE_ID, destination, &AtomicBool::new(false), &mut |_| {})
        .unwrap()
}

fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// exFAT keeps modification times in 2 s steps.
fn assert_modified_at(path: &Path, taken_at: &str) {
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    let expected = UNIX_EPOCH + Duration::from_secs(unix(taken_at) as u64);
    let difference = modified.duration_since(expected).unwrap_or_else(|e| e.duration());
    assert!(
        difference <= Duration::from_secs(2),
        "{path:?} modified {difference:?} off"
    );
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn new_files_land_in_year_and_month_of_capture() {
    let library = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    phone
        .add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"march photo")
        .add(ROLL, "IMG_0002.MOV", "2023-12-31T23:59:58", b"new year video");

    let outcome = import(&phone, &MemoryLibraryIndex::new(), library.path());

    let photo = library.path().join("2024/03/IMG_0001.HEIC");
    let video = library.path().join("2023/12/IMG_0002.MOV");
    assert_eq!(fs::read(&photo).unwrap(), b"march photo");
    assert_eq!(fs::read(&video).unwrap(), b"new year video");
    assert_modified_at(&photo, "2024-03-05T10:00:00");
    assert_modified_at(&video, "2023-12-31T23:59:58");
    assert_eq!(
        outcome.placed.iter().map(|file| file.path.clone()).collect::<Vec<_>>(),
        vec![photo, video]
    );
    assert_eq!(outcome.placed[0].record.blake3, blake3_hex(b"march photo"));
    assert_eq!(
        outcome.placed[0].record.taken_at.as_deref(),
        Some("2024-03-05T10:00:00")
    );
    assert_eq!(
        (outcome.errors.len(), outcome.cancelled, outcome.already_in_library),
        (0, false, 0)
    );

    // Only the journal stays behind in the work folder.
    let import_id = outcome.import_id.unwrap();
    assert_eq!(
        names_in(&library.path().join(WORK_FOLDER)),
        vec![format!("{import_id}.jsonl")]
    );
}

#[test]
fn second_import_finds_nothing_new() {
    let library = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    phone.add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"one").add(
        ROLL,
        "IMG_0002.HEIC",
        "2024-03-06T10:00:00",
        b"two",
    );
    let index = MemoryLibraryIndex::new();
    import(&phone, &index, library.path());

    let importer = Importer::new(&phone, &index);
    let plan = importer
        .plan(DEVICE_ID, library.path(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        (
            plan.summary.total,
            plan.summary.new_items,
            plan.summary.already_in_library
        ),
        (2, 0, 2)
    );
    assert!(
        plan.groups
            .iter()
            .flat_map(|group| &group.members)
            .all(|member| member.decision == Decision::ImportedBefore)
    );

    let again = import(&phone, &index, library.path());
    assert_eq!(
        (again.placed.len(), again.already_in_library, again.import_id),
        (0, 2, None)
    );
    assert_eq!(phone.download_count(), 2);
    assert_eq!(list_imports(library.path()).unwrap().len(), 1);
}

#[test]
fn files_known_to_the_index_are_not_downloaded() {
    let library = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    phone
        .add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"by name")
        .add(ROLL, "IMG_0002.HEIC", "2024-03-06T11:00:00", b"by date")
        .add(ROLL, "IMG_0003.HEIC", "2024-03-07T12:00:00", b"by hash")
        .add(ROLL, "IMG_0004.HEIC", "2024-03-08T13:00:00", b"really new");
    let mut index = MemoryLibraryIndex::new();
    index.add("img_0001.heic", 7, None, None);
    index.add("renamed.heic", 7, Some("2024-03-06T11:00:00"), None);
    index.add("elsewhere.heic", 99, None, Some(&blake3_hex(b"by hash")));

    let importer = Importer::new(&phone, &index);
    let plan = importer
        .plan(DEVICE_ID, library.path(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        (
            plan.summary.total,
            plan.summary.new_items,
            plan.summary.new_bytes,
            plan.summary.already_in_library
        ),
        (4, 2, 7 + 10, 2)
    );
    assert_eq!(plan.summary.destination, library.path().to_string_lossy());
    assert!(plan.summary.free_bytes > 0);

    let outcome = import(&phone, &index, library.path());
    assert_eq!(
        *phone.downloaded_names.lock().unwrap(),
        vec!["IMG_0003.HEIC", "IMG_0004.HEIC"]
    );
    assert_eq!(names_in(&library.path().join("2024/03")), vec!["IMG_0004.HEIC"]);
    assert_eq!((outcome.placed.len(), outcome.already_in_library), (1, 3));
}

#[test]
fn name_collisions_get_a_suffix_and_identical_files_are_skipped() {
    let library = tempfile::tempdir().unwrap();
    let month = library.path().join("2024/03");
    fs::create_dir_all(&month).unwrap();
    fs::write(month.join("IMG_0001.HEIC"), b"an older, different photo").unwrap();
    fs::write(month.join("IMG_0002.HEIC"), b"different too").unwrap();
    fs::write(month.join("IMG_0002 (1).HEIC"), b"same bytes").unwrap();
    fs::write(month.join("IMG_0003.HEIC"), b"same size").unwrap();
    let mut phone = FakePhone::default();
    phone
        .add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"new photo")
        .add(ROLL, "IMG_0002.HEIC", "2024-03-05T10:00:01", b"same bytes")
        .add(ROLL, "IMG_0003.HEIC", "2024-03-05T10:00:02", b"SAME SIZE");

    let outcome = import(&phone, &MemoryLibraryIndex::new(), library.path());

    assert_eq!(
        fs::read(month.join("IMG_0001.HEIC")).unwrap(),
        b"an older, different photo"
    );
    assert_eq!(fs::read(month.join("IMG_0001 (1).HEIC")).unwrap(), b"new photo");
    assert_eq!(
        names_in(&month),
        vec![
            "IMG_0001 (1).HEIC",
            "IMG_0001.HEIC",
            "IMG_0002 (1).HEIC",
            "IMG_0002.HEIC",
            "IMG_0003.HEIC"
        ]
    );
    // Same name and size in the target folder counts as present without a download.
    assert_eq!(
        *phone.downloaded_names.lock().unwrap(),
        vec!["IMG_0001.HEIC", "IMG_0002.HEIC"]
    );
    assert_eq!(fs::read(month.join("IMG_0003.HEIC")).unwrap(), b"same size");
    assert_eq!((outcome.placed.len(), outcome.already_in_library), (1, 2));
    assert_eq!(outcome.placed[0].record.path, "2024/03/IMG_0001 (1).HEIC");
    assert_eq!(outcome.placed[0].record.name, "IMG_0001.HEIC");
}

#[test]
fn live_photo_halves_stay_in_one_folder_with_one_stem() {
    let library = tempfile::tempdir().unwrap();
    let month = library.path().join("2024/03");
    fs::create_dir_all(&month).unwrap();
    fs::write(month.join("IMG_0007.MOV"), b"unrelated clip").unwrap();
    let mut phone = FakePhone::default();
    phone
        .add(ROLL, "IMG_0007.MOV", "2024-04-01T00:00:01", b"live video")
        .add(ROLL, "IMG_0008.HEIC", "2024-04-02T09:00:00", b"another day")
        .add(ROLL, "IMG_0007.HEIC", "2024-03-31T23:59:59", b"live photo");

    let outcome = import(&phone, &MemoryLibraryIndex::new(), library.path());

    // The video follows the photo's month, and both take the suffix the taken name forces.
    assert_eq!(
        names_in(&month),
        vec!["IMG_0007 (1).HEIC", "IMG_0007 (1).MOV", "IMG_0007.MOV"]
    );
    assert_eq!(fs::read(month.join("IMG_0007 (1).MOV")).unwrap(), b"live video");
    assert_eq!(fs::read(month.join("IMG_0007.MOV")).unwrap(), b"unrelated clip");
    assert_modified_at(&month.join("IMG_0007 (1).MOV"), "2024-03-31T23:59:59");
    assert_eq!(names_in(&library.path().join("2024/04")), vec!["IMG_0008.HEIC"]);
    assert_eq!(outcome.placed.len(), 3);
}

#[test]
fn exif_date_wins_over_the_device_date() {
    let library = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    phone.add(
        ROLL,
        "IMG_0001.JPG",
        "2024-03-05T10:00:00",
        &jpeg_with_exif_date("2019:07:04 08:09:10"),
    );

    let outcome = import(&phone, &MemoryLibraryIndex::new(), library.path());

    let placed = library.path().join("2019/07/IMG_0001.JPG");
    assert!(placed.is_file());
    assert_modified_at(&placed, "2019-07-04T08:09:10");
    assert_eq!(
        outcome.placed[0].record.taken_at.as_deref(),
        Some("2019-07-04T08:09:10")
    );
    assert_eq!(
        outcome.placed[0].record.device_created,
        Some(unix("2024-03-05T10:00:00"))
    );
}

#[test]
fn a_cancelled_import_resumes_where_it_stopped() {
    let library = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    for number in 1..=4 {
        phone.add(
            ROLL,
            &format!("IMG_000{number}.HEIC"),
            "2024-03-05T10:00:00",
            format!("photo {number}").as_bytes(),
        );
    }
    phone.cancel_after = Some(2);
    let index = MemoryLibraryIndex::new();

    let cancel = AtomicBool::new(false);
    let first = Importer::new(&phone, &index)
        .run(DEVICE_ID, library.path(), &cancel, &mut |_| {})
        .unwrap();
    assert!(first.cancelled);
    assert_eq!(first.placed.len(), 2);
    assert_eq!(
        names_in(&library.path().join("2024/03")),
        vec!["IMG_0001.HEIC", "IMG_0002.HEIC"]
    );

    phone.cancel_after = None;
    let second = import(&phone, &index, library.path());
    assert!(!second.cancelled);
    assert_eq!((second.placed.len(), second.already_in_library), (2, 2));
    assert_eq!(phone.download_count(), 4);
    assert_eq!(names_in(&library.path().join("2024/03")).len(), 4);

    let history = list_imports(library.path()).unwrap();
    assert_eq!(
        history.iter().map(|record| record.file_count).collect::<Vec<_>>(),
        vec![2, 2]
    );
    assert!(history[0].id > history[1].id);
}

#[test]
fn a_crashed_run_leaves_nothing_in_the_way() {
    let library = tempfile::tempdir().unwrap();
    let stale = library.path().join(WORK_FOLDER).join("1700000000000");
    fs::create_dir_all(&stale).unwrap();
    fs::write(stale.join("IMG_0001.HEIC"), b"half a downlo").unwrap();
    let mut phone = FakePhone::default();
    phone.add(
        ROLL,
        "IMG_0001.HEIC",
        "2024-03-05T10:00:00",
        b"half a download, now whole",
    );

    let outcome = import(&phone, &MemoryLibraryIndex::new(), library.path());

    assert_eq!(outcome.placed.len(), 1);
    assert!(!stale.exists());
    assert_eq!(
        fs::read(library.path().join("2024/03/IMG_0001.HEIC")).unwrap(),
        b"half a download, now whole"
    );
}

#[test]
fn a_failing_file_does_not_stop_the_others() {
    let library = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    phone
        .add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"broken on the device")
        .add(ROLL, "IMG_0002.HEIC", "2024-03-05T10:00:01", b"arrives truncated")
        .add(ROLL, "IMG_0003.HEIC", "2024-03-05T10:00:02", b"fine");
    phone.broken.insert("IMG_0001.HEIC".to_string());
    phone.truncated.insert("IMG_0002.HEIC".to_string());

    let mut last = ImportStatus::default();
    let outcome = Importer::new(&phone, &MemoryLibraryIndex::new())
        .run(DEVICE_ID, library.path(), &AtomicBool::new(false), &mut |status| {
            last = status.clone();
        })
        .unwrap();

    assert_eq!(names_in(&library.path().join("2024/03")), vec!["IMG_0003.HEIC"]);
    assert_eq!(outcome.errors.len(), 2);
    let kinds: Vec<(FailureKind, Option<&str>)> = outcome
        .errors
        .iter()
        .map(|failure| (failure.kind, failure.file.as_deref()))
        .collect();
    assert_eq!(
        kinds,
        [
            (FailureKind::Download, Some("IMG_0001.HEIC")),
            (FailureKind::SizeMismatch, Some("IMG_0002.HEIC"))
        ]
    );
    assert!(outcome.errors[0].to_string().starts_with("IMG_0001.HEIC: "));
    assert!(
        outcome.errors[1].to_string().contains("17 bytes"),
        "{}",
        outcome.errors[1]
    );
    assert_eq!((last.done, last.total, last.errors.len()), (3, 3, 2));
    assert_eq!(
        imported_files(library.path(), outcome.import_id.unwrap())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn import_is_refused_when_space_is_short() {
    let library = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    phone.add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"photo");
    let index = MemoryLibraryIndex::new();
    let importer = Importer::new(&phone, &index).with_free_space_probe(|_| Ok(1_000_000));

    let plan = importer
        .plan(DEVICE_ID, library.path(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(plan.summary.free_bytes, 1_000_000);
    assert!(!plan.has_enough_space());

    let error = importer
        .run(DEVICE_ID, library.path(), &AtomicBool::new(false), &mut |_| {})
        .unwrap_err();
    assert!(matches!(
        error,
        PhoneError::InsufficientSpace { free: 1_000_000, needed, .. } if needed > 1_000_000
    ));
    assert_eq!(phone.download_count(), 0);
    assert_eq!(names_in(library.path()), Vec::<String>::new());
}

#[test]
fn an_import_can_be_undone_and_done_again() {
    let library = tempfile::tempdir().unwrap();
    let trash = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    phone.add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"one").add(
        ROLL,
        "IMG_0002.MOV",
        "2024-03-05T10:00:01",
        b"second",
    );
    let index = MemoryLibraryIndex::new();
    let import_id = import(&phone, &index, library.path()).import_id.unwrap();

    let history = list_imports(library.path()).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(
        (history[0].id, history[0].file_count, history[0].bytes),
        (import_id, 2, 9)
    );
    assert_eq!(
        (history[0].device_name.as_str(), history[0].undone),
        ("Test iPhone", false)
    );
    let journaled = imported_files(library.path(), import_id).unwrap();
    assert_eq!(
        journaled.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(),
        vec!["2024/03/IMG_0001.HEIC", "2024/03/IMG_0002.MOV"]
    );

    let mut move_to_trash =
        |path: &Path| -> io::Result<()> { fs::rename(path, trash.path().join(path.file_name().unwrap())) };
    let report = undo_import(library.path(), import_id, &mut move_to_trash).unwrap();
    assert_eq!((report.moved, report.errors.len()), (2, 0));
    assert_eq!(names_in(trash.path()), vec!["IMG_0001.HEIC", "IMG_0002.MOV"]);
    assert_eq!(names_in(&library.path().join("2024/03")), Vec::<String>::new());
    assert!(list_imports(library.path()).unwrap()[0].undone);

    let again = import(&phone, &index, library.path());
    assert_eq!(again.placed.len(), 2);
    assert_eq!(list_imports(library.path()).unwrap().len(), 2);
}

#[test]
fn a_locked_phone_is_refused_before_anything_happens() {
    let library = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    phone.add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"photo");
    phone.locked = true;
    let index = MemoryLibraryIndex::new();
    let importer = Importer::new(&phone, &index);

    let mut statuses = Vec::new();
    let error = importer
        .run(DEVICE_ID, library.path(), &AtomicBool::new(false), &mut |status| {
            statuses.push(status.clone());
        })
        .unwrap_err();
    assert!(matches!(error, PhoneError::Locked));
    assert!(matches!(
        importer.run("someone-else", library.path(), &AtomicBool::new(false), &mut |_| {}),
        Err(PhoneError::DeviceNotFound(_))
    ));
    assert_eq!(
        statuses.last().map(|status| (status.running, status.stage)),
        Some((false, ImportStage::Idle))
    );
}

#[test]
fn sidecars_are_optional_and_the_limit_keeps_groups_whole() {
    let mut phone = FakePhone::default();
    phone
        .add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"photo")
        .add(ROLL, "IMG_0001.MOV", "2024-03-05T10:00:00", b"video")
        .add(ROLL, "IMG_0001.AAE", "2024-03-06T10:00:00", b"edits")
        .add(ROLL, "IMG_0002.HEIC", "2024-03-07T10:00:00", b"later");
    let index = MemoryLibraryIndex::new();

    let limited = tempfile::tempdir().unwrap();
    let outcome = Importer::new(&phone, &index)
        .with_options(ImportOptions {
            limit: Some(1),
            ..ImportOptions::default()
        })
        .run(DEVICE_ID, limited.path(), &AtomicBool::new(false), &mut |_| {})
        .unwrap();
    assert_eq!(outcome.placed.len(), 2);
    assert_eq!(
        names_in(&limited.path().join("2024/03")),
        vec!["IMG_0001.HEIC", "IMG_0001.MOV"]
    );

    let with_sidecars = tempfile::tempdir().unwrap();
    Importer::new(&phone, &index)
        .with_options(ImportOptions {
            include_sidecars: true,
            ..ImportOptions::default()
        })
        .run(DEVICE_ID, with_sidecars.path(), &AtomicBool::new(false), &mut |_| {})
        .unwrap();
    assert_eq!(
        names_in(&with_sidecars.path().join("2024/03")),
        vec!["IMG_0001.AAE", "IMG_0001.HEIC", "IMG_0001.MOV", "IMG_0002.HEIC"]
    );
}

#[test]
fn staging_downloads_elsewhere_and_copies_verified() {
    let library = tempfile::tempdir().unwrap();
    let staging = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    phone.add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"staged photo");

    let outcome = Importer::new(&phone, &MemoryLibraryIndex::new())
        .with_options(ImportOptions {
            staging_dir: Some(staging.path().to_path_buf()),
            ..ImportOptions::default()
        })
        .run(DEVICE_ID, library.path(), &AtomicBool::new(false), &mut |_| {})
        .unwrap();

    assert_eq!(outcome.placed.len(), 1);
    assert_eq!(
        fs::read(library.path().join("2024/03/IMG_0001.HEIC")).unwrap(),
        b"staged photo"
    );
    assert_modified_at(&library.path().join("2024/03/IMG_0001.HEIC"), "2024-03-05T10:00:00");
    assert_eq!(names_in(staging.path()), Vec::<String>::new());
}

#[test]
fn status_follows_the_run_from_listing_to_idle() {
    let library = tempfile::tempdir().unwrap();
    let mut phone = FakePhone::default();
    phone.add(ROLL, "IMG_0001.HEIC", "2024-03-05T10:00:00", b"12345").add(
        ROLL,
        "IMG_0002.HEIC",
        "2024-03-05T10:00:01",
        b"1234567",
    );

    let mut statuses: Vec<ImportStatus> = Vec::new();
    let outcome = Importer::new(&phone, &MemoryLibraryIndex::new())
        .run(DEVICE_ID, library.path(), &AtomicBool::new(false), &mut |status| {
            statuses.push(status.clone());
        })
        .unwrap();

    let first = statuses.first().unwrap();
    assert_eq!(
        (first.running, first.stage, first.total),
        (true, ImportStage::Listing, 0)
    );
    let stages: Vec<ImportStage> = statuses.iter().map(|status| status.stage).collect();
    assert!(stages.contains(&ImportStage::Copying) && stages.contains(&ImportStage::Verifying));
    assert!(statuses.windows(2).all(|pair| pair[0].done_bytes <= pair[1].done_bytes));
    let last = statuses.last().unwrap();
    assert_eq!((last.running, last.stage), (false, ImportStage::Idle));
    assert_eq!(
        (last.done, last.total, last.done_bytes, last.total_bytes),
        (2, 2, 12, 12)
    );
    assert_eq!(last.last_import_id, outcome.import_id);
    assert!(last.last_import_id.is_some());
}
