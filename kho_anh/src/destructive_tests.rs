//! The paths that move or delete the user's files, under conditions that should never cost a file: roots that
//! alias each other, a drive that is gone, a journal someone edited or a crash left half done, a file that
//! changed after it was judged.

use std::{fs, path::Path, sync::Arc};

use czkawka_core::tools::photo_organizer::apply::JOURNAL_FOLDER;
use kho_anh_ml::Backend;

use crate::{
    backup::paths::check_restore_target,
    cleanup::types::{CleanupTool, OrganizeLayout, OrganizeOptions},
    db::NewGroup,
    library::Library,
    ml::MlEngine,
    scan::tests::{TestLibrary, jpeg_with_exif},
};

fn open_library(test: &TestLibrary) -> Arc<Library> {
    let ml = MlEngine::new(test.dir.path().join("no-models"), Backend::Cpu);
    Arc::new(Library::open_with(&test.dir.path().join("data"), &test.dir.path().join("cache"), ml).unwrap())
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_string()
}

/// The same files reachable through two roots would be listed as duplicates of themselves.
#[test]
fn roots_that_contain_or_alias_each_other_are_refused() {
    let test = TestLibrary::new();
    let library = open_library(&test);
    let inner = test.root.join("2024");
    fs::create_dir_all(&inner).unwrap();
    let alias = test.dir.path().join("alias");
    std::os::unix::fs::symlink(&test.root, &alias).unwrap();
    let other = test.dir.path().join("other");
    fs::create_dir_all(&other).unwrap();

    for clash in [&inner, &alias, &alias.join("2024")] {
        let error = library.set_roots(&[text(&test.root), text(clash)]).unwrap_err();
        assert!(error.to_string().contains("trùng hoặc nằm trong nhau"), "{error}");
    }
    #[cfg(target_os = "macos")]
    {
        let shouted = test.dir.path().join("PHOTOS");
        library.set_roots(&[text(&test.root), text(&shouted)]).unwrap_err();
    }
    assert_eq!(
        library.db.roots().unwrap(),
        [text(&test.root)],
        "a refused change changes nothing"
    );
    library.set_roots(&[text(&test.root), text(&other)]).unwrap();
    // An unplugged root is judged by its name.
    library
        .set_roots(&[
            "/Volumes/Gone/photos".to_string(),
            "/Volumes/Gone/photos/2024".to_string(),
        ])
        .unwrap_err();
}

#[test]
fn a_restore_never_targets_the_library_under_another_spelling() {
    let test = TestLibrary::new();
    let roots = [text(&test.root)];
    let alias = test.dir.path().join("alias");
    std::os::unix::fs::symlink(&test.root, &alias).unwrap();
    let mut inside = vec![
        test.root.join("restore"),
        alias.join("restore"),
        test.dir.path().to_path_buf(),
        test.root.join("a/../../photos/restore"),
    ];
    if cfg!(target_os = "macos") {
        inside.push(test.dir.path().join("PHOTOS/restore"));
    }
    for target in inside {
        assert!(check_restore_target(&text(&target), &roots).is_err(), "{target:?}");
    }
    check_restore_target(&text(&test.dir.path().join("restore")), &roots).unwrap();
}

#[test]
fn emptying_the_trash_names_the_file_in_vietnamese_and_keeps_its_row() {
    let test = TestLibrary::new();
    let path = test.copy_fixture("images/normal.jpg", "2024/a.jpg");
    test.scan();
    let library = open_library(&test);
    let id = test.id_of("2024/a.jpg");
    library.db.trash_assets(&[id]).unwrap();
    // The drive is unplugged between "move to trash" and "empty trash".
    let unplugged = test.dir.path().join("unplugged");
    fs::rename(&test.root, &unplugged).unwrap();
    let result = library.empty_trash(None).unwrap();
    assert_eq!(result.moved, 0);
    assert_eq!(result.errors, ["a.jpg: không tìm thấy tệp (ổ đĩa chưa được cắm?)"]);
    library.db.asset_file(id).unwrap();
    assert!(unplugged.join("2024/a.jpg").is_file());
    drop(path);
}

