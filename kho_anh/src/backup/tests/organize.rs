//! The backup follows files the organizer moves, so a full restore recreates the library as it is now.

use std::{fs, path::Path, sync::Arc};

use kho_anh_backup::{FileState, SecretStore};

use super::{BackupState, Setup, backup_and_wait, error_of, restore_and_wait, setup, wait_for};
use crate::{
    cleanup::types::{OrganizeLayout, OrganizeOptions},
    library::Library,
};

const INBOX: &str = "inbox/IMG_20210704_090807.jpg";
const DATED: &str = "2021/07/IMG_20210704_090807.jpg";

fn organize(library: &Arc<Library>) {
    let options = OrganizeOptions {
        layout: OrganizeLayout::YearMonth,
        root: None,
        undated_folder: "Undated".to_string(),
        include_videos: false,
    };
    assert_eq!(library.organize_plan(&options).unwrap().to_move, 1);
    library.organize_apply().unwrap();
    wait_for("organizing", || !library.cleanup_status().unwrap().running);
}

fn backed_up_inbox() -> (Setup, i64, String) {
    let s = setup();
    s.test.copy_fixture("images/normal.jpg", INBOX);
    s.test.write("keep/clip.mov", b"stays where it is");
    s.test.scan();
    let id = s.test.id_of(INBOX);
    s.library.backup_set_client("test-client", "test-secret").unwrap();
    s.library.backup_sign_in().unwrap();
    let code = s.library.backup_create_key().unwrap();
    assert_eq!(backup_and_wait(&s.library).uploaded, 2);
    assert_eq!(s.fake.objects().len(), 2);
    (s, id, code)
}

/// Every file below `root`, relative and sorted.
fn files_in(root: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                found.push(path.strip_prefix(root).unwrap().to_string_lossy().into_owned());
            }
        }
    }
    let mut found = Vec::new();
    walk(root, root, &mut found);
    found.sort();
    found
}

fn restore_all(s: &Setup, name: &str) -> Vec<String> {
    let target = s.test.dir.path().join(name);
    let status = restore_and_wait(&s.library, &target, None);
    assert_eq!(status.errors, Vec::<String>::new());
    files_in(&target)
}

/// Makes `path` unreadable for one backup run: a run that wanted its content would fail the file.
fn backup_without_reading(s: &Setup, path: &Path) {
    let mode = fs::metadata(path).unwrap().permissions();
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    let objects = s.fake.count("POST", "/upload/");
    let status = backup_and_wait(&s.library);
    fs::set_permissions(path, mode).unwrap();
    assert_eq!((status.uploaded, status.failed, status.last_error), (2, 0, None));
    assert_eq!(s.fake.objects().len(), 2, "no photo is uploaded again");
    // The manifest and the database snapshot, nothing else.
    assert_eq!(s.fake.count("POST", "/upload/") - objects, 2);
}

#[test]
fn an_organized_library_restores_under_its_new_paths_and_undo_brings_the_old_ones_back() {
    let (s, id, _) = backed_up_inbox();
    let library = &s.library;
    organize(library);
    let dated = s.test.root.join(DATED);
    assert!(dated.is_file());
    assert_eq!(library.asset_detail(id).unwrap().backup_state, BackupState::Uploaded);
    let engine = library.backup.engine(&library.db).unwrap();
    assert_eq!(engine.state().file(DATED).unwrap().unwrap().state, FileState::Uploaded);
    assert_eq!(engine.state().file(INBOX).unwrap(), None);

    backup_without_reading(&s, &dated);
    assert_eq!(restore_all(&s, "restored-organized"), [DATED, "keep/clip.mov"]);

    let run = library.organize_history().unwrap()[0].id;
    let undone = library.organize_undo(run).unwrap();
    assert_eq!((undone.moved, undone.errors.len()), (1, 0));
    assert_eq!(library.asset_detail(id).unwrap().backup_state, BackupState::Uploaded);
    backup_without_reading(&s, &s.test.root.join(INBOX));
    assert_eq!(restore_all(&s, "restored-undone"), [INBOX, "keep/clip.mov"]);

    // A backup and the organizer never run together.
    library.begin_organize("moving").unwrap();
    assert!(error_of(library.start_backup()).contains("sắp xếp"));
    assert!(!library.backup.is_running());
}

/// The key is gone (Keychain item removed), so no engine can be built, yet the state database still follows
/// the organizer; once the key is back the backup lists the new path only.
#[test]
fn moves_are_recorded_even_when_backup_cannot_run() {
    let (s, _, code) = backed_up_inbox();
    let library = &s.library;
    s.secrets.delete(kho_anh_backup::ACCOUNT_BACKUP_KEY).unwrap();
    library.backup.forget_clients();
    assert!(library.backup.engine(&library.db).is_err());

    organize(library);
    library.backup_import_key(&code).unwrap();
    backup_without_reading(&s, &s.test.root.join(DATED));
    assert_eq!(restore_all(&s, "restored"), [DATED, "keep/clip.mov"]);
}
