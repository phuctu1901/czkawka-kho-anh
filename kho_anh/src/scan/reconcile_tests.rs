use std::{fs, path::PathBuf};

use super::{
    Existing, Found, match_moves, reconcile,
    tests::{TestLibrary, jpeg_with_exif},
};
use crate::model::AssetKind;

fn row(id: i64, size: i64, mtime: i64) -> Existing {
    Existing {
        id,
        size,
        mtime,
        offline: false,
    }
}

fn file(path: &str, size: i64, mtime: i64) -> Found {
    let path_buf = PathBuf::from(path);
    Found {
        path: path.to_string(),
        folder: path_buf.parent().unwrap().to_str().unwrap().to_string(),
        relative_folder: String::new(),
        file_name: path_buf.file_name().unwrap().to_str().unwrap().to_string(),
        stem_key: path_buf.file_stem().unwrap().to_str().unwrap().to_lowercase(),
        ext: "jpg".to_string(),
        size,
        mtime,
        kind: AssetKind::Image,
    }
}

#[test]
fn a_move_is_a_vanished_row_and_a_new_file_with_the_same_size_and_time() {
    let fresh = [
        file("/lib/2024/a.jpg", 10, 1),
        file("/lib/2024/renamed.jpg", 20, 2),
        file("/lib/2024/unrelated.jpg", 30, 9),
    ];
    let fresh: Vec<&Found> = fresh.iter().collect();
    let gone = [
        ("/lib/a.jpg", row(1, 10, 1)),
        ("/lib/b.jpg", row(2, 20, 2)),
        ("/lib/c.jpg", row(3, 30, 3)),
    ];
    assert_eq!(match_moves(&gone, &fresh), [(0, 0), (1, 1)]);
}

/// Burst shots or copies can share size and time: the name decides, and without a matching name nothing is
/// guessed.
#[test]
fn files_with_the_same_size_and_time_are_matched_by_name_or_not_at_all() {
    let fresh = [file("/lib/new/b.jpg", 10, 1), file("/lib/new/a.jpg", 10, 1)];
    let fresh: Vec<&Found> = fresh.iter().collect();
    let gone = [("/lib/a.jpg", row(1, 10, 1)), ("/lib/b.jpg", row(2, 10, 1))];
    assert_eq!(match_moves(&gone, &fresh), [(0, 1), (1, 0)]);

    let renamed = [file("/lib/x.jpg", 10, 1), file("/lib/y.jpg", 10, 1)];
    let renamed: Vec<&Found> = renamed.iter().collect();
    assert_eq!(match_moves(&gone, &renamed), []);
    // One row, two possible targets.
    assert_eq!(match_moves(&gone[..1], &renamed), []);
    // Empty files all look alike.
    let empty = [file("/lib/new.jpg", 0, 1)];
    let empty: Vec<&Found> = empty.iter().collect();
    assert_eq!(match_moves(&[("/lib/old.jpg", row(1, 0, 1))], &empty), []);
}

