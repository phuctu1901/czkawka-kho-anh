//! Files the app moved inside the library keep their backup under the new path.

use std::fs;

use kho_anh_backup::{FileState, RestoreSelection, SourceFile};

use crate::{Harness, KIB, NEVER, backup_tests::quiet, content, source_file, tree};

fn paths(tree: &[(String, Vec<u8>)]) -> Vec<&str> {
    tree.iter().map(|(path, _)| path.as_str()).collect()
}

fn restored_paths(harness: &Harness, target: &str) -> Vec<String> {
    let target = harness.dir.path().join(target);
    let manifest = harness.restorer().fetch_manifest(&NEVER).unwrap();
    let summary = harness
        .restorer()
        .restore(&manifest, &RestoreSelection::All, &target, &|_| {}, &NEVER)
        .unwrap();
    assert!(summary.failed.is_empty() && summary.conflicts.is_empty());
    paths(&tree(&target)).into_iter().map(str::to_owned).collect()
}

fn move_in_library(harness: &Harness, from: &str, to: &str) -> SourceFile {
    let target = harness.library().join(to);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::rename(harness.library().join(from), &target).unwrap();
    source_file(&harness.library(), to)
}

#[test]
fn renamed_files_upload_only_a_manifest_and_restore_under_the_new_path() {
    let harness = Harness::new();
    let files = vec![
        harness.write("inbox/IMG_1.jpg", &content(71, 90 * KIB)),
        harness.write("inbox/IMG_2.jpg", &content(72, 40 * KIB)),
        harness.write("keep/note.txt", b"stays"),
    ];
    let engine = harness.engine();
    assert_eq!(engine.run(&files, &quiet, &NEVER).unwrap().manifest_generation, Some(1));
    let (objects, bytes) = (harness.fake.objects().len(), harness.fake.upload_bytes_received());

    // The app moves both files and tells the state store.
    let organized = vec![
        move_in_library(&harness, "inbox/IMG_1.jpg", "2024/05/IMG_1.jpg"),
        move_in_library(&harness, "inbox/IMG_2.jpg", "2024/06/IMG_2.jpg"),
        files[2].clone(),
    ];
    assert!(
        engine
            .state()
            .rename_file("inbox/IMG_1.jpg", "2024/05/IMG_1.jpg")
            .unwrap()
    );
    assert!(
        engine
            .state()
            .rename_file("inbox/IMG_2.jpg", "2024/06/IMG_2.jpg")
            .unwrap()
    );

    // Unreadable: a run that wanted the content again would fail the file.
    let moved = harness.library().join("2024/05/IMG_1.jpg");
    let mode = fs::metadata(&moved).unwrap().permissions();
    fs::set_permissions(&moved, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    let summary = engine.run(&organized, &quiet, &NEVER).unwrap();
    fs::set_permissions(&moved, mode).unwrap();
    assert_eq!(
        (summary.uploaded, summary.deduplicated, summary.skipped, summary.failed),
        (0, 0, 3, 0)
    );
    assert_eq!(summary.manifest_generation, Some(2), "only the manifest is uploaded");
    assert_eq!(harness.fake.objects().len(), objects);
    let manifest_bytes = harness.fake.upload_bytes_received() - bytes;
    assert!(manifest_bytes < 4 * KIB as u64, "{manifest_bytes} bytes uploaded");
    assert_eq!(
        restored_paths(&harness, "restored-organized"),
        ["2024/05/IMG_1.jpg", "2024/06/IMG_2.jpg", "keep/note.txt"]
    );

    // Nothing changed: the next run does not even write a manifest.
    assert_eq!(
        engine.run(&organized, &quiet, &NEVER).unwrap().manifest_generation,
        None
    );

    // Undo: the files go back and so do their names in the backup.
    let undone = vec![
        move_in_library(&harness, "2024/05/IMG_1.jpg", "inbox/IMG_1.jpg"),
        move_in_library(&harness, "2024/06/IMG_2.jpg", "inbox/IMG_2.jpg"),
        files[2].clone(),
    ];
    assert!(
        engine
            .state()
            .rename_file("2024/05/IMG_1.jpg", "inbox/IMG_1.jpg")
            .unwrap()
    );
    assert!(
        engine
            .state()
            .rename_file("2024/06/IMG_2.jpg", "inbox/IMG_2.jpg")
            .unwrap()
    );
    let summary = engine.run(&undone, &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.skipped), (0, 3));
    assert_eq!(harness.fake.objects().len(), objects);
    assert_eq!(
        restored_paths(&harness, "restored-undone"),
        ["inbox/IMG_1.jpg", "inbox/IMG_2.jpg", "keep/note.txt"]
    );
    assert_eq!(
        engine.state().file("inbox/IMG_1.jpg").unwrap().unwrap().state,
        FileState::Uploaded
    );
}
