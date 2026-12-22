//! Backup runs that meet network loss, stops, server errors and bad data.

use std::sync::atomic::{AtomicBool, Ordering};

use kho_anh_backup::{BackupError, ErrorKind, FileState, SourceFile};

use crate::{
    Harness, KIB, NEVER,
    backup_tests::{quiet, sample_library},
    content, fast_retry, source_file,
};

#[test]
fn interrupted_upload_resumes_after_restart_without_duplicates() {
    // No retries: the first network loss ends the run, like unplugging the cable and quitting.
    let harness = Harness::with_policy(fast_retry(1), 1024 * KIB as u64);
    let video = harness.write("video.mov", &content(11, 3 * 1024 * KIB));
    let mut options = harness.options();
    options.workers = 1;

    let engine = harness.engine_with(harness.drive.clone(), "state.sqlite", options.clone());
    harness.fake.cut_next_upload_after(700 * KIB as u64);
    let failed = engine.run(std::slice::from_ref(&video), &quiet, &NEVER);
    assert!(matches!(failed, Err(BackupError::Network(_))), "{failed:?}");
    let FileState::Uploading { session_uri, .. } = engine.state().file("video.mov").unwrap().unwrap().state else {
        panic!("the open session must be persisted");
    };
    assert!(harness.fake.objects().is_empty());
    assert_eq!(harness.cache_files().len(), 1, "the ciphertext is kept for the resume");
    let sessions_before = harness.fake.count("POST", "/upload/");
    drop(engine);

    // New process: same state database and cache directory.
    let engine = harness.engine_with(
        harness.new_client(fast_retry(6), 1024 * KIB as u64),
        "state.sqlite",
        options,
    );
    let summary = engine.run(std::slice::from_ref(&video), &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.failed), (1, 0));
    let objects = harness.fake.objects();
    assert_eq!(objects.len(), 1, "no duplicate object");
    // Only the manifest opened a new session; the video continued in its old one.
    assert_eq!(harness.fake.count("POST", "/upload/"), sessions_before + 1);
    let cipher_size = objects[0].data.len() as u64;
    let manifest_size = harness.fake.files_in("manifests")[0].data.len() as u64;
    // 700 KiB were sent before the cut, of which Drive kept 512 KiB.
    assert_eq!(
        harness.fake.upload_bytes_received(),
        cipher_size + 188 * KIB as u64 + manifest_size
    );
    assert_eq!(
        engine.state().file("video.mov").unwrap().unwrap().state,
        FileState::Uploaded
    );
    assert!(session_uri.contains("upload_id="));
    assert!(harness.cache_files().is_empty());
}

#[test]
fn stop_flag_ends_the_run_and_the_next_run_continues() {
    let harness = Harness::new();
    let files = vec![
        harness.write("big.mov", &content(12, 2 * 1024 * KIB)),
        harness.write("small.jpg", &content(13, 10 * KIB)),
    ];
    let mut options = harness.options();
    options.workers = 1;
    let engine = harness.engine_with(harness.drive.clone(), "state.sqlite", options);

    // Paced so the stop request arrives while the upload is under way.
    harness.drive.throttle().set_limit(Some(1024 * KIB as u64));
    let stop = AtomicBool::new(false);
    let summary = engine
        .run(
            &files,
            &|progress| {
                if progress.uploaded_bytes >= 600 * KIB as u64 {
                    stop.store(true, Ordering::Relaxed);
                }
            },
            &stop,
        )
        .unwrap();
    assert!(summary.stopped);
    assert_eq!(summary.uploaded, 0);
    assert!(harness.fake.objects().is_empty());
    assert!(
        matches!(engine.state().file("big.mov").unwrap().unwrap().state, FileState::Uploading { offset, .. } if offset >= 512 * KIB as u64)
    );
    let received_before = harness.fake.upload_bytes_received();

    harness.drive.throttle().set_limit(None);
    let summary = engine.run(&files, &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.stopped), (2, false));
    assert_eq!(harness.fake.objects().len(), 2);
    let total_cipher: u64 = harness
        .fake
        .objects()
        .iter()
        .map(|object| object.data.len() as u64)
        .sum();
    let manifest_size = harness.fake.files_in("manifests")[0].data.len() as u64;
    let resent = harness.fake.upload_bytes_received() - total_cipher - manifest_size;
    assert!(
        resent < 256 * KIB as u64,
        "resumed, not restarted: {resent} bytes sent twice (had {received_before})"
    );
}

