use std::{
    fs,
    path::Path,
    process::Command,
    sync::{Arc, Mutex},
    time::UNIX_EPOCH,
};

use kho_anh_backup::{
    Authenticator, BackupError, BackupKey, DriveClient, Endpoints, ErrorKind, MemorySecretStore, RestoreEngine,
    RestoreOptions, RestoreProgress, RestoreSelection, SourceFile, encrypt_stream,
};

use crate::{Harness, KIB, NEVER, content, fast_retry, oauth_client, sign_in, tree};

fn quiet(_: &RestoreProgress) {}

fn backed_up_library(harness: &Harness) -> Vec<SourceFile> {
    let duplicate = content(3, 90 * KIB);
    let files = vec![
        harness.write("2024/05/IMG_0001.HEIC", &content(1, 200 * KIB + 17)),
        harness.write("2024/05/IMG_0001.MOV", &content(2, 600 * KIB)),
        harness.write("2023/Tết/Ảnh gia đình.jpg", &duplicate),
        harness.write("2023/Tết/bản sao.jpg", &duplicate),
        harness.write("empty.txt", b""),
    ];
    let summary = harness.engine().run(&files, &|_| {}, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.deduplicated, summary.failed), (4, 1, 0));
    files
}

fn mtime_ns(path: &Path) -> i64 {
    fs::metadata(path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64
}

#[test]
fn new_mac_restores_everything_from_drive_and_the_recovery_code() {
    let harness = Harness::new();
    let files = backed_up_library(&harness);
    let recovery_code = harness.key.recovery_code_grouped();

    // New Mac: empty Keychain, no state database; only the Google account and the code.
    let secrets = Arc::new(MemorySecretStore::new());
    let auth = Arc::new(Authenticator::new(
        oauth_client(),
        Endpoints::with_base(&harness.fake.base_url),
        secrets.clone(),
    ));
    sign_in(&harness.fake, &auth).unwrap();
    let key = BackupKey::from_recovery_code(&recovery_code).unwrap();
    key.save(secrets.as_ref()).unwrap();
    let drive = Arc::new(DriveClient::new(auth).with_retry(fast_retry(6)));
    let restorer = RestoreEngine::new(
        BackupKey::load(secrets.as_ref()).unwrap(),
        drive,
        RestoreOptions::default(),
    );

    let manifest = restorer.fetch_manifest(&NEVER).unwrap();
    assert_eq!(manifest.files.len(), 5);
    let target = harness.dir.path().join("restored");
    let snapshots = Mutex::new(Vec::new());
    let summary = restorer
        .restore(
            &manifest,
            &RestoreSelection::All,
            &target,
            &|progress| snapshots.lock().unwrap().push(progress.clone()),
            &NEVER,
        )
        .unwrap();
    assert_eq!((summary.restored, summary.already_present), (5, 0));
    assert!(summary.conflicts.is_empty() && summary.failed.is_empty() && !summary.stopped);
    assert_eq!(
        tree(&target),
        tree(&harness.library()),
        "byte-identical library, work directory removed"
    );
    for file in &files {
        assert_eq!(
            mtime_ns(&target.join(&file.relative_path)),
            file.mtime_ns,
            "{}",
            file.relative_path
        );
    }
    let last = snapshots.into_inner().unwrap().pop().unwrap();
    assert_eq!((last.done, last.total, last.done_bytes), (5, 5, last.total_bytes));
    // One download per object: the duplicate was copied locally.
    assert_eq!(
        harness
            .fake
            .lock()
            .log
            .iter()
            .filter(|entry| entry.contains("range="))
            .count(),
        4 + 1
    );

    // Running it again changes nothing and downloads nothing.
    let downloads = harness.fake.lock().log.len();
    let again = restorer
        .restore(&manifest, &RestoreSelection::All, &target, &quiet, &NEVER)
        .unwrap();
    assert_eq!((again.restored, again.already_present), (0, 5));
    assert_eq!(harness.fake.lock().log.len(), downloads);
}

#[test]
fn subset_restore_and_unknown_paths() {
    let harness = Harness::new();
    backed_up_library(&harness);
    let restorer = harness.restorer();
    let manifest = restorer.fetch_manifest(&NEVER).unwrap();
    let target = harness.dir.path().join("restored");
    let selection = RestoreSelection::Paths(vec![
        "2024/05/IMG_0001.HEIC".to_owned(),
        "empty.txt".to_owned(),
        "nope.jpg".to_owned(),
        "empty.txt".to_owned(),
    ]);
    let summary = restorer
        .restore(&manifest, &selection, &target, &quiet, &NEVER)
        .unwrap();
    assert_eq!(summary.restored, 2);
    assert_eq!(summary.failed.len(), 1);
    assert_eq!(
        (summary.failed[0].path.as_str(), summary.failed[0].kind),
        ("nope.jpg", ErrorKind::NotInBackup)
    );
    let restored: Vec<String> = tree(&target).into_iter().map(|(path, _)| path).collect();
    assert_eq!(restored, ["2024/05/IMG_0001.HEIC", "empty.txt"]);
    assert_eq!(
        fs::read(target.join("2024/05/IMG_0001.HEIC")).unwrap(),
        content(1, 200 * KIB + 17)
    );
}

#[test]
fn existing_files_are_never_overwritten() {
    let harness = Harness::new();
    backed_up_library(&harness);
    let restorer = harness.restorer();
    let manifest = restorer.fetch_manifest(&NEVER).unwrap();
    let target = harness.dir.path().join("restored");
    fs::create_dir_all(target.join("2024/05")).unwrap();
    fs::write(target.join("2024/05/IMG_0001.HEIC"), b"my newer edit").unwrap();
    fs::write(target.join("2024/05/IMG_0001.MOV"), content(2, 600 * KIB)).unwrap();
    // Same size as the backed-up file but different content.
    fs::write(target.join("empty.txt"), b"").unwrap();
    fs::create_dir_all(target.join("2023/Tết/bản sao.jpg")).unwrap();

    let summary = restorer
        .restore(&manifest, &RestoreSelection::All, &target, &quiet, &NEVER)
        .unwrap();
    assert_eq!((summary.restored, summary.already_present), (1, 2));
    assert_eq!(summary.conflicts, ["2023/Tết/bản sao.jpg", "2024/05/IMG_0001.HEIC"]);
    assert!(summary.failed.is_empty());
    assert_eq!(
        fs::read(target.join("2024/05/IMG_0001.HEIC")).unwrap(),
        b"my newer edit"
    );
    assert!(target.join("2023/Tết/bản sao.jpg").is_dir());
    assert_eq!(
        fs::read(target.join("2023/Tết/Ảnh gia đình.jpg")).unwrap(),
        content(3, 90 * KIB)
    );
}

#[test]
fn corrupt_and_substituted_objects_are_rejected_by_blake3() {
    let harness = Harness::new();
    backed_up_library(&harness);
    let restorer = harness.restorer();
    let manifest = restorer.fetch_manifest(&NEVER).unwrap();
    let object_of = |path: &str| {
        manifest
            .files
            .iter()
            .find(|file| file.path == path)
            .unwrap()
            .object
            .clone()
    };

    // Bit rot on Drive: the age authentication fails.
    let rotten = object_of("2024/05/IMG_0001.HEIC");
    harness.fake.lock().files.get_mut(&rotten.drive_file_id).unwrap().data[5000] ^= 1;
    // A well-formed age file of the right ciphertext size but with other content: only the
    // plaintext BLAKE3 can tell.
    let swapped = object_of("2024/05/IMG_0001.MOV");
    let mut forged = Vec::new();
    encrypt_stream(&harness.key, content(99, 600 * KIB).as_slice(), &mut forged, &NEVER).unwrap();
    let mut swapped_manifest = manifest.clone();
    for file in &mut swapped_manifest.files {
        if file.path == "2024/05/IMG_0001.MOV" {
            file.object.cipher_size = forged.len() as u64;
        }
    }
    harness.fake.lock().files.get_mut(&swapped.drive_file_id).unwrap().data = forged;

    let target = harness.dir.path().join("restored");
    let summary = restorer
        .restore(&swapped_manifest, &RestoreSelection::All, &target, &quiet, &NEVER)
        .unwrap();
    assert_eq!(summary.restored, 3);
    let failed: Vec<(&str, &str)> = summary
        .failed
        .iter()
        .map(|failure| (failure.path.as_str(), failure.message.as_str()))
        .collect();
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert!(
        failed[0].0 == "2024/05/IMG_0001.HEIC" && failed[0].1.contains("decryption failed"),
        "{failed:?}"
    );
    assert!(
        failed[1].0 == "2024/05/IMG_0001.MOV" && failed[1].1.contains("checksum mismatch"),
        "{failed:?}"
    );
    assert!(!target.join("2024/05/IMG_0001.HEIC").exists());
    assert!(!target.join("2024/05/IMG_0001.MOV").exists());
    let leftovers: Vec<String> = tree(&target)
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| path.contains(".kho-anh-restore"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "bad downloads are not kept for resume: {leftovers:?}"
    );
}

#[test]
fn interrupted_download_resumes_from_the_part_file() {
    // No retries: the cut ends the run like a lost connection followed by quitting the app.
    let harness = Harness::with_policy(fast_retry(1), 256 * KIB as u64);
    harness.write("video.mov", &content(5, 900 * KIB));
    harness
        .engine()
        .run(&[crate::source_file(&harness.library(), "video.mov")], &|_| {}, &NEVER)
        .unwrap();
    let restorer = harness.restorer();
    let manifest = restorer.fetch_manifest(&NEVER).unwrap();
    let object = &manifest.files[0].object;
    let target = harness.dir.path().join("restored");

    harness.fake.cut_next_download_after(300 * KIB);
    let failed = restorer.restore(&manifest, &RestoreSelection::All, &target, &quiet, &NEVER);
    assert!(matches!(failed, Err(BackupError::Network(_))), "{failed:?}");
    let part = target
        .join(".kho-anh-restore")
        .join(format!("{}.part", object.object_id));
    assert_eq!(fs::metadata(&part).unwrap().len(), 300 * KIB as u64);
    assert!(
        !target.join("video.mov").exists(),
        "no partial file under the final name"
    );

    let summary = restorer
        .restore(&manifest, &RestoreSelection::All, &target, &quiet, &NEVER)
        .unwrap();
    assert_eq!(summary.restored, 1);
    assert_eq!(fs::read(target.join("video.mov")).unwrap(), content(5, 900 * KIB));
    let ranges: Vec<String> = harness
        .fake
        .lock()
        .log
        .iter()
        .filter(|entry| entry.contains(&object.drive_file_id))
        .cloned()
        .collect();
    assert!(
        ranges.last().unwrap().ends_with(&format!("range=bytes={}-", 300 * KIB)),
        "{ranges:?}"
    );
    assert!(!target.join(".kho-anh-restore").exists());
}

#[test]
fn wrong_recovery_code_and_missing_backup_are_distinct_errors() {
    let harness = Harness::new();
    let empty = harness.restorer().fetch_manifest(&NEVER);
    assert!(matches!(empty, Err(BackupError::NoRemoteBackup)), "{empty:?}");

    backed_up_library(&harness);
    let stranger = RestoreEngine::new(
        BackupKey::generate(),
        Arc::clone(&harness.drive),
        RestoreOptions::default(),
    );
    let wrong = stranger.fetch_manifest(&NEVER);
    assert!(matches!(wrong, Err(BackupError::Decrypt(_))), "{wrong:?}");
}

#[test]
fn unreadable_newest_manifest_falls_back_to_the_previous_generation() {
    let harness = Harness::new();
    let first = harness.write("a.jpg", &content(6, KIB));
    let engine = harness.engine();
    engine.run(std::slice::from_ref(&first), &|_| {}, &NEVER).unwrap();
    let second = harness.write("b.jpg", &content(7, KIB));
    engine.run(&[first, second], &|_| {}, &NEVER).unwrap();
    let newest = harness.fake.files_in("manifests").pop().unwrap();
    assert_eq!(newest.name, "manifest-000000000002.age");
    harness
        .fake
        .lock()
        .files
        .get_mut(&newest.id)
        .unwrap()
        .data
        .truncate(100);

    let manifest = harness.restorer().fetch_manifest(&NEVER).unwrap();
    assert_eq!((manifest.generation, manifest.files.len()), (1, 1));
}

#[test]
fn manifest_paths_cannot_escape_the_target() {
    let harness = Harness::new();
    backed_up_library(&harness);
    let restorer = harness.restorer();
    let mut manifest = restorer.fetch_manifest(&NEVER).unwrap();
    manifest.files[0].path = "../escaped.txt".to_owned();
    manifest.files[1].path = "/tmp/kho-anh-absolute.txt".to_owned();
    let target = harness.dir.path().join("restored");
    let summary = restorer
        .restore(&manifest, &RestoreSelection::All, &target, &quiet, &NEVER)
        .unwrap();
    assert_eq!(summary.failed.len(), 2);
    assert!(
        summary
            .failed
            .iter()
            .all(|failure| failure.kind == ErrorKind::UnsafePath && failure.message.contains("unsafe relative path"))
    );
    assert!(!harness.dir.path().join("escaped.txt").exists());
}

fn object_downloaded_by_hand(harness: &Harness, plain: &[u8]) -> Vec<u8> {
    let file = harness.write("photo.jpg", plain);
    harness.engine().run(&[file], &|_| {}, &NEVER).unwrap();
    harness.fake.objects().remove(0).data
}

/// The promise behind the format choice: a file fetched by hand from Drive decrypts with the
/// stock `age` (or `rage`) CLI and the recovery code, no app needed.
#[test]
fn object_downloaded_by_hand_decrypts_with_the_age_cli() {
    let Some(cli) = ["age", "rage"]
        .into_iter()
        .find(|cli| Command::new(cli).arg("--version").output().is_ok())
    else {
        // Not installed: `object_downloaded_by_hand_decrypts_with_the_upstream_age_library` still
        // pins the format.
        return;
    };
    let harness = Harness::new();
    let plain = content(8, 150 * KIB + 3);
    let downloaded = harness.dir.path().join("downloaded.age");
    fs::write(&downloaded, object_downloaded_by_hand(&harness, &plain)).unwrap();
    let identity = harness.dir.path().join("recovery-code.txt");
    fs::write(&identity, format!("{}\n", harness.key.recovery_code())).unwrap();
    let output = harness.dir.path().join("decrypted.jpg");
    let status = Command::new(cli)
        .arg("-d")
        .arg("-i")
        .arg(&identity)
        .arg("-o")
        .arg(&output)
        .arg(&downloaded)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(fs::read(&output).unwrap(), plain);
}

/// Same promise without this crate's code on the decrypting side: only the upstream `age`
/// library and the recovery code as text.
#[test]
fn object_downloaded_by_hand_decrypts_with_the_upstream_age_library() {
    let harness = Harness::new();
    let plain = content(9, 150 * KIB + 3);
    let downloaded = object_downloaded_by_hand(&harness, &plain);
    let identity: age::x25519::Identity = harness.key.recovery_code().parse().unwrap();
    assert_eq!(age::decrypt(&identity, &downloaded).unwrap(), plain);
}
