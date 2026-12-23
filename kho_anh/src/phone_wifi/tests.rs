use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use kho_anh_ml::Backend;

use super::WifiStatus;
use crate::{
    db::WifiSettings,
    library::Library,
    ml::MlEngine,
    model::LibraryChanged,
    scan::tests::{FIXTURES, TestLibrary},
};

const EMAIL: &str = "owner@example.com";
const PASSWORD: &str = "dummy test password";
const CREATED: &str = "2024-03-05T03:00:00.000Z";
const BOUNDARY: &str = "kho-anh-test-boundary";

struct Setup {
    test: TestLibrary,
    library: Arc<Library>,
    changes: Arc<Mutex<Vec<LibraryChanged>>>,
    agent: ureq::Agent,
}

fn fixture(name: &str) -> Vec<u8> {
    fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

fn loopback(port: u16) -> WifiSettings {
    WifiSettings {
        enabled: true,
        port,
        destination: None,
        all_interfaces: false,
    }
}

/// A library with one root; the server is off and has no account yet.
fn setup() -> Setup {
    let test = TestLibrary::new();
    let data = test.dir.path().join("data");
    let ml = MlEngine::new(test.dir.path().join("no-models"), Backend::Cpu);
    let library = Arc::new(Library::open_with(&data, &test.dir.path().join("cache"), ml).unwrap());
    *library.wifi.follow_up_idle.lock().unwrap() = Duration::from_millis(100);
    let changes = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&changes);
    library
        .watch
        .set_listener(Box::new(move |changed| recorded.lock().unwrap().push(changed.clone())));
    let agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    Setup {
        test,
        library,
        changes,
        agent,
    }
}

/// [`setup`] with the account set and the server listening on a free loopback port.
fn running() -> Setup {
    let s = setup();
    s.library.wifi_set_owner(EMAIL, PASSWORD).unwrap();
    let status = s.library.wifi_set_settings(&loopback(0)).unwrap();
    assert!(status.running, "{status:?}");
    s
}

impl Setup {
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}/api{path}", self.library.wifi.snapshot().port)
    }

    /// Signs in like the phone app and returns the session token.
    fn login(&self) -> String {
        let body = serde_json::json!({ "email": EMAIL, "password": PASSWORD }).to_string();
        let mut response = self
            .agent
            .post(self.url("/auth/login"))
            .header("content-type", "application/json")
            .send(body.as_bytes())
            .unwrap();
        assert_eq!(response.status().as_u16(), 201);
        let answer: serde_json::Value = serde_json::from_str(&response.body_mut().read_to_string().unwrap()).unwrap();
        answer["accessToken"].as_str().unwrap().to_string()
    }

    /// Uploads one file the way the phone does; returns the HTTP status and the answer's `status` field.
    fn upload(&self, token: &str, name: &str, bytes: &[u8]) -> (u16, String) {
        let mut body = Vec::new();
        for (field, value) in [
            ("fileCreatedAt", CREATED),
            ("fileModifiedAt", CREATED),
            ("isFavorite", "false"),
        ] {
            body.extend_from_slice(
                format!("--{BOUNDARY}\r\ncontent-disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n")
                    .as_bytes(),
            );
        }
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\ncontent-disposition: form-data; name=\"assetData\"; filename=\"{name}\"\r\n\
                 content-type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        let mut response = self
            .agent
            .post(self.url("/assets"))
            .header("authorization", &format!("Bearer {token}"))
            .header("content-type", &format!("multipart/form-data; boundary={BOUNDARY}"))
            .send(&body[..])
            .unwrap();
        let text = response.body_mut().read_to_string().unwrap_or_default();
        let answer: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        (
            response.status().as_u16(),
            answer["status"].as_str().unwrap_or_default().to_string(),
        )
    }

    /// Waits until every stored upload is in the index.
    fn settled(&self) -> WifiStatus {
        let started = Instant::now();
        while self.library.wifi.receiving() {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "the uploads were never indexed"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        self.library.wifi_status().unwrap()
    }

    fn row<T: rusqlite::types::FromSql>(&self, column: &str, path: &Path) -> T {
        self.library
            .db
            .with(|conn| {
                Ok(conn.query_row(
                    &format!("SELECT {column} FROM assets WHERE path = ?"),
                    [path.to_str().unwrap()],
                    |row| row.get(0),
                )?)
            })
            .unwrap()
    }

    fn placed(&self, name: &str) -> PathBuf {
        self.test.root.join("2024/03").join(name)
    }
}

