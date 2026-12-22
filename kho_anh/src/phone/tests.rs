use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

use chrono::{Local, NaiveDateTime, TimeZone};
use kho_anh_iphone::{DeviceItem, ImportStage, ItemKind, PhoneDevice, PhoneError, PhoneSource, TAKEN_AT_FORMAT};
use kho_anh_ml::Backend;

use super::ImportStatus;
use crate::{
    library::Library,
    ml::MlEngine,
    scan::tests::{FIXTURES, TestLibrary},
};

const DEVICE_ID: &str = "fake-phone";

/// Stops the first download until the test lets it go on.
struct Pause {
    reached: Sender<()>,
    resume: Receiver<()>,
}

/// A phone made of byte vectors.
#[derive(Default)]
struct FakePhone {
    files: Vec<(DeviceItem, Vec<u8>)>,
    pause: Mutex<Option<Pause>>,
    downloads: AtomicUsize,
    /// Names of files that arrive one byte short.
    truncated: Vec<String>,
}

impl FakePhone {
    fn add(&mut self, name: &str, taken_at: &str, bytes: &[u8]) {
        let local = NaiveDateTime::parse_from_str(taken_at, TAKEN_AT_FORMAT).unwrap();
        self.files.push((
            DeviceItem {
                id: self.files.len() as u64 + 1,
                name: name.to_string(),
                size: bytes.len() as u64,
                created: Some(Local.from_local_datetime(&local).unwrap().timestamp()),
                modified: None,
                uti: None,
                folder: "DCIM/100APPLE".to_string(),
                kind: ItemKind::from_name(name),
                sidecar_of: None,
                paired_raw: None,
            },
            bytes.to_vec(),
        ));
    }
}

impl PhoneSource for FakePhone {
    fn devices(&self) -> Result<Vec<PhoneDevice>, PhoneError> {
        Ok(vec![PhoneDevice {
            id: DEVICE_ID.to_string(),
            name: "Test iPhone".to_string(),
            locked: false,
            ready: true,
            item_count: Some(self.files.len()),
            icloud_photos_enabled: false,
        }])
    }

    fn list_items(&self, _: &str, _: &AtomicBool) -> Result<Vec<DeviceItem>, PhoneError> {
        Ok(self.files.iter().map(|(item, _)| item.clone()).collect())
    }

