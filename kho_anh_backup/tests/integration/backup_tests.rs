use std::{fs, sync::Mutex};

use kho_anh_backup::{BackupHooks, BackupProgress, BackupStage, FileStatus, SourceFile, snapshot_sqlite};

use crate::{Harness, KIB, NEVER, content, tree};

pub fn quiet(_: &BackupProgress) {}

pub fn sample_library(harness: &Harness) -> Vec<SourceFile> {
    vec![
        harness.write("2024/05/IMG_0001.HEIC", &content(1, 200 * KIB + 17)),
        harness.write("2024/05/IMG_0001.MOV", &content(2, 700 * KIB)),
        harness.write("2023/Tết/Ảnh gia đình.jpg", &content(3, 64 * KIB)),
        harness.write("empty.txt", b""),
        harness.write("small.txt", b"xin chao"),
    ]
}

#[test]
fn backs_up_a_library_with_opaque_names_and_skips_it_next_time() {
    let harness = Harness::new();
    let files = sample_library(&harness);
    let library_before = tree(&harness.library());
    let engine = harness.engine();

    let snapshots = Mutex::new(Vec::new());
    let summary = engine
        .run(
            &files,
            &|progress| snapshots.lock().unwrap().push(progress.clone()),
            &NEVER,
        )
        .unwrap();
    assert_eq!(
        (summary.uploaded, summary.deduplicated, summary.skipped, summary.failed),
        (5, 0, 0, 0)
    );
    assert!(!summary.stopped);
    assert_eq!(summary.manifest_generation, Some(1));

    let objects = harness.fake.objects();
    assert_eq!(objects.len(), 5);
    for object in &objects {
        assert_eq!(object.name.len(), 64 + 4, "{}", object.name);
        assert!(object.name.ends_with(".age"));
        assert!(object.data.starts_with(b"age-encryption.org/v1\n"));
        let shard = harness.fake.file(&object.parents[0]).unwrap();
        assert_eq!(shard.name, object.name[..2]);
    }
    // Nothing on Drive mentions a file name or a plaintext hash.
    let all_names: Vec<String> = harness
        .fake
        .lock()
        .files
        .values()
        .map(|file| file.name.clone())
        .collect();
    assert!(
        !all_names
            .iter()
            .any(|name| name.contains("IMG") || name.contains("jpg") || name.contains("2024"))
    );
    let plain_hash = blake3::hash(&content(1, 200 * KIB + 17)).to_hex().to_string();
    assert!(!all_names.iter().any(|name| name.contains(&plain_hash)));
    assert_eq!(harness.fake.files_in("manifests").len(), 1);
    assert_eq!(
        harness
            .fake
            .folders()
            .iter()
            .filter(|folder| folder.name == "Kho Anh Backup")
            .count(),
        1
    );

    let counts = engine.state().counts().unwrap();
    assert_eq!((counts.uploaded, counts.pending, counts.failed), (5, 0, 0));
    assert_eq!(counts.uploaded_bytes, files.iter().map(|file| file.size).sum::<u64>());
    assert!(
        engine
            .state()
            .file_statuses()
            .unwrap()
            .iter()
            .all(|(_, status)| *status == FileStatus::Uploaded)
    );
    assert!(engine.last_backup_at().unwrap().is_some());

    let snapshots = snapshots.into_inner().unwrap();
    let last = snapshots.last().unwrap();
    assert_eq!((last.uploaded, last.total, last.pending, last.failed), (5, 5, 0, 0));
    assert_eq!(last.uploaded_bytes, last.total_bytes);
    assert!(snapshots.windows(2).all(|pair| pair[0].uploaded <= pair[1].uploaded));
    for stage in [
        BackupStage::Encrypting,
        BackupStage::Uploading,
        BackupStage::Verifying,
        BackupStage::Index,
    ] {
        assert!(snapshots.iter().any(|snapshot| snapshot.stage == stage), "{stage:?}");
    }
    assert!(
        snapshots
            .iter()
            .any(|snapshot| snapshot.current_file.as_deref() == Some("2024/05/IMG_0001.MOV"))
    );

    assert!(harness.cache_files().is_empty(), "temporary ciphertext is removed");
    assert_eq!(
        tree(&harness.library()),
        library_before,
        "the library is never written to"
    );

    // Second run: nothing to do, nothing uploaded, manifest untouched.
    let uploads_before = harness.fake.count("POST", "/upload/");
    let summary = engine.run(&files, &quiet, &NEVER).unwrap();
    assert_eq!(
        (summary.uploaded, summary.skipped, summary.manifest_generation),
        (0, 5, None)
    );
    assert_eq!(harness.fake.count("POST", "/upload/"), uploads_before);
    assert_eq!(harness.fake.objects().len(), 5);
}