#[test]
fn reported_paths_are_compared_without_walking_the_library() {
    let lib = TestLibrary::new();
    let kept = lib.copy_fixture("images/normal.jpg", "kept.jpg");
    let edited = lib.copy_fixture("images/normal.jpg", "edited.jpg");
    let deleted = lib.copy_fixture("images/normal2.jpg", "deleted.jpg");
    let moved = lib.write("moved.jpg", &jpeg_with_exif());
    lib.scan();
    let (edited_id, deleted_id, moved_id) = (
        lib.id_of("edited.jpg"),
        lib.id_of("deleted.jpg"),
        lib.id_of("moved.jpg"),
    );
    lib.db.set_favorite(&[moved_id], true).unwrap();

    fs::write(&edited, jpeg_with_exif()).unwrap();
    fs::remove_file(&deleted).unwrap();
    let moved_to = lib.root.join("album/moved-here.jpg");
    fs::create_dir_all(moved_to.parent().unwrap()).unwrap();
    fs::rename(&moved, &moved_to).unwrap();
    let added = lib.write("added.jpg", &[jpeg_with_exif(), b"new".to_vec()].concat());
    // On disk but not reported: left for the next full scan.
    lib.copy_fixture("images/normal2.jpg", "unreported.jpg");
    let hidden = lib.copy_fixture("images/normal2.jpg", ".photo-organizer/hidden.jpg");

    let files = [kept, edited, deleted, moved, moved_to, added, hidden];
    let changes = reconcile(&lib.db, &lib.root, &files, &[], &|_, _, _| {}).unwrap();
    assert_eq!(changes.added, [lib.id_of("added.jpg")]);
    let mut changed = changes.changed.clone();
    changed.sort_unstable();
    assert_eq!(changed, [edited_id, moved_id]);
    assert_eq!(changes.removed, [deleted_id]);
    assert_eq!(changes.moves.len(), 1);
    assert_eq!((changes.unchanged, changes.stored.len()), (1, 2));
    assert_eq!(lib.id_of("album/moved-here.jpg"), moved_id);
    assert!(lib.db.asset_detail(moved_id).unwrap().summary.favorite);
    assert_eq!(lib.count(), 4);

    let again = reconcile(&lib.db, &lib.root, &files, &[], &|_, _, _| {}).unwrap();
    assert!(again.is_empty(), "applying the same paths twice changes nothing");
}

#[test]
fn a_reported_folder_is_compared_as_a_whole() {
    let lib = TestLibrary::new();
    lib.copy_fixture("images/normal.jpg", "trip/a.jpg");
    lib.copy_fixture("images/normal2.jpg", "trip/day2/b.jpg");
    lib.copy_fixture("images/normal.jpg", "other/c.jpg");
    lib.scan();
    let (a, b) = (lib.id_of("trip/a.jpg"), lib.id_of("trip/day2/b.jpg"));
    fs::rename(lib.root.join("trip"), lib.root.join("holiday")).unwrap();
    fs::remove_file(lib.root.join("other/c.jpg")).unwrap();

    let dirs = [
        lib.root.join("trip"),
        lib.root.join("holiday"),
        lib.root.join("holiday/day2"),
    ];
    let changes = reconcile(&lib.db, &lib.root, &[], &dirs, &|_, _, _| {}).unwrap();
    assert_eq!(
        (changes.added.len(), changes.removed.len(), changes.moves.len()),
        (0, 0, 2)
    );
    assert_eq!((lib.id_of("holiday/a.jpg"), lib.id_of("holiday/day2/b.jpg")), (a, b));
    assert_eq!(lib.count(), 3, "a folder that was not reported is not touched");
}

/// A drive unplugged while paths wait in the queue answers "not found" for all of them.
#[test]
fn nothing_is_dropped_when_the_root_cannot_be_reached() {
    let lib = TestLibrary::new();
    let a = lib.copy_fixture("images/normal.jpg", "a.jpg");
    lib.scan();
    fs::rename(&lib.root, lib.dir.path().join("unplugged")).unwrap();
    let changes = reconcile(&lib.db, &lib.root, &[a], std::slice::from_ref(&lib.root), &|_, _, _| {}).unwrap();
    assert!(changes.is_empty());
    assert_eq!(lib.count(), 1);
}

#[test]
fn a_full_scan_keeps_the_row_of_a_file_moved_while_the_app_was_closed() {
    let lib = TestLibrary::new();
    lib.write("a.jpg", &jpeg_with_exif());
    lib.copy_fixture("images/normal2.jpg", "b.jpg");
    lib.scan();
    let id = lib.id_of("a.jpg");
    fs::create_dir_all(lib.root.join("2021")).unwrap();
    fs::rename(lib.root.join("a.jpg"), lib.root.join("2021/a.jpg")).unwrap();
    let summary = lib.scan();
    assert_eq!(
        (summary.added_or_changed, summary.removed, summary.unchanged),
        (0, 0, 2)
    );
    assert_eq!(lib.id_of("2021/a.jpg"), id);
}