    fn download(
        &self,
        _: &str,
        item: &DeviceItem,
        directory: &Path,
        _: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<PathBuf, PhoneError> {
        self.downloads.fetch_add(1, Ordering::SeqCst);
        let (_, bytes) = self.files.iter().find(|(file, _)| file.id == item.id).unwrap();
        let path = directory.join(&item.name);
        let cut = usize::from(self.truncated.contains(&item.name));
        fs::write(&path, &bytes[..bytes.len() - cut]).unwrap();
        progress(bytes.len() as u64);
        if let Some(pause) = self.pause.lock().unwrap().take() {
            pause.reached.send(()).unwrap();
            pause.resume.recv().unwrap();
        }
        Ok(path)
    }
}

struct Setup {
    test: TestLibrary,
    library: Arc<Library>,
    phone: Arc<FakePhone>,
    statuses: Arc<Mutex<Vec<ImportStatus>>>,
}

fn fixture(name: &str) -> Vec<u8> {
    fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

/// A library with one root, the fake phone plugged in, and every `import-status` recorded.
fn setup(test: TestLibrary, phone: FakePhone) -> Setup {
    let data = test.dir.path().join("data");
    let ml = MlEngine::new(test.dir.path().join("no-models"), Backend::Cpu);
    let library = Arc::new(Library::open_with(&data, &test.dir.path().join("cache"), ml).unwrap());
    let phone = Arc::new(phone);
    library.phone.set_source(Arc::clone(&phone) as _);
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&statuses);
    library
        .phone
        .set_listener(Box::new(move |status| recorded.lock().unwrap().push(status.clone())));
    Setup {
        test,
        library,
        phone,
        statuses,
    }
}

fn wait_until_idle(library: &Library) -> ImportStatus {
    let started = Instant::now();
    loop {
        let status = library.phone.status();
        if !status.running {
            return status;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "the import never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn row<T: rusqlite::types::FromSql>(setup: &Setup, column: &str, path: &Path) -> T {
    let sql = format!("SELECT {column} FROM assets WHERE path = ?");
    setup
        .library
        .db
        .with(|conn| Ok(conn.query_row(&sql, [path.to_str().unwrap()], |row| row.get(0))?))
        .unwrap()
}

#[test]
fn import_indexes_the_placed_files_and_undo_takes_them_back() {
    let test = TestLibrary::new();
    let known = fixture("images/normal.jpg");
    test.write("old/IMG_0001.JPG", &known);
    test.scan();
    let mut phone = FakePhone::default();
    phone.add("IMG_0001.JPG", "2024-03-05T10:00:00", &known);
    phone.add(
        "IMG_0002.JPG",
        "2024-03-05T11:00:00",
        &crate::scan::tests::jpeg_with_exif(),
    );
    phone.add("IMG_0003.HEIC", "2024-04-01T08:00:00", &fixture("heic/small.heic"));
    let s = setup(test, phone);
    let root = s.test.root.clone();

    let plan = s.library.plan_import(DEVICE_ID, None).unwrap();
    assert_eq!((plan.total, plan.new_items, plan.already_in_library), (3, 2, 1));
    assert_eq!(plan.destination, root.to_str().unwrap());
    assert_eq!(s.phone.downloads.load(Ordering::SeqCst), 0);

    s.library.start_import(DEVICE_ID.to_string(), None).unwrap();
    let status = wait_until_idle(&s.library);
    assert_eq!(status.stage, ImportStage::Idle);
    assert_eq!((status.done, status.total), (2, 2));
    assert_eq!(status.errors, Vec::<String>::new());
    let import_id = status.last_import_id.unwrap();

    // The EXIF date of IMG_0002 (2021-07-04) wins over the device date.
    let photo = root.join("2021/07/IMG_0002.JPG");
    let heic = root.join("2024/04/IMG_0003.HEIC");
    assert!(photo.is_file() && heic.is_file());
    assert_eq!(s.test.count(), 3);
    assert_eq!(row::<String>(&s, "taken_at", &photo), "2021-07-04T09:08:07");
    assert_eq!(row::<String>(&s, "model", &photo), "iPhone 13");
    assert_eq!(row::<i64>(&s, "thumb_ok", &photo), 1);
    let hash: String = row(&s, "blake3", &heic);
    assert!(s.library.db.has_blake3(&hash).unwrap());

    let seen = s.statuses.lock().unwrap().clone();
    assert!(seen.iter().any(|status| status.stage == ImportStage::Copying));
    assert!(
        seen.iter()
            .any(|status| status.running && status.stage == ImportStage::Indexing)
    );
    assert_eq!(seen.last(), Some(&status));
    assert_eq!(seen.iter().filter(|status| !status.running).count(), 1);
    assert_eq!(s.library.phone.status(), status, "the last run stays readable");

    let history = s.library.import_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(
        (history[0].id, history[0].file_count, history[0].undone),
        (import_id, 2, false)
    );
    assert_eq!(history[0].device_name, "Test iPhone");
    assert_eq!(s.library.plan_import(DEVICE_ID, None).unwrap().new_items, 0);

    let report = s
        .library
        .undo_import_with(import_id, &mut |path| fs::remove_file(path))
        .unwrap();
    assert_eq!((report.moved, report.errors.len()), (2, 0));
    assert!(!photo.exists() && !heic.exists());
    assert_eq!(s.test.count(), 1);
    assert!(s.library.import_history().unwrap()[0].undone);
    s.library
        .undo_import_with(import_id, &mut |path| fs::remove_file(path))
        .unwrap_err();
    assert_eq!(s.library.plan_import(DEVICE_ID, None).unwrap().new_items, 2);
}

#[test]
fn cancelled_import_keeps_and_indexes_what_was_placed() {
    let mut phone = FakePhone::default();
    for number in 1..=3 {
        let bytes = format!("not a real picture {number}");
        // Different capture seconds: the same second and byte size would count as the same picture.
        let taken_at = format!("2024-03-05T10:00:0{number}");
        phone.add(&format!("IMG_000{number}.JPG"), &taken_at, bytes.as_bytes());
    }
    let (reached, at_first_download) = channel();
    let (go_on, resume) = channel();
    *phone.pause.lock().unwrap() = Some(Pause { reached, resume });
    let s = setup(TestLibrary::new(), phone);

    s.library.start_import(DEVICE_ID.to_string(), None).unwrap();
    at_first_download.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(s.library.phone.status().running);
    let second = s.library.start_import(DEVICE_ID.to_string(), None).unwrap_err();
    assert!(second.to_string().contains("Đang nhập ảnh"), "{second}");
    s.library
        .undo_import_with(1, &mut |path| fs::remove_file(path))
        .unwrap_err();
    s.library.phone.cancel();
    go_on.send(()).unwrap();

    let status = wait_until_idle(&s.library);
    assert_eq!((status.done, status.total), (1, 3));
    assert_eq!(status.errors, Vec::<String>::new());
    assert_eq!(s.phone.downloads.load(Ordering::SeqCst), 1);
    assert!(s.test.root.join("2024/03/IMG_0001.JPG").is_file());
    assert_eq!(s.test.count(), 1);
    assert_eq!(s.library.import_history().unwrap()[0].file_count, 1);

    // The next run starts clean and brings the rest.
    s.library.start_import(DEVICE_ID.to_string(), None).unwrap();
    let status = wait_until_idle(&s.library);
    assert_eq!((status.done, status.total), (2, 2));
    assert_eq!(s.test.count(), 3);
    assert_eq!(s.library.import_history().unwrap().len(), 2);
}

#[test]
fn destination_must_be_inside_a_library_root() {
    let mut phone = FakePhone::default();
    phone.add("IMG_0001.JPG", "2024-03-05T10:00:00", b"picture");
    let s = setup(TestLibrary::new(), phone);
    let root = s.test.root.to_str().unwrap().to_string();
    let outside = s.test.dir.path().join("elsewhere");
    fs::create_dir_all(&outside).unwrap();

    for refused in [
        outside.to_str().unwrap().to_string(),
        format!("{root}-other"),
        format!("{root}/../elsewhere"),
        format!("{root}/.hidden"),
        "relative/folder".to_string(),
    ] {
        let error = s
            .library
            .plan_import(DEVICE_ID, Some(&refused))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("Thư mục đích phải nằm trong một thư mục thư viện"),
            "{error}"
        );
        s.library
            .start_import(DEVICE_ID.to_string(), Some(&refused))
            .unwrap_err();
    }
    assert!(!s.library.phone.status().running);
    assert_eq!(s.phone.downloads.load(Ordering::SeqCst), 0);
    assert!(fs::read_dir(&outside).unwrap().next().is_none());

    // A folder inside the root is fine, also with a trailing slash, and its history is found again.
    let inside = format!("{root}/Điện thoại");
    assert_eq!(s.library.import_target(Some(&root)).unwrap().destination, s.test.root);
    assert_eq!(
        s.library
            .plan_import(DEVICE_ID, Some(&format!("{inside}/")))
            .unwrap()
            .destination,
        inside
    );
    s.library.start_import(DEVICE_ID.to_string(), Some(&inside)).unwrap();
    let status = wait_until_idle(&s.library);
    assert_eq!((status.done, status.errors.len()), (1, 0));
    assert!(Path::new(&inside).join("2024/03/IMG_0001.JPG").is_file());
    assert_eq!(s.test.count(), 1);
    assert_eq!(s.library.import_history().unwrap().len(), 1);
}

#[test]
fn import_needs_a_reachable_library_root() {
    let s = setup(TestLibrary::new(), FakePhone::default());
    fs::remove_dir(&s.test.root).unwrap();
    let error = s.library.plan_import(DEVICE_ID, None).unwrap_err().to_string();
    assert!(error.contains("ổ đĩa chưa được cắm"), "{error}");
    s.library.db.set_roots(&[]).unwrap();
    let error = s.library.plan_import(DEVICE_ID, None).unwrap_err().to_string();
    assert!(error.contains("Chưa có thư mục thư viện"), "{error}");
}

#[test]
fn file_errors_reach_the_ui_in_vietnamese_with_the_file_name() {
    let mut phone = FakePhone::default();
    phone.add("IMG_0001.JPG", "2024-03-05T10:00:00", b"arrives whole");
    phone.add("IMG_0002.JPG", "2024-03-05T10:00:01", b"arrives one byte short");
    phone.truncated.push("IMG_0002.JPG".to_string());
    let s = setup(TestLibrary::new(), phone);
    s.library.start_import(DEVICE_ID.to_string(), None).unwrap();
    let status = wait_until_idle(&s.library);
    assert_eq!((status.done, status.total), (2, 2));
    assert_eq!(
        status.errors,
        ["IMG_0002.JPG: tải về không đủ dung lượng, sẽ nhập lại ở lần sau"]
    );
    let sent = s.statuses.lock().unwrap().last().unwrap().clone();
    assert_eq!(
        serde_json::to_value(&sent).unwrap()["errors"][0],
        status.errors[0].as_str()
    );

    // Undo leaves a picture edited after the import where it is, and says so.
    let placed = s.test.root.join("2024/03/IMG_0001.JPG");
    fs::write(&placed, b"edited since").unwrap();
    let id = status.last_import_id.unwrap();
    let result = s
        .library
        .undo_import_with(id, &mut |path| fs::remove_file(path))
        .unwrap();
    assert_eq!(result.moved, 0);
    assert_eq!(
        result.errors,
        ["IMG_0001.JPG: tệp đã bị sửa sau khi nhập nên được giữ nguyên"]
    );
    assert!(placed.is_file());
}
