//! The database snapshot stored with the backup comes back as a file next to nothing live, and the remote
//! summary describes what is on Drive.

use std::fs;

use super::{RemoteSummary, backup_and_wait, error_of, setup};

#[test]
fn snapshot_restores_as_a_file_outside_the_app_data_and_the_summary_counts_the_remote() {
    let s = setup();
    let library = &s.library;
    s.test.write("2022/a.mov", b"first clip");
    s.test.write("2022/b.mov", b"the second clip");
    s.test.scan();
    library.backup_set_client("test-client", "test-secret").unwrap();
    let target = s.test.dir.path().join("snapshots");
    assert!(error_of(library.backup_remote_summary()).contains("đăng nhập"));
    library.backup_sign_in().unwrap();
    assert!(error_of(library.restore_library_snapshot(target.to_str().unwrap())).contains("khoá"));
    library.backup_create_key().unwrap();

    // Nothing on Drive yet.
    assert_eq!(library.backup_remote_summary().unwrap(), RemoteSummary::default());
    assert!(error_of(library.restore_library_snapshot(target.to_str().unwrap())).contains("Không tìm thấy"));

    assert_eq!(backup_and_wait(library).uploaded, 2);
    let summary = library.backup_remote_summary().unwrap();
    assert_eq!((summary.files, summary.bytes, summary.manifest_generation), (2, 25, 1));
    let taken = summary.snapshot_at.unwrap();
    assert_eq!(taken.len(), "2026-12-23T06:04:05".len(), "{taken}");

    // Changes after the backup are not in the snapshot, and restoring it changes nothing live.
    let album = library.db.create_album("Sau khi sao lưu", &[]).unwrap();
    let live_db = s.test.dir.path().join("data/library.db");
    let restored = library.restore_library_snapshot(target.to_str().unwrap()).unwrap();
    let name = format!(
        "library-restored-{}.db",
        taken.replace(['-', ':'], "").replace('T', "-")
    );
    assert_eq!(restored, target.join(&name).to_str().unwrap());
    assert_eq!(
        fs::read_dir(&target).unwrap().count(),
        1,
        "no work folder is left behind"
    );
    let snapshot = rusqlite::Connection::open(&restored).unwrap();
    let count = |sql: &str| snapshot.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM assets"), 2);
    assert_eq!(count("SELECT COUNT(*) FROM albums"), 0);
    assert!(count("PRAGMA user_version") >= 4);
    assert_eq!(library.db.list_albums().unwrap().len(), 1);
    assert!(album.id > 0 && live_db.is_file());

    // Again: the identical file is accepted; a different file of that name is kept.
    assert_eq!(
        library.restore_library_snapshot(target.to_str().unwrap()).unwrap(),
        restored
    );
    drop(snapshot);
    fs::write(&restored, b"something else").unwrap();
    assert!(error_of(library.restore_library_snapshot(target.to_str().unwrap())).contains("giữ nguyên"));
    assert_eq!(fs::read(&restored).unwrap(), b"something else");

    // Never into the app data folder (the live database) or the library.
    let data = s.test.dir.path().join("data");
    let root = s.test.root.to_str().unwrap();
    let refused = [
        data.to_str().unwrap().to_string(),
        data.join("restored").to_str().unwrap().to_string(),
        root.to_string(),
        format!("{root}/2022"),
        "relative/folder".to_string(),
        format!("{}/../data", target.display()),
        restored,
    ];
    for folder in &refused {
        let error = error_of(library.restore_library_snapshot(folder));
        assert!(error.contains("hư mục"), "{folder}: {error}");
    }
    assert!(!data.join("restored").exists());
    assert_eq!(
        fs::read_dir(&data)
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("library-restored")
            })
            .count(),
        0
    );
}
