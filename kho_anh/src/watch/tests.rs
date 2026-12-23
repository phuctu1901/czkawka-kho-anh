//! The watcher against real `FSEvents` in a temporary folder. Events arrive with a delay, so every expectation
//! is polled with a timeout.
#![cfg(target_os = "macos")]

use std::{
    fs,
    path::Path,
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use kho_anh_ml::Backend;

use crate::{
    library::Library,
    ml::MlEngine,
    model::{CatchUp, LibraryChanged},
    scan::tests::{FIXTURES, TestLibrary},
};

const SETTLE: Duration = Duration::from_millis(400);
const TIMEOUT: Duration = Duration::from_secs(120);

struct Watching {
    test: TestLibrary,
    library: Arc<Library>,
    changes: Arc<Mutex<Vec<LibraryChanged>>>,
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.library.stop_watching();
    }
}

impl Watching {
    /// A library on `test` whose watcher is running and has caught up.
    fn start(test: TestLibrary, ignore_self: bool) -> Self {
        let ml = MlEngine::new(test.dir.path().join("models"), Backend::Cpu);
        let library =
            Arc::new(Library::open_with(&test.dir.path().join("data"), &test.dir.path().join("cache"), ml).unwrap());
        let changes = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&changes);
        library
            .watch
            .set_listener(Box::new(move |changed| sink.lock().unwrap().push(changed.clone())));
        library.watch.configure(SETTLE, ignore_self);
        let watching = Self { test, library, changes };
        watching.library.start_watching();
        watching.caught_up();
        watching
    }

    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < TIMEOUT,
                "timed out waiting for {what}; status {:?}, {} rows",
                self.library.watch.status(),
                self.test.count()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn caught_up(&self) {
        self.wait("the watcher to catch up", || {
            let status = self.library.index_status().unwrap();
            !status.watching.is_empty() && status.catch_up == CatchUp::None && !status.running
        });
    }

    fn restart(&self) {
        self.library.stop_watching();
        self.library.start_watching();
        self.caught_up();
    }

    fn id(&self, relative: &str) -> Option<i64> {
        let path = self.test.root.join(relative);
        self.test
            .db
            .with(|conn| {
                use rusqlite::OptionalExtension;
                Ok(conn
                    .query_row(
                        "SELECT id FROM assets WHERE path = ?",
                        [path.to_str().unwrap()],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .unwrap()
    }

    fn size(&self, id: i64) -> i64 {
        self.test
            .db
            .with(|conn| Ok(conn.query_row("SELECT size FROM assets WHERE id = ?", [id], |row| row.get(0))?))
            .unwrap()
    }

    /// Every id reported so far as `(added, changed, removed)`.
    fn reported(&self) -> (Vec<i64>, Vec<i64>, Vec<i64>) {
        let mut all = (Vec::new(), Vec::new(), Vec::new());
        for changed in self.changes.lock().unwrap().iter() {
            all.0.extend(&changed.added);
            all.1.extend(&changed.changed);
            all.2.extend(&changed.removed);
        }
        all
    }

    fn quiet(&self) {
        self.wait("the queue to drain", || {
            let status = self.library.index_status().unwrap();
            status.pending_changes == 0 && !status.running
        });
    }
}

fn fixture(name: &str) -> Vec<u8> {
    fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

#[test]
fn created_modified_renamed_and_deleted_files_reach_the_index() {
    let w = Watching::start(TestLibrary::new(), false);
    let status = w.library.index_status().unwrap();
    assert_eq!(status.watching, [w.test.root.to_str().unwrap()]);
    assert_eq!((status.pending_changes, status.last_change_at), (0, None));

    w.test.write("2024/a.jpg", &fixture("images/normal.jpg"));
    w.test.write("2024/notes.txt", b"not a photo");
    w.test.write("2024/.hidden/b.jpg", &fixture("images/normal.jpg"));
    w.wait("the new file", || w.id("2024/a.jpg").is_some());
    let id = w.id("2024/a.jpg").unwrap();
    w.wait("the added event", || w.reported().0 == [id]);
    w.test.db.set_favorite(&[id], true).unwrap();
    assert!(w.library.index_status().unwrap().last_change_at.is_some());

    let bigger = fixture("images/normal2.jpg");
    w.test.write("2024/a.jpg", &bigger);
    w.wait("the new content", || w.size(id) == bigger.len() as i64);
    w.wait("the changed event", || w.reported().1.contains(&id));

    fs::create_dir_all(w.test.root.join("trip")).unwrap();
    fs::rename(w.test.root.join("2024/a.jpg"), w.test.root.join("trip/renamed.jpg")).unwrap();
    w.wait("the rename", || w.id("trip/renamed.jpg").is_some());
    assert_eq!(w.id("trip/renamed.jpg"), Some(id), "a moved file keeps its row");
    assert_eq!(w.id("2024/a.jpg"), None);
    assert!(w.test.db.asset_detail(id).unwrap().summary.favorite);

    fs::remove_file(w.test.root.join("trip/renamed.jpg")).unwrap();
    w.wait("the deletion", || w.test.count() == 0);
    w.wait("the removed event", || w.reported().2 == [id]);
    w.quiet();
    assert_eq!(w.reported().0, [id], "hidden and non-media files are never indexed");
}

#[test]
fn a_file_is_indexed_only_when_the_copy_has_finished() {
    let w = Watching::start(TestLibrary::new(), false);
    let bytes = fixture("images/normal.jpg");
    let target = w.test.root.join("slow.jpg");
    let mut file = fs::File::create(&target).unwrap();
    let chunk = bytes.len().div_ceil(12);
    for part in bytes.chunks(chunk) {
        use std::io::Write;
        file.write_all(part).unwrap();
        file.sync_all().unwrap();
        assert_eq!(w.test.count(), 0, "indexed while still being written");
        std::thread::sleep(SETTLE / 4);
    }
    drop(file);
    w.wait("the finished copy", || w.id("slow.jpg").is_some());
    let id = w.id("slow.jpg").unwrap();
    assert_eq!(w.size(id), bytes.len() as i64);
    w.quiet();
    std::thread::sleep(SETTLE * 2);
    assert_eq!(
        w.reported(),
        (vec![id], vec![], vec![]),
        "one complete file, never a partial one"
    );
}

/// Under load the system may drop events of a burst and say so; the root is then compared in full. Either way
/// every file ends up indexed and nothing is reported twice.
#[test]
fn a_burst_of_two_thousand_files_is_indexed_completely() {
    let w = Watching::start(TestLibrary::new(), false);
    let bytes = fixture("heif_images/small_red.avif");
    for index in 0..2000 {
        w.test
            .write(&format!("burst/{:02}/img-{index:04}.avif", index % 40), &bytes);
    }
    w.wait("every file of the burst", || w.test.count() == 2000);
    w.caught_up();
    w.quiet();
    let (mut added, changed, removed) = w.reported();
    let reported = added.len();
    added.sort_unstable();
    added.dedup();
    assert_eq!((added.len(), changed.len(), removed.len()), (reported, 0, 0));
    assert!(reported <= 2000);
    assert!(w.changes.lock().unwrap().len() < 200, "changes are sent in batches");
    assert_eq!(w.test.count(), 2000);
}

#[test]
fn a_renamed_folder_keeps_the_rows_of_its_files() {
    let test = TestLibrary::new();
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        test.write(
            &format!("old/{name}"),
            &[fixture("images/normal.jpg"), name.as_bytes().to_vec()].concat(),
        );
    }
    let w = Watching::start(test, false);
    let ids: Vec<i64> = ["a.jpg", "b.jpg", "c.jpg"]
        .iter()
        .map(|n| w.id(&format!("old/{n}")).unwrap())
        .collect();
    fs::rename(w.test.root.join("old"), w.test.root.join("new")).unwrap();
    w.wait("the folder rename", || {
        w.id("new/c.jpg").is_some() && w.id("old/a.jpg").is_none()
    });
    let moved: Vec<i64> = ["a.jpg", "b.jpg", "c.jpg"]
        .iter()
        .map(|n| w.id(&format!("new/{n}")).unwrap())
        .collect();
    assert_eq!(moved, ids);
    w.quiet();
    assert_eq!(w.reported().2, Vec::<i64>::new());
}

/// With the app's own changes ignored (how it runs), an import, an organizer move or emptying the trash does
/// not come back as a change, while another program's change still does.
#[test]
fn changes_made_by_the_app_itself_are_not_reported() {
    let test = TestLibrary::new();
    test.write("a.jpg", &fixture("images/normal.jpg"));
    let w = Watching::start(test, true);
    let id = w.id("a.jpg").unwrap();

    // What the organizer does: move the file, then point the row at it.
    fs::create_dir_all(w.test.root.join("2024")).unwrap();
    fs::rename(w.test.root.join("a.jpg"), w.test.root.join("2024/a.jpg")).unwrap();
    let root = w.test.root.to_str().unwrap();
    let moved = w.test.root.join("2024/a.jpg");
    w.test
        .db
        .move_asset(
            w.test.root.join("a.jpg").to_str().unwrap(),
            moved.to_str().unwrap(),
            root,
        )
        .unwrap();
    // A file the app wrote and has not indexed yet (an import in progress).
    w.test.write("own.jpg", &fixture("images/normal2.jpg"));

    let source = Path::new(FIXTURES).join("images/normal2.jpg");
    let copied = Command::new("/bin/cp")
        .arg(&source)
        .arg(w.test.root.join("other.jpg"))
        .status()
        .unwrap();
    assert!(copied.success());
    w.wait("the file another program copied in", || w.id("other.jpg").is_some());
    w.quiet();
    std::thread::sleep(SETTLE * 2);
    let other = w.id("other.jpg").unwrap();
    assert_eq!(w.reported(), (vec![other], vec![], vec![]));
    assert_eq!(w.id("2024/a.jpg"), Some(id));
    assert_eq!(w.id("own.jpg"), None);
    assert_eq!(w.library.index_status().unwrap().pending_changes, 0);
}

/// What changed while the app was closed is learned from the system's event history, without a scan.
#[test]
fn changes_made_while_not_watching_are_replayed_without_a_full_scan() {
    let test = TestLibrary::new();
    test.write("keep.jpg", &fixture("images/normal.jpg"));
    test.write("gone.jpg", &fixture("images/normal2.jpg"));
    test.write("old-name.jpg", &[fixture("images/normal.jpg"), b"x".to_vec()].concat());
    let w = Watching::start(test, false);
    let scanned_at = w
        .library
        .index_status()
        .unwrap()
        .last_indexed_at
        .expect("the first start scans in full");
    let renamed = w.id("old-name.jpg").unwrap();
    w.library.stop_watching();
    let saved = w.test.db.watch_root(w.test.root.to_str().unwrap()).unwrap().unwrap();
    assert!(saved.volume_uuid.is_some() && saved.event_id.is_some() && saved.full_scan_at.is_some());

    fs::remove_file(w.test.root.join("gone.jpg")).unwrap();
    fs::rename(w.test.root.join("old-name.jpg"), w.test.root.join("new-name.jpg")).unwrap();
    w.test.write("sub/added.jpg", &fixture("images/normal2.jpg"));
    // The clock of `last_indexed_at` has one-second steps.
    std::thread::sleep(Duration::from_millis(1100));

    w.library.start_watching();
    w.wait("the replayed changes", || {
        w.id("sub/added.jpg").is_some() && w.id("gone.jpg").is_none() && w.id("new-name.jpg").is_some()
    });
    w.caught_up();
    assert_eq!(w.id("new-name.jpg"), Some(renamed));
    assert!(w.id("keep.jpg").is_some());
    assert_eq!(w.test.count(), 3);
    assert_eq!(
        w.library.index_status().unwrap().last_indexed_at.as_deref(),
        Some(scanned_at.as_str())
    );
}

/// exFAT gives a volume a new history id at every mount; then, or when the safety net is due, replay is not
/// trusted and the root is compared in full.
#[test]
fn a_changed_volume_history_or_a_due_safety_net_falls_back_to_a_full_scan() {
    let test = TestLibrary::new();
    test.write("a.jpg", &fixture("images/normal.jpg"));
    let w = Watching::start(test, false);
    let root = w.test.root.to_str().unwrap().to_string();
    for tamper in [
        "UPDATE watch_roots SET volume_uuid = 'another-history'",
        "UPDATE watch_roots SET full_scan_at = full_scan_at - 8 * 86400",
    ] {
        w.library.stop_watching();
        let before = w.test.db.watch_root(&root).unwrap().unwrap();
        w.test.db.with(|conn| Ok(conn.execute(tamper, [])?)).unwrap();
        fs::remove_file(w.test.root.join("a.jpg")).unwrap();
        w.test.write("b.jpg", &fixture("images/normal2.jpg"));
        w.library.start_watching();
        w.wait("the full scan", || w.id("b.jpg").is_some() && w.id("a.jpg").is_none());
        w.caught_up();
        w.restart();
        let after = w.test.db.watch_root(&root).unwrap().unwrap();
        assert!(after.full_scan_at >= before.full_scan_at, "{tamper}");
        assert_ne!(after.volume_uuid.as_deref(), Some("another-history"));
        fs::remove_file(w.test.root.join("b.jpg")).unwrap();
        w.test.write("a.jpg", &fixture("images/normal.jpg"));
        w.wait("live changes after the scan", || {
            w.id("a.jpg").is_some() && w.id("b.jpg").is_none()
        });
    }
}

/// An unplugged drive: its folder disappears. Rows stay, shown offline, and come back when it returns.
#[test]
fn an_unreachable_root_keeps_its_rows_offline_until_it_returns() {
    let test = TestLibrary::new();
    test.write("a.jpg", &fixture("images/normal.jpg"));
    test.write("b.jpg", &fixture("images/normal2.jpg"));
    let w = Watching::start(test, false);
    let offline = || -> i64 {
        w.test
            .db
            .with(|conn| Ok(conn.query_row("SELECT count(*) FROM assets WHERE offline = 1", [], |row| row.get(0))?))
            .unwrap()
    };
    let away = w.test.dir.path().join("unplugged");
    fs::rename(&w.test.root, &away).unwrap();
    w.wait("the root to be given up", || {
        w.library.index_status().unwrap().watching.is_empty() && offline() == 2
    });
    assert_eq!(w.test.count(), 2, "an unreachable root deletes nothing");
    assert_eq!(w.library.index_status().unwrap().offline_roots.len(), 1);

    fs::remove_file(away.join("b.jpg")).unwrap();
    fs::rename(&away, &w.test.root).unwrap();
    w.wait("the root to be watched again", || {
        !w.library.index_status().unwrap().watching.is_empty() && offline() == 0 && w.test.count() == 1
    });
    assert!(w.id("a.jpg").is_some());
}

fn hdiutil(arguments: &[&str]) {
    let status = Command::new("/usr/bin/hdiutil").args(arguments).status().unwrap();
    assert!(status.success(), "hdiutil {arguments:?}");
}

/// What macOS really does on exFAT, checked on a disk image: the event history survives an app restart while
/// the volume stays mounted (replay, no scan), but every mount starts a new history (full scan).
/// `KHO_ANH_WATCH_EXFAT_IMAGE` is the image, `KHO_ANH_WATCH_EXFAT_MOUNT` an empty folder to mount it on.
#[test]
#[ignore = "needs an exFAT disk image, see the comment"]
fn an_exfat_volume_replays_within_a_mount_and_is_scanned_in_full_after_a_remount() {
    let image = std::env::var("KHO_ANH_WATCH_EXFAT_IMAGE").expect("KHO_ANH_WATCH_EXFAT_IMAGE");
    let mount = std::env::var("KHO_ANH_WATCH_EXFAT_MOUNT").expect("KHO_ANH_WATCH_EXFAT_MOUNT");
    hdiutil(&["attach", &image, "-mountpoint", &mount]);
    let mut test = TestLibrary::new();
    test.root = Path::new(&mount).join("photos");
    let _ = fs::remove_dir_all(&test.root);
    fs::create_dir_all(&test.root).unwrap();
    let root = test.root.to_str().unwrap().to_string();
    test.db.set_roots(std::slice::from_ref(&root)).unwrap();
    test.write("a.jpg", &fixture("images/normal.jpg"));

    let w = Watching::start(test, false);
    let first_scan = w.library.index_status().unwrap().last_indexed_at.unwrap();
    assert!(w.id("a.jpg").is_some());
    w.library.stop_watching();
    let first = w.test.db.watch_root(&root).unwrap().unwrap();
    assert!(
        first.volume_uuid.is_some(),
        "a normally mounted exFAT volume has a history id"
    );

    fs::remove_file(w.test.root.join("a.jpg")).unwrap();
    w.test.write("2024/b.jpg", &fixture("images/normal2.jpg"));
    std::thread::sleep(Duration::from_millis(1100));
    w.library.start_watching();
    w.wait("the replay on exFAT", || {
        w.id("2024/b.jpg").is_some() && w.id("a.jpg").is_none()
    });
    w.caught_up();
    assert_eq!(
        w.library.index_status().unwrap().last_indexed_at.unwrap(),
        first_scan,
        "replayed, not scanned"
    );

    w.library.stop_watching();
    w.test.write("2024/c.jpg", &fixture("images/normal.jpg"));
    fs::remove_file(w.test.root.join("2024/b.jpg")).unwrap();
    hdiutil(&["detach", &mount]);
    hdiutil(&["attach", &image, "-mountpoint", &mount]);
    std::thread::sleep(Duration::from_millis(1100));
    w.library.start_watching();
    w.wait("the full scan after the remount", || {
        w.id("2024/c.jpg").is_some() && w.id("2024/b.jpg").is_none()
    });
    w.caught_up();
    w.library.stop_watching();
    let second = w.test.db.watch_root(&root).unwrap().unwrap();
    assert_ne!(second.volume_uuid, first.volume_uuid, "a remount starts a new history");
    assert_ne!(w.library.index_status().unwrap().last_indexed_at.unwrap(), first_scan);

    // Plugged out and back in while the app runs.
    w.library.start_watching();
    w.caught_up();
    hdiutil(&["detach", &mount, "-force"]);
    w.wait("the unplugged volume", || {
        w.library.index_status().unwrap().watching.is_empty()
    });
    assert_eq!(w.test.count(), 1);
    hdiutil(&["attach", &image, "-mountpoint", &mount]);
    w.wait("the volume to be watched again", || {
        !w.library.index_status().unwrap().watching.is_empty()
    });
    w.caught_up();
    w.test.write("2024/d.jpg", &fixture("images/normal2.jpg"));
    w.wait("live changes after plugging back in", || w.id("2024/d.jpg").is_some());
    w.library.stop_watching();
    hdiutil(&["detach", &mount]);
}