#[test]
fn the_server_runs_only_when_turned_on_with_an_account() {
    let s = setup();
    let status = s.library.wifi_status().unwrap();
    assert!(!status.enabled && !status.running);
    assert_eq!((status.port, status.owner_email, status.error), (2283, None, None));
    assert!(
        !s.test.dir.path().join("data/phone-wifi").exists(),
        "looking creates nothing"
    );

    let status = s.library.wifi_set_settings(&loopback(0)).unwrap();
    assert!(status.enabled && !status.running, "no account yet: {status:?}");
    assert_eq!(status.error, None);

    s.library.wifi_set_owner("not an e-mail", PASSWORD).unwrap_err();
    let weak = s.library.wifi_set_owner(EMAIL, "short").unwrap_err().to_string();
    assert!(weak.contains("ít nhất 8 ký tự"), "{weak}");
    let status = s.library.wifi_set_owner(EMAIL, PASSWORD).unwrap();
    assert!(status.running);
    assert_eq!(status.owner_email.as_deref(), Some(EMAIL));
    assert_eq!(status.addresses, [format!("http://127.0.0.1:{}", status.port)]);
    assert_eq!(status.destination_path.as_deref(), s.test.root.to_str());
    assert!(!serde_json::to_string(&status).unwrap().contains(PASSWORD));
    s.login();

    let ping = s.url("/server/ping");
    let status = s
        .library
        .wifi_set_settings(&WifiSettings {
            enabled: false,
            ..loopback(0)
        })
        .unwrap();
    assert!(!status.running && !s.library.wifi.is_running());
    assert!(s.agent.get(&ping).call().is_err(), "nothing listens any more");
    s.library.wifi_set_settings(&loopback(80)).unwrap_err();
    s.library
        .wifi_set_settings(&WifiSettings {
            destination: Some("/somewhere/else".to_string()),
            ..loopback(0)
        })
        .unwrap_err();
}

#[test]
fn a_taken_port_is_reported_and_the_server_starts_once_it_is_free() {
    let s = setup();
    s.library.wifi_set_owner(EMAIL, PASSWORD).unwrap();
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();

    let status = s.library.wifi_set_settings(&loopback(port)).unwrap();
    assert!(status.enabled && !status.running);
    let error = status.error.unwrap();
    assert!(
        error.contains(&format!("Cổng {port} đang được ứng dụng khác dùng")),
        "{error}"
    );

    drop(taken);
    s.library.wifi_apply().unwrap();
    let status = s.library.wifi_status().unwrap();
    assert!(status.running);
    assert_eq!((status.port, status.error), (port, None));
}

#[test]
fn an_upload_is_indexed_journaled_and_undone_like_an_import() {
    let s = running();
    let token = s.login();
    let photo = fixture("images/normal.jpg");

    assert_eq!(s.upload(&token, "IMG_0001.JPG", &photo), (201, "created".to_string()));
    let status = s.settled();
    let path = s.placed("IMG_0001.JPG");
    assert!(path.is_file());
    assert_eq!(s.test.count(), 1);
    assert_eq!(s.row::<i64>("thumb_ok", &path), 1);
    assert_eq!(
        s.row::<String>("blake3", &path),
        blake3::hash(&photo).to_hex().to_string()
    );
    let id: i64 = s.row("id", &path);
    assert_eq!(s.changes.lock().unwrap().last().unwrap().added, [id]);
    assert_eq!((status.receiving.stored, status.receiving.active), (1, 0));
    assert!(!status.receiving.indexing);
    assert_eq!(status.last_upload.unwrap().file_name, "IMG_0001.JPG");
    assert_eq!(status.devices.len(), 1);

    assert_eq!(s.upload(&token, "IMG_0001.JPG", &photo), (200, "duplicate".to_string()));
    let history = s.library.import_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!((history[0].file_count, history[0].undone), (1, false));
    assert!(history[0].device_name.contains("Immich"), "{}", history[0].device_name);

    let report = s
        .library
        .undo_import_with(history[0].id, &mut |path| fs::remove_file(path))
        .unwrap();
    assert_eq!((report.moved, report.errors.len()), (1, 0));
    assert!(!path.exists());
    assert_eq!(s.test.count(), 0);

    // The server forgot the file with it, and the next upload starts a new import instead of joining the
    // undone one.
    assert_eq!(s.upload(&token, "IMG_0001.JPG", &photo), (201, "created".to_string()));
    s.settled();
    assert_eq!(s.test.count(), 1);
    let history = s.library.import_history().unwrap();
    assert_eq!(history.iter().filter(|record| record.undone).count(), 1);
    assert_eq!(history.iter().filter(|record| !record.undone).count(), 1);
}

