//! The caller's hooks: pause before a read, database snapshot provider.

use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use kho_anh_backup::{BackupHooks, SourceFile};

use crate::{Harness, KIB, NEVER, content, fake::FakeDrive};

#[derive(Default)]
struct Gate {
    paused: AtomicBool,
    waiting: AtomicUsize,
    read: Mutex<Vec<String>>,
    stop: AtomicBool,
    snapshots: AtomicUsize,
}

impl BackupHooks for Gate {
    fn before_read(&self, file: &SourceFile) {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        while self.paused.load(Ordering::SeqCst) && !self.stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(5));
        }
        self.read.lock().unwrap().push(file.relative_path.clone());
    }

    fn db_snapshot(&self) -> Option<PathBuf> {
        self.snapshots.fetch_add(1, Ordering::SeqCst);
        None
    }
}

#[test]
fn before_read_pauses_the_run_until_released_and_is_skipped_for_known_files() {
    let harness = Harness::new();
    let files = vec![
        harness.write("a.jpg", &content(81, 30 * KIB)),
        harness.write("b.jpg", &content(82, 30 * KIB)),
    ];
    let engine = harness.engine();
    let gate = Gate::default();
    gate.paused.store(true, Ordering::SeqCst);
    thread::scope(|scope| {
        let run = scope.spawn(|| engine.run_with(&files, &gate, &NEVER).unwrap());
        while gate.waiting.load(Ordering::SeqCst) < 2 {
            thread::sleep(Duration::from_millis(5));
        }
        // Both workers wait at the gate: nothing was read, encrypted or sent.
        thread::sleep(Duration::from_millis(100));
        assert!(!run.is_finished());
        assert!(harness.cache_files().is_empty());
        assert_eq!(harness.fake.objects().len(), 0);
        gate.paused.store(false, Ordering::SeqCst);
        assert_eq!(run.join().unwrap().uploaded, 2);
    });
    let mut read = gate.read.lock().unwrap().clone();
    read.sort();
    assert_eq!(read, ["a.jpg", "b.jpg"]);

    // Files already uploaded are not read, so the hook is not asked.
    let third = harness.write("c.jpg", &content(83, KIB));
    let again = Gate::default();
    let all = [files[0].clone(), files[1].clone(), third];
    assert_eq!(engine.run_with(&all, &again, &NEVER).unwrap().uploaded, 1);
    assert_eq!(*again.read.lock().unwrap(), ["c.jpg"]);
}

#[test]
fn a_run_stopped_while_paused_reads_nothing_and_takes_no_snapshot() {
    let harness = Harness::new();
    let files = vec![harness.write("a.jpg", &content(84, 30 * KIB))];
    let engine = harness.engine();
    let gate = Gate::default();
    gate.paused.store(true, Ordering::SeqCst);
    thread::scope(|scope| {
        let run = scope.spawn(|| engine.run_with(&files, &gate, &gate.stop).unwrap());
        while gate.waiting.load(Ordering::SeqCst) < 1 {
            thread::sleep(Duration::from_millis(5));
        }
        gate.stop.store(true, Ordering::SeqCst);
        assert!(run.join().unwrap().stopped);
    });
    assert_eq!(harness.fake.objects().len(), 0);
    assert!(harness.cache_files().is_empty());
    assert_eq!(gate.snapshots.load(Ordering::SeqCst), 0);
}

/// Hands over the database copy and notes how much of the run was done when it was asked for.
struct LateSnapshot<'a> {
    fake: &'a FakeDrive,
    db: PathBuf,
    asked: AtomicUsize,
    objects_then: AtomicUsize,
}

impl BackupHooks for LateSnapshot<'_> {
    fn db_snapshot(&self) -> Option<PathBuf> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.objects_then.store(self.fake.objects().len(), Ordering::SeqCst);
        Some(self.db.clone())
    }
}

#[test]
fn the_database_snapshot_is_asked_for_once_after_the_last_file() {
    let harness = Harness::new();
    let files: Vec<SourceFile> = (0..6)
        .map(|index| harness.write(&format!("{index}.jpg"), &content(90 + index, 20 * KIB)))
        .collect();
    let live_db = harness.dir.path().join("library.db");
    rusqlite::Connection::open(&live_db)
        .unwrap()
        .execute_batch("CREATE TABLE albums (name TEXT);")
        .unwrap();
    let hooks = LateSnapshot {
        fake: &harness.fake,
        db: live_db,
        asked: AtomicUsize::new(0),
        objects_then: AtomicUsize::new(0),
    };
    let summary = harness.engine().run_with(&files, &hooks, &NEVER).unwrap();
    assert_eq!(summary.uploaded, 6);
    assert_eq!(hooks.asked.load(Ordering::SeqCst), 1);
    assert_eq!(hooks.objects_then.load(Ordering::SeqCst), 6);
    assert_eq!(harness.fake.files_in("db").len(), 1);
    let manifest = harness.restorer().fetch_manifest(&NEVER).unwrap();
    assert!(
        manifest.db_snapshot.is_some(),
        "the manifest written after the snapshot points to it"
    );
}