/// One of two duplicates is edited after the duplicate search. It leaves the group, so deleting "the extra
/// copy" can no longer leave only the edited file behind.
#[test]
fn a_file_changed_after_the_duplicate_search_leaves_its_group() {
    let test = TestLibrary::new();
    let first = test.copy_fixture("images/normal.jpg", "a.jpg");
    test.copy_fixture("images/normal.jpg", "copy/a.jpg");
    test.scan();
    let library = open_library(&test);
    let (a, b) = (test.id_of("a.jpg"), test.id_of("copy/a.jpg"));
    let group = NewGroup {
        size: 10,
        members: vec![(a, 0), (b, 0)],
    };
    library
        .db
        .replace_cleanup_groups(CleanupTool::Duplicates, &[group])
        .unwrap();
    assert_eq!(library.db.cleanup_group_totals(CleanupTool::Duplicates).unwrap().0, 1);
    let error = library.cleanup_trash(CleanupTool::Duplicates, &[a, b]).unwrap_err();
    assert!(error.to_string().contains("Không xoá"), "{error}");

    fs::write(&first, jpeg_with_exif()).unwrap();
    test.scan();
    assert_eq!(test.id_of("a.jpg"), a);
    assert_eq!(library.db.cleanup_group_totals(CleanupTool::Duplicates).unwrap().0, 0);
    assert!(
        library
            .db
            .cleanup_groups(CleanupTool::Duplicates, true)
            .unwrap()
            .iter()
            .all(|g| g.members.len() < 2)
    );
}

fn organized(test: &TestLibrary) -> (Arc<Library>, i64, i64) {
    test.write("inbox/IMG_20210704_090807.jpg", &jpeg_with_exif());
    test.write(
        "inbox/IMG_20220101_000000.jpg",
        &[jpeg_with_exif(), b"2".to_vec()].concat(),
    );
    test.scan();
    let library = open_library(test);
    let options = OrganizeOptions {
        layout: OrganizeLayout::YearMonth,
        root: None,
        undated_folder: "Chưa rõ ngày".to_string(),
        include_videos: true,
    };
    let planned = library.organize_plan(&options).unwrap();
    assert_eq!(planned.to_move, 2);
    library.organize_apply().unwrap();
    let started = std::time::Instant::now();
    while library.cleanup_status().unwrap().running {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "organize did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let run = library.organize_history().unwrap()[0].id;
    (library, run, test.id_of("2021/07/IMG_20210704_090807.jpg"))
}

/// An undo that died half way is finished by the next one, and the index follows every file.
#[test]
fn an_interrupted_organize_undo_is_finished_by_the_next_one() {
    let test = TestLibrary::new();
    let (library, run, first) = organized(&test);
    // What the dead undo managed: one file back in place, its row not yet updated.
    fs::rename(
        test.root.join("2021/07/IMG_20210704_090807.jpg"),
        test.root.join("inbox/IMG_20210704_090807.jpg"),
    )
    .unwrap();

    let undone = library.organize_undo(run).unwrap();
    assert_eq!((undone.moved, undone.errors), (2, Vec::new()));
    assert_eq!(test.id_of("inbox/IMG_20210704_090807.jpg"), first);
    assert!(test.root.join("inbox/IMG_20220101_000000.jpg").is_file());
    assert!(library.organize_history().unwrap()[0].undone);
    let summary = test.scan();
    assert_eq!((summary.added_or_changed, summary.removed), (0, 0));
}

/// The journal lives on the drive as a plain file. One that names a file outside the library is not carried
/// out at all.
#[test]
fn an_organize_journal_that_names_files_outside_the_library_is_refused() {
    let test = TestLibrary::new();
    let (library, run, _) = organized(&test);
    let private = test.dir.path().join("tax.pdf");
    fs::write(&private, b"private").unwrap();
    let journal = test.root.join(JOURNAL_FOLDER).join(format!("journal-{run:013}.jsonl"));
    let forged = serde_json::json!({ "mode": "Move", "source": test.root.join("stolen.pdf"), "target": private });
    let lines = fs::read_to_string(&journal).unwrap();
    fs::write(&journal, format!("{lines}{forged}\n")).unwrap();

    let error = library.organize_undo(run).unwrap_err();
    assert!(error.to_string().contains("đã bị sửa"), "{error}");
    assert!(private.is_file() && !test.root.join("stolen.pdf").exists());
    assert!(
        test.root.join("2021/07/IMG_20210704_090807.jpg").is_file(),
        "nothing was moved back"
    );
    assert!(!library.cleanup_status().unwrap().running);
}