#[test]
fn identical_content_is_stored_once() {
    let harness = Harness::new();
    let photo = content(9, 300 * KIB);
    let files = vec![
        harness.write("a/photo.jpg", &photo),
        harness.write("b/copy of photo.jpg", &photo),
        harness.write("c/third.jpg", &photo),
        harness.write("other.jpg", &content(10, 10 * KIB)),
    ];
    let engine = harness.engine();
    let summary = engine.run(&files, &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.deduplicated, summary.failed), (2, 2, 0));
    assert_eq!(harness.fake.objects().len(), 2);
    assert_eq!(engine.state().counts().unwrap().uploaded, 4);

    // A copy added later is recognized by content without another upload.
    let later = harness.write("d/later.jpg", &photo);
    let summary = engine.run(&[later], &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.deduplicated), (0, 1));
    assert_eq!(harness.fake.objects().len(), 2);
}

#[test]
fn changed_files_get_new_objects_and_only_prune_deletes() {
    let harness = Harness::new();
    let original = harness.write("photo.jpg", &content(15, 50 * KIB));
    let other = harness.write("other.jpg", &content(16, 50 * KIB));
    let engine = harness.engine();
    engine.run(&[original, other.clone()], &quiet, &NEVER).unwrap();
    let old_object = engine.state().file("photo.jpg").unwrap().unwrap().object_id.unwrap();

    let edited = harness.write("photo.jpg", &content(17, 60 * KIB));
    let summary = engine.run(&[edited.clone(), other], &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.skipped), (1, 1));
    assert_eq!(
        harness.fake.objects().len(),
        3,
        "append-only: the old version stays on Drive"
    );
    assert_eq!(engine.state().unreferenced_objects().unwrap().len(), 1);

    // A file deleted locally stays in the backup until pruned explicitly.
    let summary = engine.run(std::slice::from_ref(&edited), &quiet, &NEVER).unwrap();
    assert_eq!(summary.uploaded, 0);
    assert_eq!(harness.fake.objects().len(), 3);
    let run = engine.state().meta("run").unwrap().unwrap().parse().unwrap();
    let missing = engine.state().files_not_seen_in(run).unwrap();
    assert_eq!(
        missing
            .iter()
            .map(|file| file.relative_path.as_str())
            .collect::<Vec<_>>(),
        ["other.jpg"]
    );

    let other_object = missing[0].object_id.clone().unwrap();
    assert_eq!(
        engine.prune(std::slice::from_ref(&old_object), false, &NEVER).unwrap(),
        1
    );
    assert_eq!(harness.fake.objects().len(), 2);
    assert_eq!(
        harness.fake.lock().files.values().filter(|file| file.trashed).count(),
        1,
        "moved to the trash"
    );
    assert_eq!(engine.prune(&[other_object, old_object], true, &NEVER).unwrap(), 1);
    assert_eq!(harness.fake.objects().len(), 1);
    assert_eq!(engine.state().file("other.jpg").unwrap(), None);

    let manifest = harness.restorer().fetch_manifest(&NEVER).unwrap();
    assert_eq!(
        manifest.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(),
        ["photo.jpg"]
    );
    assert!(manifest.unreferenced.is_empty());
    assert_eq!(
        harness.fake.files_in("manifests").len(),
        2,
        "the two newest manifests are kept"
    );
}

#[test]
fn lost_state_database_adopts_the_remote_manifest_instead_of_uploading_again() {
    let harness = Harness::new();
    let files = sample_library(&harness);
    harness.engine().run(&files, &quiet, &NEVER).unwrap();
    let uploads_before = harness.fake.count("POST", "/upload/");

    // Same files with the same size and mtime: nothing is even read.
    let fresh = harness.engine_with(harness.drive.clone(), "fresh-state.sqlite", harness.options());
    let summary = fresh.run(&files, &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.deduplicated, summary.skipped), (0, 0, 5));

    // Same content under new mtimes (copied to a new Mac): hashed, recognized, not uploaded.
    let touched: Vec<SourceFile> = files
        .iter()
        .map(|file| SourceFile {
            mtime_ns: file.mtime_ns + 1,
            ..file.clone()
        })
        .collect();
    let another = harness.engine_with(harness.drive.clone(), "another-state.sqlite", harness.options());
    let summary = another.run(&touched, &quiet, &NEVER).unwrap();
    assert_eq!((summary.uploaded, summary.deduplicated, summary.skipped), (0, 5, 0));
    assert_eq!(harness.fake.objects().len(), 5);
    assert_eq!(harness.fake.count("POST", "/upload/"), uploads_before);
    assert_eq!(
        harness
            .fake
            .folders()
            .iter()
            .filter(|folder| folder.name == "Kho Anh Backup")
            .count(),
        1
    );
}