#[test]
fn server_errors_during_a_run_are_retried() {
    let harness = Harness::new();
    let files = sample_library(&harness);
    harness.fake.fail_next("PUT", "/upload/", 503, "backendError", 3);
    harness.fake.fail_next("POST", "/upload/", 429, "rateLimitExceeded", 2);
    harness
        .fake
        .fail_next("GET", "/drive/v3/files", 500, "internalError", 2);
    let summary = harness.engine().run(&files, &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.failed), (5, 0));
    assert_eq!(harness.fake.objects().len(), 5);
}

#[test]
fn md5_mismatch_fails_the_file_and_the_next_run_repairs_it() {
    let harness = Harness::new();
    let file = harness.write("photo.jpg", &content(14, 300 * KIB));
    let engine = harness.engine();
    harness.fake.corrupt_next_upload();
    let summary = engine.run(std::slice::from_ref(&file), &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.failed), (0, 1));
    assert!(
        matches!(engine.state().file("photo.jpg").unwrap().unwrap().state, FileState::Failed(error) if error.contains("checksum mismatch"))
    );
    assert_eq!(engine.state().failures().unwrap().len(), 1);
    assert!(
        harness.fake.objects().is_empty(),
        "the corrupt copy is moved to the trash"
    );
    assert!(harness.cache_files().is_empty());

    let summary = engine.run(std::slice::from_ref(&file), &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.failed), (1, 0));
    assert_eq!(harness.fake.objects().len(), 1);
    assert_eq!(
        engine.state().file("photo.jpg").unwrap().unwrap().state,
        FileState::Uploaded
    );
}

#[test]
fn unreadable_file_fails_alone() {
    let harness = Harness::new();
    let mut files = sample_library(&harness);
    files.push(SourceFile {
        absolute_path: harness.library().join("vanished.jpg"),
        relative_path: "vanished.jpg".to_owned(),
        size: 10,
        mtime_ns: 0,
    });
    let engine = harness.engine();
    let summary = engine.run(&files, &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.failed), (5, 1));
    let failures = engine.state().failures().unwrap();
    assert_eq!(failures.len(), 1);
    assert_eq!(
        (failures[0].path.as_str(), failures[0].kind),
        ("vanished.jpg", ErrorKind::FileNotFound)
    );
    assert!(failures[0].message.contains("vanished.jpg"), "{failures:?}");
}

#[test]
fn run_needs_a_signed_in_account() {
    let harness = Harness::new();
    let files = sample_library(&harness);
    harness.auth.sign_out().unwrap();
    assert!(matches!(
        harness.engine().run(&files, &quiet, &NEVER),
        Err(BackupError::SignInRequired)
    ));
}

#[test]
fn full_drive_ends_the_run_with_a_clear_error() {
    let harness = Harness::new();
    let files = sample_library(&harness);
    let engine = harness.engine();
    harness
        .fake
        .fail_next("POST", "/upload/", 403, "storageQuotaExceeded", 100);
    assert!(matches!(
        engine.run(&files, &quiet, &NEVER),
        Err(BackupError::QuotaExceeded)
    ));
    assert_eq!(
        engine.state().counts().unwrap().failed,
        0,
        "files stay pending, not failed"
    );

    harness.fake.lock().faults.clear();
    assert_eq!(engine.run(&files, &quiet, &NEVER).unwrap().uploaded, 5);
}

#[test]
fn file_listed_with_stale_size_is_rejected() {
    let harness = Harness::new();
    harness.write("a.jpg", &content(41, 10 * KIB));
    let stale = SourceFile {
        size: 5,
        ..source_file(&harness.library(), "a.jpg")
    };
    let engine = harness.engine();
    let summary = engine.run(&[stale], &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.failed), (0, 1));
    assert!(harness.fake.objects().is_empty());
}
