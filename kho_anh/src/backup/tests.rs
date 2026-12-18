use std::{
    fs, io,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use kho_anh_backup::{
    ACCOUNT_CLIENT_SECRET, ACCOUNT_REFRESH_TOKEN, BackupKey, Endpoints, MemorySecretStore, SecretStore,
};
use kho_anh_ml::Backend;

use self::fake::FakeDrive;
use super::{BackupService, BackupState, BackupStatus, BrowserOpener, Stage};
use crate::{library::Library, ml::MlEngine, scan::tests::TestLibrary};

// The fake Google OAuth and Drive server is the one `kho_anh_backup` tests itself against; that crate does not
// export it, so its source is compiled into these tests.
#[path = "../../../kho_anh_backup/tests/integration/fake/mod.rs"]
#[expect(
    dead_code,
    clippy::string_slice,
    reason = "test server written for another crate's tests; only part of it is used here"
)]
mod fake;

/// The fake server calls this at the root of the crate it is compiled into.
pub(crate) fn md5_hex(data: &[u8]) -> String {
    use std::fmt::Write;

    use md5::Digest;
    md5::Md5::digest(data).iter().fold(String::new(), |mut hex, byte| {
        write!(hex, "{byte:02x}").unwrap();
        hex
    })
}

/// Plays the browser: "consents" at the fake Google, then follows the redirect to the loopback listener.
fn consenting_browser(fake: Arc<FakeDrive>) -> BrowserOpener {
    let sign_ins = AtomicUsize::new(0);
    Box::new(move |url| {
        let url = url::Url::parse(url).map_err(io::Error::other)?;
        let param = |name: &str| {
            url.query_pairs()
                .find(|(key, _)| key == name)
                .map_or_else(String::new, |(_, value)| value.into_owned())
        };
        let code = format!("code-{}", sign_ins.fetch_add(1, Ordering::SeqCst));
        fake.issue_code(&code, &param("code_challenge"));
        let callback = format!(
            "{}/?state={}&code={code}&scope=drive.file",
            param("redirect_uri"),
            param("state")
        );
        thread::spawn(move || ureq::get(&callback).call().map(|response| response.status().as_u16()));
        Ok(())
    })
}

struct Setup {
    test: TestLibrary,
    fake: Arc<FakeDrive>,
    secrets: Arc<MemorySecretStore>,
    library: Arc<Library>,
    statuses: Arc<Mutex<Vec<BackupStatus>>>,
}

fn setup() -> Setup {
    let test = TestLibrary::new();
    let fake = Arc::new(FakeDrive::start());
    let secrets = Arc::new(MemorySecretStore::new());
    let (data, cache) = (test.dir.path().join("data"), test.dir.path().join("cache"));
    let backup = BackupService::new(
        &data,
        &cache,
        Arc::clone(&secrets) as _,
        Endpoints::with_base(&fake.base_url),
        consenting_browser(Arc::clone(&fake)),
    );
    let ml = MlEngine::new(test.dir.path().join("no-models"), Backend::Cpu);
    let library = Arc::new(Library::open_with_backup(&data, &cache, ml, backup).unwrap());
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&statuses);
    library
        .backup
        .status
        .set_listener(Box::new(move |status| recorded.lock().unwrap().push(status.clone())));
    Setup {
        test,
        fake,
        secrets,
        library,
        statuses,
    }
}

fn wait_for(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(60), "{what} never finished");
        thread::sleep(Duration::from_millis(10));
    }
}

fn backup_and_wait(library: &Arc<Library>) -> BackupStatus {
    library.start_backup().unwrap();
    wait_for("the backup", || !library.backup.status.get().running);
    library.backup.status.get()
}

fn restore_and_wait(library: &Arc<Library>, target: &Path, ids: Option<&[i64]>) -> super::RestoreStatus {
    library.start_restore(target.to_str().unwrap(), ids).unwrap();
    wait_for("the restore", || !library.backup.restore_status.get().running);
    library.backup.restore_status.get()
}