#[test]
fn manifest_is_published_during_long_runs() {
    let harness = Harness::new();
    let files: Vec<SourceFile> = (0..6)
        .map(|index| harness.write(&format!("{index}.jpg"), &content(20 + index, 20 * KIB)))
        .collect();
    let mut options = harness.options();
    options.workers = 1;
    options.manifest_interval = std::time::Duration::ZERO;
    let engine = harness.engine_with(harness.drive.clone(), "state.sqlite", options);
    let summary = engine.run(&files, &quiet, &NEVER).unwrap();
    assert!(summary.manifest_generation.unwrap() >= 6, "{summary:?}");
    assert_eq!(
        harness.fake.files_in("manifests").len(),
        2,
        "older generations are cleaned up"
    );
    assert_eq!(harness.restorer().fetch_manifest(&NEVER).unwrap().files.len(), 6);
}

/// Hooks that hand the engine a ready-made database copy.
struct SnapshotAt(std::path::PathBuf);

impl BackupHooks for SnapshotAt {
    fn db_snapshot(&self) -> Option<std::path::PathBuf> {
        Some(self.0.clone())
    }
}

#[test]
fn database_snapshot_is_uploaded_and_replaced() {
    let harness = Harness::new();
    let live_db = harness.dir.path().join("library.db");
    let connection = rusqlite::Connection::open(&live_db).unwrap();
    connection.pragma_update(None, "journal_mode", "WAL").unwrap();
    connection
        .execute_batch("CREATE TABLE albums (name TEXT); INSERT INTO albums VALUES ('Đà Lạt 2024');")
        .unwrap();
    let snapshot = harness.dir.path().join("snapshot.db");
    snapshot_sqlite(&live_db, &snapshot).unwrap();

    let files = vec![harness.write("a.jpg", &content(30, KIB))];
    let engine = harness.engine();
    let hooks = SnapshotAt(snapshot.clone());
    engine.run_with(&files, &hooks, &NEVER).unwrap();
    let first = harness.fake.files_in("db");
    assert_eq!(first.len(), 1);
    assert!(first[0].data.starts_with(b"age-encryption.org/v1\n"));

    // Unchanged snapshot: no new upload, no new manifest.
    let summary = engine.run_with(&files, &hooks, &NEVER).unwrap();
    assert_eq!(summary.manifest_generation, None);
    assert_eq!(harness.fake.files_in("db")[0].id, first[0].id);
    // A run without a snapshot provider leaves the stored snapshot alone.
    engine.run(&files, &quiet, &NEVER).unwrap();
    assert_eq!(harness.fake.files_in("db")[0].id, first[0].id);

    connection
        .execute("INSERT INTO albums VALUES ('Tết 2025')", [])
        .unwrap();
    fs::remove_file(&snapshot).unwrap();
    snapshot_sqlite(&live_db, &snapshot).unwrap();
    engine.run_with(&files, &hooks, &NEVER).unwrap();
    let second = harness.fake.files_in("db");
    assert_eq!(second.len(), 1, "the superseded snapshot is removed");
    assert_ne!(second[0].id, first[0].id);

    let restored = harness.dir.path().join("restored/library.db");
    let manifest = harness.restorer().fetch_manifest(&NEVER).unwrap();
    assert!(
        harness
            .restorer()
            .restore_db_snapshot(&manifest, &restored, &NEVER)
            .unwrap()
    );
    let albums: i64 = rusqlite::Connection::open(&restored)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM albums", [], |row| row.get(0))
        .unwrap();
    assert_eq!(albums, 2);
}

#[test]
fn stale_cache_files_are_cleaned_but_foreign_files_are_left_alone() {
    let harness = Harness::new();
    fs::create_dir_all(harness.cache()).unwrap();
    fs::write(harness.cache().join("0123.khoanh-part"), b"left over").unwrap();
    fs::write(harness.cache().join("thumbnail.jpg"), b"not ours").unwrap();
    let files = vec![harness.write("a.jpg", &content(40, KIB))];
    harness.engine().run(&files, &quiet, &NEVER).unwrap();
    assert_eq!(harness.cache_files(), ["thumbnail.jpg"]);
}
