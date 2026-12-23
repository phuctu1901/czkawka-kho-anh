//! What must not go wrong: a cut connection, damaged or oversized bodies, duplicates, a full disk, bad
//! credentials, hostile file names, restarts.
#![expect(clippy::unwrap_used, reason = "test helpers, a failure should abort the test")]
#![expect(clippy::indexing_slicing, reason = "test helpers, a failure should abort the test")]

mod common;

use std::time::Duration;

use common::{TestServer, Upload, assert_error, content, sha1_base64, sha1_hex, sync};
use kho_anh_server::{ServerEvent, UploadOutcome};
use serde_json::{Value, json};
use tokio::{io::AsyncWriteExt, net::TcpStream};

async fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

fn failed_uploads(server: &TestServer) -> Vec<String> {
    server
        .events()
        .into_iter()
        .filter_map(|event| match event {
            ServerEvent::UploadFinished {
                outcome: UploadOutcome::Failed { reason },
                ..
            } => Some(reason),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_connection_leaves_nothing_behind_and_the_retry_succeeds() {
    let server = TestServer::start();
    let phone = common::phone_client();
    let token = common::login(&server, &phone).await["accessToken"]
        .as_str()
        .unwrap()
        .to_string();
    let bytes = content(7, 600_000);

    let boundary = "----cut";
    let mut body = Vec::new();
    for (name, value) in [
        ("fileCreatedAt", "2024-03-05T03:00:00.000Z"),
        ("fileModifiedAt", "2024-03-05T03:00:00.000Z"),
    ] {
        body.extend(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes(),
        );
    }
    body.extend(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"assetData\"; filename=\"IMG_0007.HEIC\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        )
        .bytes(),
    );
    body.extend(&bytes[..400_000]);
    let head = format!(
        "POST /api/assets HTTP/1.1\r\nHost: {}\r\nCookie: immich_access_token={token}\r\n\
         Content-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\n\r\n",
        server.handle.local_addr(),
        body.len() + 200_000 + 64
    );
    let mut stream = TcpStream::connect(server.handle.local_addr()).await.unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(&body).await.unwrap();
    stream.flush().await.unwrap();
    wait_for("the upload to be in flight", || {
        server.handle.status().unwrap().uploads_in_flight == 1 && server.staged_files().len() == 1
    })
    .await;
    assert!(
        server.library_files().is_empty(),
        "nothing is in the library while bytes arrive"
    );
    drop(stream);

    wait_for("the cut upload to be cleaned up", || {
        server.staged_files().is_empty() && failed_uploads(&server).len() == 1
    })
    .await;
    assert!(server.library_files().is_empty());
    assert_eq!(server.handle.status().unwrap().uploads_in_flight, 0);
    assert!(
        of_assets(&server, &phone).await.is_empty(),
        "a cut upload is not reported as stored"
    );

    Upload::new("IMG_0007.HEIC", bytes.clone()).store(&server, &phone).await;
    assert_eq!(server.library_files().len(), 1);
    assert_eq!(of_assets(&server, &phone).await, [sha1_base64(&bytes)]);
}

/// Checksums of the assets a full sync reports.
async fn of_assets(server: &TestServer, client: &reqwest::Client) -> Vec<String> {
    common::sync_without_ack(server, client, true)
        .await
        .iter()
        .filter(|line| line["type"] == "AssetV2")
        .map(|line| line["data"]["checksum"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn leftovers_of_a_crash_are_removed_at_start() {
    let server = TestServer::start();
    let phone = common::logged_in_phone(&server).await;
    Upload::new("a.jpg", content(1, 100)).store(&server, &phone).await;
    let staging = server
        .library
        .path()
        .join(kho_anh_server::WORK_FOLDER)
        .join(kho_anh_server::STAGING_FOLDER);
    std::fs::write(staging.join("0123abcd.part"), b"half a photo").unwrap();
    let server = server.restart();
    assert!(server.staged_files().is_empty());
    assert_eq!(server.library_files().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_bodies_are_refused() {
    let server = TestServer::start();
    let phone = common::logged_in_phone(&server).await;
    let bytes = content(9, 50_000);

    // The CLI and immich-go announce the SHA-1; a body that does not match never reaches the library.
    let wrong = phone
        .post(server.api("/assets"))
        .header("x-immich-checksum", sha1_hex(b"something else"))
        .multipart(Upload::new("IMG_0009.JPG", bytes.clone()).form())
        .send()
        .await
        .unwrap();
    assert!(assert_error(wrong, 400).await.contains("Checksum mismatch"));
    let malformed = phone
        .post(server.api("/assets"))
        .header("x-immich-checksum", "zz")
        .multipart(Upload::new("IMG_0009.JPG", bytes.clone()).form())
        .send()
        .await
        .unwrap();
    assert_error(malformed, 400).await;
    let short = Upload::new("IMG_0009.JPG", bytes.clone())
        .field("fileSize", "50001")
        .send(&server, &phone)
        .await;
    assert!(assert_error(short, 400).await.contains("Size mismatch"));
    let empty = Upload::new("IMG_0009.JPG", Vec::new()).send(&server, &phone).await;
    assert_error(empty, 400).await;
    let no_dates = phone
        .post(server.api("/assets"))
        .multipart(reqwest::multipart::Form::new().part(
            "assetData",
            reqwest::multipart::Part::bytes(bytes.clone()).file_name("IMG_0009.JPG"),
        ))
        .send()
        .await
        .unwrap();
    assert_error(no_dates, 400).await;
    let script = Upload::new("run.sh", bytes.clone()).send(&server, &phone).await;
    assert!(assert_error(script, 400).await.contains("Unsupported file type"));
    let no_file = phone
        .post(server.api("/assets"))
        .multipart(reqwest::multipart::Form::new().text("fileCreatedAt", "2024-03-05T03:00:00.000Z"))
        .send()
        .await
        .unwrap();
    assert_error(no_file, 400).await;

    assert!(server.library_files().is_empty());
    assert!(server.staged_files().is_empty());
    assert_eq!(failed_uploads(&server).len(), 7);

    // The right checksum, in either spelling, goes through; announcing it again answers before the body.
    let good = phone
        .post(server.api("/assets"))
        .header("x-immich-checksum", sha1_hex(&bytes))
        .multipart(Upload::new("IMG_0009.JPG", bytes.clone()).form())
        .send()
        .await
        .unwrap();
    assert_eq!(good.status(), 201);
    let again = phone
        .post(server.api("/assets"))
        .header("x-immich-checksum", sha1_base64(&bytes))
        .multipart(Upload::new("other name.JPG", bytes.clone()).form())
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), 200);
    assert_eq!(again.json::<Value>().await.unwrap()["status"], "duplicate");
    assert_eq!(server.library_files().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_name_with_other_content_gets_a_number_and_never_overwrites() {
    let server = TestServer::start();
    let phone = common::logged_in_phone(&server).await;
    let (first, second) = (content(1, 1000), content(2, 1000));
    Upload::new("IMG_0001.JPG", first.clone()).store(&server, &phone).await;
    Upload::new("IMG_0001.JPG", second.clone()).store(&server, &phone).await;
    let files = server.library_files();
    assert_eq!(files.len(), 2);
    assert!(
        files[0].ends_with("/IMG_0001 (1).JPG") && files[1].ends_with("/IMG_0001.JPG"),
        "{files:?}"
    );
    assert_eq!(std::fs::read(server.library.path().join(&files[1])).unwrap(), first);
    assert_eq!(std::fs::read(server.library.path().join(&files[0])).unwrap(), second);

    // A Live Photo whose still name is taken: both halves move to the same free number.
    let video = Upload::new("IMG_0001.MOV", content(3, 1000))
        .field("visibility", "hidden")
        .store(&server, &phone)
        .await;
    Upload::new("IMG_0001.HEIC", content(4, 1000))
        .field("livePhotoVideoId", video.clone())
        .store(&server, &phone)
        .await;
    Upload::new("IMG_0001.HEIC", content(5, 1000))
        .store(&server, &phone)
        .await;
    let video_two = Upload::new("IMG_0001.MOV", content(6, 1000))
        .field("visibility", "hidden")
        .store(&server, &phone)
        .await;
    Upload::new("IMG_0001.HEIC", content(7, 1000))
        .field("livePhotoVideoId", video_two.clone())
        .store(&server, &phone)
        .await;
    let names: Vec<String> = server
        .library_files()
        .iter()
        .map(|file| file.rsplit_once('/').unwrap().1.to_string())
        .collect();
    assert_eq!(
        names,
        [
            "IMG_0001 (1).HEIC",
            "IMG_0001 (1).JPG",
            "IMG_0001 (2).HEIC",
            "IMG_0001 (2).MOV",
            "IMG_0001.HEIC",
            "IMG_0001.JPG",
            "IMG_0001.MOV",
        ]
    );
    let info: Value = phone
        .get(server.api(&format!("/assets/{video_two}")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        info["originalPath"].as_str().unwrap().ends_with("IMG_0001 (2).MOV"),
        "{info}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn uploads_are_refused_below_the_free_space_floor() {
    let server = TestServer::start_with(|config| config.free_space_floor = u64::MAX);
    let phone = common::logged_in_phone(&server).await;
    // A video-sized body: the refusal must still arrive as a readable answer.
    let refused = Upload::new("IMG_0001.MOV", content(1, 48 * 1024 * 1024))
        .send(&server, &phone)
        .await;
    assert_eq!(assert_error(refused, 400).await, "Quota has been exceeded!");
    assert!(server.library_files().is_empty());
    assert!(server.staged_files().is_empty());
    assert!(server.events().iter().any(|event| matches!(
        event,
        ServerEvent::LowDiskSpace {
            floor_bytes: u64::MAX,
            ..
        }
    )));
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_bodies_are_refused() {
    let server = TestServer::start_with(|config| {
        config.limits.max_upload_bytes = 10_000;
        config.limits.max_json_bytes = 2_000;
    });
    let phone = common::logged_in_phone(&server).await;
    let big = Upload::new("IMG_0001.JPG", content(1, 50_000))
        .send(&server, &phone)
        .await;
    assert_error(big, 413).await;
    assert!(server.library_files().is_empty() && server.staged_files().is_empty());
    let json = phone
        .post(server.api("/assets/bulk-upload-check"))
        .json(&json!({ "assets": [{ "id": "x".repeat(5_000), "checksum": "y" }] }))
        .send()
        .await
        .unwrap();
    assert_eq!(json.status(), 413);
    Upload::new("IMG_0001.JPG", content(1, 9_000))
        .store(&server, &phone)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn hostile_file_names_stay_inside_the_dated_folder() {
    let server = TestServer::start();
    let phone = common::logged_in_phone(&server).await;
    let names = [
        "../../../escape.jpg",
        "/etc/passwd.jpg",
        "..\\..\\windows.jpg",
        "....//....//dots.jpg",
        ".hidden.jpg",
        "a/b/c/nested.jpg",
        "%2e%2e%2fencoded.jpg",
        "con:trol\u{1}char?.jpg",
        ".kho-anh-import/../../x.jpg",
    ];
    for (index, name) in names.iter().enumerate() {
        // Sent both ways: as the file part's name and as the `filename` field.
        // (A control character in a part header is refused by the multipart parser itself.)
        let direct = Upload::new(name, content(index as u8, 500)).send(&server, &phone).await;
        let expected = if name.contains('\u{1}') { 400 } else { 201 };
        assert_eq!(direct.status(), expected, "{name:?}");
        Upload::new("tmp.jpg", content(100 + index as u8, 500))
            .field("filename", *name)
            .store(&server, &phone)
            .await;
    }
    let files = server.library_files();
    assert_eq!(files.len(), names.len() * 2 - 1);
    let root = server.library.path().canonicalize().unwrap();
    for file in &files {
        let parts: Vec<&str> = file.split('/').collect();
        assert_eq!(parts.len(), 3, "year/month/name only: {file}");
        assert!(!parts[2].starts_with('.') && !parts[2].contains(".."), "{file}");
        assert!(root.join(file).canonicalize().unwrap().starts_with(&root));
    }
    // Nor did anything land above the library.
    for folder in server.library.path().ancestors().skip(1).take(4) {
        for name in [
            "escape.jpg",
            "passwd.jpg",
            "windows.jpg",
            "dots.jpg",
            "nested.jpg",
            "x.jpg",
            "encoded.jpg",
        ] {
            assert!(!folder.join(name).exists(), "{name} escaped to {folder:?}");
        }
    }
    assert!(!std::path::Path::new("/etc/passwd.jpg").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unplugged_library_refuses_uploads_without_creating_folders() {
    let server = TestServer::start();
    let phone = common::logged_in_phone(&server).await;
    let gone = server.library.path().to_path_buf();
    std::fs::remove_dir_all(&gone).unwrap();
    let response = Upload::new("IMG_0001.JPG", content(1, 1000))
        .send(&server, &phone)
        .await;
    assert_error(response, 503).await;
    assert!(!gone.exists());
    // Sync still answers, so the phone keeps what it knows.
    sync(&server, &phone, false).await;
    std::fs::create_dir_all(&gone).unwrap();
    Upload::new("IMG_0001.JPG", content(1, 1000))
        .store(&server, &phone)
        .await;
}