fn error_of<T: std::fmt::Debug>(result: crate::error::KhoResult<T>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn set_up_back_up_restore_and_sign_out() {
    let s = setup();
    let library = &s.library;
    let photo = s.test.copy_fixture("images/normal.jpg", "2021/photo.jpg");
    s.test.write("2022/Đà Nẵng/clip.mov", b"not really a video");
    s.test.scan();
    let photo_id = s.test.id_of("2021/photo.jpg");

    // Nothing is set up: no key, no account, and a backup cannot start.
    let config = library.backup_config().unwrap();
    assert!(!config.client_id_set && !config.has_key && !config.enabled && config.account.is_none());
    assert_eq!(config.folder_name, "Kho Anh Backup");
    assert!(error_of(library.start_backup()).contains("OAuth client"));
    assert_eq!(library.asset_detail(photo_id).unwrap().backup_state, BackupState::None);

    // OAuth client: the id goes to the settings, the secret to the secret store.
    library.backup_set_client(" test-client ", "test-secret").unwrap();
    assert!(library.backup_config().unwrap().client_id_set);
    assert_eq!(
        s.secrets.get(ACCOUNT_CLIENT_SECRET).unwrap().as_deref(),
        Some("test-secret")
    );
    assert!(error_of(library.start_backup()).contains("đăng nhập"));

    assert_eq!(library.backup_sign_in().unwrap(), "owner@example.com");
    assert_eq!(
        library.backup_config().unwrap().account.as_deref(),
        Some("owner@example.com")
    );
    assert!(s.secrets.get(ACCOUNT_REFRESH_TOKEN).unwrap().is_some());
    assert_eq!(library.backup.status.get().drive_limit_bytes, Some(214_748_364_800));
    assert!(error_of(library.start_backup()).contains("khoá mã hoá"));

    // The recovery code is handed out once.
    let recovery_code = library.backup_create_key().unwrap();
    assert!(recovery_code.starts_with("AGE-SECRET-KEY-1"));
    assert!(error_of(library.backup_create_key()).contains("đã có khoá"));
    assert!(library.backup_config().unwrap().has_key);
    library.backup_import_key(&recovery_code.to_lowercase()).unwrap();
    assert!(error_of(library.backup_import_key("AGE-SECRET-KEY-1NOPE")).contains("không hợp lệ"));
    let other_key = BackupKey::generate().recovery_code();
    assert!(error_of(library.backup_import_key(&other_key)).contains("khoá mã hoá khác"));

    library.backup_set_options(false, true, Some(50_000)).unwrap();
    let config = library.backup_config().unwrap();
    assert_eq!(
        (config.enabled, config.auto_backup, config.bandwidth_limit_kbps),
        (false, true, Some(50_000))
    );
    library.maybe_auto_backup();
    assert!(!library.backup.status.get().running, "automatic backup needs `enabled`");

    // A run started by hand turns backup on and uploads both files, the manifest and the database snapshot.
    let status = backup_and_wait(library);
    assert_eq!(status.stage, Stage::Idle);
    assert_eq!(
        (status.uploaded, status.pending, status.failed, status.total),
        (2, 0, 0, 2)
    );
    assert_eq!(status.uploaded_bytes, status.total_bytes);
    assert_eq!(status.last_error, None);
    assert!(status.last_backup_at.is_some());
    assert_eq!(status.drive_used_bytes, Some(1_048_576));
    assert!(library.backup_config().unwrap().enabled);
    assert_eq!(s.fake.objects().len(), 2);
    assert_eq!(s.fake.files_in("db").len(), 1);
    assert_eq!(s.fake.files_in("manifests").len(), 1);
    let seen = s.statuses.lock().unwrap().clone();
    assert!(seen.iter().any(|status| status.running));
    assert_eq!(
        seen.iter()
            .rev()
            .find(|status| !status.running)
            .map(|status| status.uploaded),
        Some(2)
    );
    assert_eq!(
        library.asset_detail(photo_id).unwrap().backup_state,
        BackupState::Uploaded
    );

    // A new file is pending until the automatic backup after the next index run has taken it.
    s.test.write("2023/new.jpg", b"a later picture");
    s.test.scan();
    let new_id = s.test.id_of("2023/new.jpg");
    assert_eq!(library.asset_detail(new_id).unwrap().backup_state, BackupState::Pending);
    library.maybe_auto_backup();
    wait_for("the automatic backup", || {
        let status = library.backup.status.get();
        !status.running && status.uploaded == 3
    });
    assert_eq!(
        library.asset_detail(new_id).unwrap().backup_state,
        BackupState::Uploaded
    );
    assert_eq!(s.fake.objects().len(), 3);

    // Restore everything into a new folder, then one asset into another.
    let everything = s.test.dir.path().join("restored");
    let status = restore_and_wait(library, &everything, None);
    assert_eq!((status.done, status.total, status.errors.len()), (3, 3, 0));
    assert_eq!(
        fs::read(everything.join("2021/photo.jpg")).unwrap(),
        fs::read(&photo).unwrap()
    );
    assert_eq!(
        fs::read(everything.join("2022/Đà Nẵng/clip.mov")).unwrap(),
        b"not really a video"
    );
    let one = s.test.dir.path().join("one");
    fs::create_dir_all(&one).unwrap();
    let status = restore_and_wait(library, &one, Some(&[new_id]));
    assert_eq!((status.done, status.total, status.errors.len()), (1, 1, 0));
    assert_eq!(fs::read(one.join("2023/new.jpg")).unwrap(), b"a later picture");
    assert!(!one.join("2021").exists());

    // A restore never writes into the library, around it, or into a folder that holds something.
    let root = s.test.root.to_str().unwrap();
    let refused = [
        root.to_string(),
        format!("{root}/2021"),
        format!("{root}/brand-new"),
        s.test.dir.path().to_str().unwrap().to_string(),
        everything.to_str().unwrap().to_string(),
        "relative/folder".to_string(),
    ];
    for target in &refused {
        let error = error_of(library.start_restore(target, None));
        assert!(error.contains("hư mục"), "{target}: {error}");
    }
    assert!(!s.test.root.join("brand-new").exists());
    assert!(!library.backup.restore_status.get().running);

    // Signing out forgets the account and the refresh token; the key and the client stay.
    library.backup_sign_out().unwrap();
    let config = library.backup_config().unwrap();
    assert!(config.account.is_none() && config.has_key && config.client_id_set);
    assert!(s.secrets.get(ACCOUNT_REFRESH_TOKEN).unwrap().is_none());
    assert_eq!(library.backup.status.get().drive_used_bytes, None);
    assert!(error_of(library.start_backup()).contains("đăng nhập"));
    assert!(error_of(library.start_restore(one.to_str().unwrap(), None)).contains("hư mục"));
}

#[test]
fn a_revoked_sign_in_ends_the_run_with_a_message_and_asks_to_sign_in_again() {
    let s = setup();
    let library = &s.library;
    s.test.write("2021/photo.jpg", b"picture");
    s.test.scan();
    library.backup_set_client("test-client", "test-secret").unwrap();
    library.backup_sign_in().unwrap();
    library.backup_create_key().unwrap();
    s.fake.revoke_refresh_tokens();
    s.fake.expire_access_tokens();

    let status = backup_and_wait(library);
    let error = status.last_error.unwrap();
    assert!(error.contains("đăng nhập lại"), "{error}");
    assert_eq!((status.uploaded, status.pending), (0, 1));
    assert!(library.backup_config().unwrap().account.is_none());

    // Another client id also ends the sign-in: the old refresh token is of no use to it.
    library.backup_sign_in().unwrap();
    library.backup_set_client("another-client", "another-secret").unwrap();
    assert!(library.backup_config().unwrap().account.is_none());
    assert!(s.secrets.get(ACCOUNT_REFRESH_TOKEN).unwrap().is_none());
}

#[test]
fn a_library_without_backup_reads_as_not_set_up() {
    let test = TestLibrary::new();
    let ml = MlEngine::new(test.dir.path().join("no-models"), Backend::Cpu);
    let library =
        Arc::new(Library::open_with(&test.dir.path().join("data"), &test.dir.path().join("cache"), ml).unwrap());
    library.init_backup();
    library.maybe_auto_backup();
    assert_eq!(library.backup_status().unwrap(), BackupStatus::default());
    assert_eq!(library.backup.restore_status.get(), super::RestoreStatus::default());
    assert!(error_of(library.backup_sign_in()).contains("OAuth client"));
    library.backup_sign_out().unwrap();
}

/// Organizing moves a file that is already on Drive: its new name is recorded as uploaded at once, and the
/// next run neither uploads nor reads it again.
#[test]
fn a_file_moved_by_the_organizer_keeps_its_backup() {
    use crate::cleanup::types::{OrganizeLayout, OrganizeOptions};

    let s = setup();
    let library = &s.library;
    s.test
        .copy_fixture("images/normal.jpg", "inbox/IMG_20210704_090807.jpg");
    s.test.scan();
    let id = s.test.id_of("inbox/IMG_20210704_090807.jpg");
    library.backup_set_client("test-client", "test-secret").unwrap();
    library.backup_sign_in().unwrap();
    library.backup_create_key().unwrap();
    assert_eq!(backup_and_wait(library).uploaded, 1);
    assert_eq!(s.fake.objects().len(), 1);

    let options = OrganizeOptions {
        layout: OrganizeLayout::YearMonth,
        root: None,
        undated_folder: "Undated".to_string(),
        include_videos: true,
    };
    assert_eq!(library.organize_plan(&options).unwrap().to_move, 1);
    library.organize_apply().unwrap();
    wait_for("organizing", || !library.cleanup_status().unwrap().running);
    assert!(s.test.root.join("2021/07/IMG_20210704_090807.jpg").is_file());
    assert_eq!(library.asset_detail(id).unwrap().backup_state, BackupState::Uploaded);
    let engine = library.backup.engine(&library.db).unwrap();
    let moved = engine.state().file("2021/07/IMG_20210704_090807.jpg").unwrap().unwrap();
    assert_eq!(moved.state, kho_anh_backup::FileState::Uploaded);

    // Unreadable now: a run that wanted its content would fail the file.
    let path = s.test.root.join("2021/07/IMG_20210704_090807.jpg");
    let mode = fs::metadata(&path).unwrap().permissions();
    fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    let status = backup_and_wait(library);
    fs::set_permissions(&path, mode).unwrap();
    assert_eq!((status.uploaded, status.failed, status.last_error), (1, 0, None));
    assert_eq!(s.fake.objects().len(), 1);

    // A backup and the organizer never run together.
    library.begin_organize("moving").unwrap();
    assert!(error_of(library.start_backup()).contains("sắp xếp"));
    assert!(!library.backup.is_running());
}