#[test]
fn a_file_the_library_already_has_is_not_stored_again() {
    let s = running();
    let photo = fixture("images/normal.jpg");
    let existing = s.test.write("trips/beach.jpg", &photo);
    s.test.scan();
    assert_eq!(s.row::<Option<String>>("blake3", &existing), None);
    let token = s.login();

    assert_eq!(s.upload(&token, "IMG_0009.JPG", &photo), (201, "created".to_string()));
    s.settled();
    assert!(!s.placed("IMG_0009.JPG").exists(), "no second copy");
    assert_eq!(s.test.count(), 1);
    assert_eq!(
        s.row::<Option<String>>("blake3", &existing),
        Some(blake3::hash(&photo).to_hex().to_string()),
        "the hash is remembered for the next question"
    );
    assert_eq!(s.upload(&token, "IMG_0009.JPG", &photo), (200, "duplicate".to_string()));
    assert!(s.library.import_history().unwrap().is_empty());
}

#[test]
fn an_unreachable_destination_or_a_running_organizer_makes_the_phone_retry() {
    let s = running();
    let token = s.login();
    let photo = fixture("images/normal.jpg");
    let away = s.test.dir.path().join("unplugged");

    fs::rename(&s.test.root, &away).unwrap();
    assert_eq!(s.upload(&token, "IMG_0001.JPG", &photo).0, 503);
    assert!(!s.test.root.exists(), "the folder of an unplugged drive is not created");
    assert!(s.library.wifi_status().unwrap().notice.is_some());
    fs::rename(&away, &s.test.root).unwrap();
    assert_eq!(s.library.wifi_status().unwrap().notice, None);

    s.library.cleanup.set_organizing(true);
    assert_eq!(s.upload(&token, "IMG_0001.JPG", &photo).0, 503);
    s.library.cleanup.set_organizing(false);

    assert_eq!(s.upload(&token, "IMG_0001.JPG", &photo), (201, "created".to_string()));
    let status = s.settled();
    assert_eq!((status.receiving.stored, status.receiving.failed), (1, 2));
    assert_eq!(s.test.count(), 1);
}

#[test]
fn a_moved_upload_keeps_its_record_and_a_deleted_one_is_offered_again() {
    let s = running();
    let token = s.login();
    let photo = fixture("images/normal.jpg");
    assert_eq!(s.upload(&token, "IMG_0001.JPG", &photo).0, 201);
    s.settled();

    let from = s.placed("IMG_0001.JPG");
    let to = s.test.root.join("sorted/IMG_0001.JPG");
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::rename(&from, &to).unwrap();
    s.library.wifi_note_move(&from, &to);
    s.library.wifi_forget_missing();
    assert_eq!(s.upload(&token, "IMG_0001.JPG", &photo), (200, "duplicate".to_string()));

    fs::remove_file(&to).unwrap();
    s.library.wifi_forget_missing();
    assert_eq!(s.upload(&token, "IMG_0001.JPG", &photo), (201, "created".to_string()));
}

#[test]
fn a_revoked_device_must_sign_in_again() {
    let s = running();
    let (first, second) = (s.login(), s.login());
    let photo = fixture("images/normal.jpg");
    let devices = s.library.wifi_status().unwrap().devices;
    assert_eq!(devices.len(), 2);

    // Tokens are not listed anywhere, so which session is whose shows only by trying.
    let status = s.library.wifi_revoke_device(&devices[0].id).unwrap();
    assert_eq!(status.devices.len(), 1);
    let answers = [
        s.upload(&first, "a.jpg", &photo).0,
        s.upload(&second, "a.jpg", &photo).0,
    ];
    assert!(answers.contains(&401), "{answers:?}");
    assert!(
        answers.iter().any(|status| *status == 201 || *status == 200),
        "{answers:?}"
    );

    assert!(s.library.wifi_revoke_all().unwrap().devices.is_empty());
    assert_eq!(s.upload(&first, "b.jpg", &photo).0, 401);
    assert_eq!(s.upload(&second, "b.jpg", &photo).0, 401);
    s.login();
}
