use std::path::PathBuf;

use super::*;
use crate::error::ErrorKind;
use crate::manifest::{Manifest, ManifestFile, ManifestObject};

fn source(path: &str, size: u64, mtime_ns: i64) -> SourceFile {
    SourceFile {
        absolute_path: PathBuf::from("/library").join(path),
        relative_path: path.to_owned(),
        size,
        mtime_ns,
    }
}

fn object_id(seed: u8) -> ObjectId {
    ObjectId::parse(&format!("{seed:02x}").repeat(32)).unwrap()
}

fn in_flight(seed: u8) -> ObjectRecord {
    ObjectRecord {
        object_id: object_id(seed),
        blake3: format!("blake-{seed}"),
        plain_size: 100,
        cipher_size: 300,
        cipher_md5: format!("md5-{seed}"),
        drive_file_id: None,
        upload: Some(UploadSession {
            session_uri: format!("https://upload/session-{seed}"),
            offset: 0,
            temp_name: format!("{seed}.tmp"),
        }),
    }
}

#[test]
fn file_walks_pending_uploading_uploaded() {
    let state = StateStore::open_in_memory().unwrap();
    let run = state.begin_run().unwrap();
    let files = [source("a.jpg", 100, 1)];
    assert_eq!(state.plan_run(&files, run).unwrap(), vec![Plan::Work { resume: None }]);
    assert_eq!(state.file("a.jpg").unwrap().unwrap().state, FileState::Pending);
    assert_eq!(state.file("missing.jpg").unwrap(), None);

    state.begin_upload("a.jpg", &in_flight(1)).unwrap();
    state.set_upload_offset(&object_id(1), 256).unwrap();
    let record = state.file("a.jpg").unwrap().unwrap();
    assert_eq!(
        record.state,
        FileState::Uploading {
            session_uri: "https://upload/session-1".to_owned(),
            offset: 256
        }
    );
    assert_eq!(record.object_id, Some(object_id(1)));
    assert_eq!(state.live_temp_names().unwrap(), vec!["1.tmp".to_owned()]);

    // A restart resumes the same object instead of encrypting again.
    let run = state.begin_run().unwrap();
    assert_eq!(
        state.plan_run(&files, run).unwrap(),
        vec![Plan::Work {
            resume: Some(object_id(1))
        }]
    );

    state.finish_upload(&object_id(1), "drive-1").unwrap();
    assert_eq!(state.file("a.jpg").unwrap().unwrap().state, FileState::Uploaded);
    let object = state.object(&object_id(1)).unwrap().unwrap();
    assert_eq!(object.drive_file_id.as_deref(), Some("drive-1"));
    assert_eq!(object.upload, None);
    assert!(state.live_temp_names().unwrap().is_empty());

    let run = state.begin_run().unwrap();
    assert_eq!(state.plan_run(&files, run).unwrap(), vec![Plan::Skip]);
}

#[test]
fn changed_size_or_mtime_goes_back_to_pending() {
    let state = StateStore::open_in_memory().unwrap();
    state.plan_run(&[source("a.jpg", 100, 1)], 1).unwrap();
    state.begin_upload("a.jpg", &in_flight(1)).unwrap();
    state.finish_upload(&object_id(1), "drive-1").unwrap();

    assert_eq!(
        state.plan_run(&[source("a.jpg", 100, 2)], 2).unwrap(),
        vec![Plan::Work { resume: None }]
    );
    let record = state.file("a.jpg").unwrap().unwrap();
    assert_eq!(
        (record.state, record.object_id, record.mtime_ns),
        (FileState::Pending, None, 2)
    );
    assert_eq!(
        state.plan_run(&[source("a.jpg", 101, 2)], 3).unwrap(),
        vec![Plan::Work { resume: None }]
    );

    // The replaced content stays on Drive and is tracked as unreferenced, never deleted here.
    let unreferenced = state.unreferenced_objects().unwrap();
    assert_eq!(unreferenced.len(), 1);
    assert_eq!(unreferenced[0].drive_file_id, "drive-1");
    assert!(state.manifest_files().unwrap().is_empty());
}

#[test]
fn failed_files_are_retried_on_the_next_run() {
    let state = StateStore::open_in_memory().unwrap();
    let files = [source("a.jpg", 100, 1)];
    state.plan_run(&files, 1).unwrap();
    state
        .mark_file_failed("a.jpg", &BackupError::Protocol("disk on fire".to_owned()))
        .unwrap();
    assert_eq!(
        state.file("a.jpg").unwrap().unwrap().state,
        FileState::Failed("unexpected response from Google Drive: disk on fire".to_owned())
    );
    let failures = state.failures().unwrap();
    assert_eq!(failures.len(), 1);
    assert_eq!(
        (failures[0].path.as_str(), failures[0].kind),
        ("a.jpg", ErrorKind::Protocol)
    );
    assert_eq!(state.counts().unwrap().failed, 1);

    assert_eq!(state.plan_run(&files, 2).unwrap(), vec![Plan::Work { resume: None }]);
    assert_eq!(state.file("a.jpg").unwrap().unwrap().state, FileState::Pending);
}

#[test]
fn abandoned_upload_returns_files_to_pending() {
    let state = StateStore::open_in_memory().unwrap();
    state.plan_run(&[source("a.jpg", 100, 1)], 1).unwrap();
    state.begin_upload("a.jpg", &in_flight(1)).unwrap();
    state.abandon_upload(&object_id(1)).unwrap();
    assert_eq!(state.object(&object_id(1)).unwrap(), None);
    let record = state.file("a.jpg").unwrap().unwrap();
    assert_eq!((record.state, record.object_id), (FileState::Pending, None));

    // An uploaded object cannot be abandoned.
    state.begin_upload("a.jpg", &in_flight(1)).unwrap();
    state.finish_upload(&object_id(1), "drive-1").unwrap();
    state.abandon_upload(&object_id(1)).unwrap();
    assert_eq!(state.file("a.jpg").unwrap().unwrap().state, FileState::Uploaded);
}

#[test]
fn identical_content_shares_one_object() {
    let state = StateStore::open_in_memory().unwrap();
    state
        .plan_run(&[source("a.jpg", 100, 1), source("copy/a.jpg", 100, 5)], 1)
        .unwrap();
    state.begin_upload("a.jpg", &in_flight(1)).unwrap();
    state.finish_upload(&object_id(1), "drive-1").unwrap();
    state.mark_file_uploaded("copy/a.jpg", &object_id(1)).unwrap();

    let files = state.manifest_files().unwrap();
    assert_eq!(
        files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(),
        ["a.jpg", "copy/a.jpg"]
    );
    assert!(files.iter().all(|file| file.object.drive_file_id == "drive-1"));
    assert!(state.unreferenced_objects().unwrap().is_empty());
    let counts = state.counts().unwrap();
    assert_eq!(
        (
            counts.uploaded,
            counts.uploaded_bytes,
            counts.total_bytes,
            counts.total()
        ),
        (2, 200, 200, 2)
    );
}

#[test]
fn counts_and_statuses_by_state() {
    let state = StateStore::open_in_memory().unwrap();
    state
        .plan_run(
            &[
                source("a", 1, 1),
                source("b", 2, 1),
                source("c", 4, 1),
                source("d", 8, 1),
            ],
            1,
        )
        .unwrap();
    state.begin_upload("b", &in_flight(2)).unwrap();
    state.begin_upload("c", &in_flight(3)).unwrap();
    state.finish_upload(&object_id(3), "drive-3").unwrap();
    state.mark_file_failed("d", &BackupError::SessionExpired).unwrap();
    assert_eq!(
        state.counts().unwrap(),
        StateCounts {
            pending: 1,
            uploading: 1,
            uploaded: 1,
            failed: 1,
            uploaded_bytes: 4,
            total_bytes: 15
        }
    );
    assert_eq!(
        state.file_statuses().unwrap(),
        vec![
            ("a".to_owned(), FileStatus::Pending),
            ("b".to_owned(), FileStatus::Uploading),
            ("c".to_owned(), FileStatus::Uploaded),
            ("d".to_owned(), FileStatus::Failed),
        ]
    );
}

#[test]
fn files_missing_from_a_run_are_reported_not_removed() {
    let state = StateStore::open_in_memory().unwrap();
    state
        .plan_run(&[source("keep.jpg", 1, 1), source("gone.jpg", 2, 1)], 1)
        .unwrap();
    for (path, seed) in [("keep.jpg", 1), ("gone.jpg", 2)] {
        state.begin_upload(path, &in_flight(seed)).unwrap();
        state.finish_upload(&object_id(seed), &format!("drive-{seed}")).unwrap();
    }
    state.plan_run(&[source("keep.jpg", 1, 1)], 2).unwrap();
    let missing = state.files_not_seen_in(2).unwrap();
    assert_eq!(missing.len(), 1);
    assert_eq!(
        (missing[0].relative_path.as_str(), missing[0].object_id.clone()),
        ("gone.jpg", Some(object_id(2)))
    );
    assert_eq!(
        state.manifest_files().unwrap().len(),
        2,
        "append-only: still in the manifest"
    );

    state.remove_objects(&[object_id(2)]).unwrap();
    assert_eq!(state.file("gone.jpg").unwrap(), None);
    assert_eq!(state.manifest_files().unwrap().len(), 1);
}

#[test]
fn unfinished_work_for_vanished_files_is_forgotten() {
    let state = StateStore::open_in_memory().unwrap();
    state
        .plan_run(
            &[
                source("done.jpg", 1, 1),
                source("half.mov", 2, 1),
                source("failed.jpg", 3, 1),
                source("kept.mov", 4, 1),
            ],
            1,
        )
        .unwrap();
    state.begin_upload("done.jpg", &in_flight(1)).unwrap();
    state.finish_upload(&object_id(1), "drive-1").unwrap();
    state.begin_upload("half.mov", &in_flight(2)).unwrap();
    state
        .mark_file_failed("failed.jpg", &BackupError::SessionExpired)
        .unwrap();
    state.begin_upload("kept.mov", &in_flight(4)).unwrap();

    state.plan_run(&[source("kept.mov", 4, 1)], 2).unwrap();
    state.drop_unfinished_not_seen_in(2).unwrap();
    assert_eq!(state.file("half.mov").unwrap(), None);
    assert_eq!(state.file("failed.jpg").unwrap(), None);
    assert_eq!(state.object(&object_id(2)).unwrap(), None);
    assert_eq!(state.live_temp_names().unwrap(), vec!["4.tmp".to_owned()]);
    assert_eq!(
        state.file("done.jpg").unwrap().unwrap().state,
        FileState::Uploaded,
        "uploaded files stay in the backup"
    );
}

#[test]
fn import_manifest_seeds_an_empty_state_without_overriding_local_rows() {
    let remote_object = |seed: u8| ManifestObject {
        object_id: object_id(seed),
        blake3: format!("blake-{seed}"),
        size: 100,
        drive_file_id: format!("drive-{seed}"),
        cipher_size: 300,
        cipher_md5: format!("md5-{seed}"),
    };
    let mut manifest = Manifest::new(9, 0);
    manifest.files.push(ManifestFile {
        path: "a.jpg".to_owned(),
        mtime_ns: 1,
        object: remote_object(1),
    });
    manifest.files.push(ManifestFile {
        path: "b.jpg".to_owned(),
        mtime_ns: 1,
        object: remote_object(2),
    });
    manifest.unreferenced.push(remote_object(3));

    let state = StateStore::open_in_memory().unwrap();
    assert!(state.is_empty().unwrap());
    // Local knowledge: b.jpg changed since the manifest was written.
    state.plan_run(&[source("b.jpg", 555, 2)], 1).unwrap();
    state.import_manifest(&manifest).unwrap();
    assert!(!state.is_empty().unwrap());

    assert_eq!(state.meta("manifest_generation").unwrap().as_deref(), Some("9"));
    assert_eq!(state.file("a.jpg").unwrap().unwrap().state, FileState::Uploaded);
    assert_eq!(state.file("b.jpg").unwrap().unwrap().size, 555);
    assert_eq!(state.file("b.jpg").unwrap().unwrap().state, FileState::Pending);
    assert_eq!(state.unreferenced_objects().unwrap().len(), 2);

    // Unchanged file restored on a new Mac: nothing to do.
    assert_eq!(state.plan_run(&[source("a.jpg", 100, 1)], 2).unwrap(), vec![Plan::Skip]);
    // Importing again is harmless.
    state.import_manifest(&manifest).unwrap();
    assert_eq!(state.manifest_files().unwrap().len(), 1);
}

#[test]
fn state_survives_reopen_and_reset_clears_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/state.sqlite");
    {
        let state = StateStore::open(&path).unwrap();
        state
            .plan_run(&[source("a.jpg", 100, 1)], state.begin_run().unwrap())
            .unwrap();
        state.begin_upload("a.jpg", &in_flight(1)).unwrap();
        state.set_upload_offset(&object_id(1), 4096).unwrap();
        state.set_meta("folder", "abc").unwrap();
    }
    let state = StateStore::open(&path).unwrap();
    assert_eq!(
        state.object(&object_id(1)).unwrap().unwrap().upload.unwrap().offset,
        4096
    );
    assert_eq!(state.meta("folder").unwrap().as_deref(), Some("abc"));
    assert_eq!(state.begin_run().unwrap(), 2);

    state.reset().unwrap();
    assert!(state.is_empty().unwrap());
    assert_eq!(state.file("a.jpg").unwrap(), None);
    assert_eq!(state.meta("folder").unwrap(), None);
}

#[test]
fn renamed_file_keeps_its_upload_and_marks_the_manifest_dirty() {
    let state = StateStore::open_in_memory().unwrap();
    let run = state.begin_run().unwrap();
    let files = [
        source("inbox/a.jpg", 100, 1),
        source("inbox/b.jpg", 100, 2),
        source("2024/b.jpg", 7, 3),
    ];
    state.plan_run(&files, run).unwrap();
    state.begin_upload("inbox/a.jpg", &in_flight(1)).unwrap();
    state.finish_upload(&object_id(1), "drive-1").unwrap();
    state.begin_upload("inbox/b.jpg", &in_flight(2)).unwrap();
    state.set_meta(META_DIRTY, "0").unwrap();

    assert!(!state.rename_file("inbox/unknown.jpg", "2024/x.jpg").unwrap());
    assert_eq!(state.meta(META_DIRTY).unwrap().as_deref(), Some("0"));

    // An upload in flight follows the file without touching the manifest; the pending row in its way goes.
    assert!(state.rename_file("inbox/b.jpg", "2024/b.jpg").unwrap());
    assert_eq!(state.meta(META_DIRTY).unwrap().as_deref(), Some("0"));
    let moved = state.file("2024/b.jpg").unwrap().unwrap();
    assert_eq!(
        (moved.size, moved.mtime_ns, moved.object_id),
        (100, 2, Some(object_id(2)))
    );
    assert!(matches!(moved.state, FileState::Uploading { .. }));

    assert!(state.rename_file("inbox/a.jpg", "2024/a.jpg").unwrap());
    assert_eq!(state.meta(META_DIRTY).unwrap().as_deref(), Some("1"));
    assert_eq!(state.file("inbox/a.jpg").unwrap(), None);
    let paths: Vec<String> = state
        .manifest_files()
        .unwrap()
        .into_iter()
        .map(|file| file.path)
        .collect();
    assert_eq!(paths, ["2024/a.jpg"]);

    // The next run skips it under its new name and resumes the other one.
    let run = state.begin_run().unwrap();
    let files = [source("2024/a.jpg", 100, 1), source("2024/b.jpg", 100, 2)];
    assert_eq!(
        state.plan_run(&files, run).unwrap(),
        vec![
            Plan::Skip,
            Plan::Work {
                resume: Some(object_id(2))
            }
        ]
    );
    assert!(state.files_not_seen_in(run).unwrap().is_empty());

    // Renaming onto an uploaded file replaces it; its object stays on Drive as unreferenced.
    state.finish_upload(&object_id(2), "drive-2").unwrap();
    state.set_meta(META_DIRTY, "0").unwrap();
    assert!(state.rename_file("2024/b.jpg", "2024/a.jpg").unwrap());
    assert_eq!(state.meta(META_DIRTY).unwrap().as_deref(), Some("1"));
    let files = state.manifest_files().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].object.object_id, object_id(2));
    assert_eq!(state.unreferenced_objects().unwrap()[0].object_id, object_id(1));
    assert!(state.rename_file("2024/a.jpg", "2024/a.jpg").unwrap());
}

#[test]
fn failures_carry_their_kind_and_a_version_1_database_is_upgraded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite");
    let old = Connection::open(&path).unwrap();
    old.execute_batch(
        "CREATE TABLE files (rel_path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime_ns INTEGER NOT NULL, \
         object_id TEXT, status INTEGER NOT NULL, error TEXT, last_seen_run INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID; \
         CREATE INDEX files_object ON files (object_id); \
         CREATE TABLE objects (object_id TEXT PRIMARY KEY, blake3 TEXT NOT NULL, plain_size INTEGER NOT NULL, \
         cipher_size INTEGER NOT NULL, cipher_md5 TEXT NOT NULL, drive_file_id TEXT, session_uri TEXT, \
         upload_offset INTEGER NOT NULL DEFAULT 0, temp_name TEXT) WITHOUT ROWID; \
         CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID; \
         INSERT INTO files VALUES ('old.jpg', 5, 1, NULL, 3, 'read \"old.jpg\": gone', 1); \
         INSERT INTO files VALUES ('done.jpg', 5, 1, NULL, 0, NULL, 1); \
         PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(old);

    let state = StateStore::open(&path).unwrap();
    let version: i32 = state
        .lock()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 2);
    // A failure recorded before kinds existed keeps its text and reads as a plain I/O error.
    let failures = state.failures().unwrap();
    assert_eq!(failures.len(), 1);
    assert_eq!(
        (failures[0].path.as_str(), failures[0].kind),
        ("old.jpg", ErrorKind::Io)
    );
    assert!(failures[0].message.contains("gone"));

    let missing = BackupError::io("read \"done.jpg\"")(std::io::Error::from(std::io::ErrorKind::NotFound));
    state.mark_file_failed("done.jpg", &missing).unwrap();
    drop(state);
    let state = StateStore::open(&path).unwrap();
    let failures = state.failures().unwrap();
    assert_eq!(failures[0].path, "done.jpg");
    assert_eq!(failures[0].kind, ErrorKind::FileNotFound);
    assert!(failures[0].message.starts_with("read \"done.jpg\""));
    assert_eq!(
        state.file("done.jpg").unwrap().unwrap().state,
        FileState::Failed(failures[0].message.clone())
    );
}
