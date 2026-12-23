//! The request sequence of the Immich phone app (traced in `docs/PROTOCOL.md`), replayed against the server:
//! enter the server address, log in, open the websocket, sync, back up a photo, a video and a Live Photo,
//! relaunch, and find everything already there.
#![expect(clippy::unwrap_used, reason = "test helpers, a failure should abort the test")]
#![expect(clippy::indexing_slicing, reason = "test helpers, a failure should abort the test")]

mod common;

use std::time::{Duration, SystemTime};

use chrono::{DateTime, Datelike, Local, Utc};
use common::{Spec, TestServer, Upload, content, of_type, sha1_base64, sync};
use futures_util::{SinkExt, StreamExt};
use kho_anh_server::{ServerEvent, UploadOutcome};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const CREATED: &str = "2024-03-05T03:00:00.000Z";

/// `2024/03` as the Mac's own time zone sees [`CREATED`].
fn month_folder(created: &str) -> String {
    let local = DateTime::parse_from_rfc3339(created).unwrap().with_timezone(&Local);
    format!("{:04}/{:02}", local.year(), local.month())
}

async fn next_text(socket: &mut Socket) -> String {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(5), socket.next())
            .await
            .expect("the server sends in time")
            .unwrap()
            .unwrap();
        if let Message::Text(text) = message {
            return text.to_string();
        }
    }
}

/// Connects like the app's Socket.IO client: websocket transport only, the login cookie for authentication.
async fn open_socket(server: &TestServer, token: &str) -> Socket {
    let url = format!(
        "ws://{}/api/socket.io/?EIO=4&transport=websocket",
        server.handle.local_addr()
    );
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert("Cookie", format!("immich_access_token={token}").parse().unwrap());
    let (mut socket, _) = connect_async(request).await.unwrap();
    let open = next_text(&mut socket).await;
    let handshake = open.strip_prefix('0').expect("an Engine.IO open packet");
    let handshake: Value = serde_json::from_str(handshake).unwrap();
    assert!(handshake["pingInterval"].as_u64().unwrap() > 0);
    socket.send(Message::Text("40".into())).await.unwrap();
    assert!(next_text(&mut socket).await.starts_with("40{"), "Socket.IO connect ack");
    let greeting = next_text(&mut socket).await;
    let greeting: Value = serde_json::from_str(greeting.strip_prefix("42").unwrap()).unwrap();
    assert_eq!(greeting[0], "on_server_version");
    assert_eq!(greeting[1]["major"], kho_anh_server::IMMICH_VERSION.0);
    socket
}

async fn get_json(server: &TestServer, client: &Client, path: &str) -> Value {
    let response = client.get(server.api(path)).send().await.unwrap();
    assert_eq!(response.status(), 200, "{path}");
    response.json().await.unwrap()
}

fn modified(server: &TestServer, relative: &str) -> DateTime<Utc> {
    let time: SystemTime = server
        .library
        .path()
        .join(relative)
        .metadata()
        .unwrap()
        .modified()
        .unwrap();
    time.into()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_backs_up_and_finds_everything_again_after_relaunch() {
    let (server, spec, phone) = (TestServer::start(), Spec::load(), common::phone_client());

    // 1. The user types the address; the app resolves the API and checks it is an Immich it can talk to.
    let well_known: Value = phone
        .get(server.url("/.well-known/immich"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(well_known["api"]["endpoint"], "/api");
    assert_eq!(get_json(&server, &phone, "/server/ping").await["res"], "pong");
    let version = get_json(&server, &phone, "/server/version").await;
    assert_eq!(version["major"], 4);
    let features = get_json(&server, &phone, "/server/features").await;
    assert_eq!(
        (&features["passwordLogin"], &features["oauth"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(get_json(&server, &phone, "/server/config").await["isInitialized"], true);
    get_json(&server, &phone, "/server/media-types").await;

    // 2. Login: the session lives in cookies, the app sends no authorization header afterwards.
    let login = phone
        .post(server.api("/auth/login"))
        .json(&json!({ "email": common::EMAIL, "password": common::PASSWORD }))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), 201);
    let cookies: Vec<String> = login
        .headers()
        .get_all("set-cookie")
        .iter()
        .map(|value| value.to_str().unwrap().to_string())
        .collect();
    assert_eq!(cookies.len(), 3);
    assert!(
        cookies
            .iter()
            .all(|cookie| !cookie.contains("Secure") && cookie.contains("Path=/"))
    );
    assert!(cookies[0].starts_with("immich_access_token=") && cookies[0].contains("HttpOnly"));
    let login: Value = login.json().await.unwrap();
    let (user_id, token) = (
        login["userId"].as_str().unwrap(),
        login["accessToken"].as_str().unwrap(),
    );
    assert_eq!(
        (&login["shouldChangePassword"], &login["isOnboarded"]),
        (&json!(false), &json!(true))
    );

    let me = get_json(&server, &phone, "/users/me").await;
    assert_eq!(
        (me["id"].as_str().unwrap(), &me["email"]),
        (user_id, &json!(common::EMAIL))
    );
    get_json(&server, &phone, "/users/me/preferences").await;
    let valid: Value = phone
        .post(server.api("/auth/validateToken"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(valid["authStatus"], true);

    // 3. The websocket stays open while the app is in the foreground.
    let mut socket = open_socket(&server, token).await;
    let status = server.handle.status().unwrap();
    assert_eq!(status.devices.len(), 1);
    assert!(status.devices[0].online);
    assert_eq!(status.devices[0].device.device_model.as_deref(), Some("iPhone15,2"));

    // 4. First sync: the app clears some checkpoints, then learns who it is and that the server is empty.
    let cleared = phone
        .delete(server.api("/sync/ack"))
        .json(&json!({ "types": ["AssetExifV1"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(cleared.status(), 204);
    let first = sync(&server, &phone, false).await;
    let types: Vec<&str> = first.iter().map(|line| line["type"].as_str().unwrap()).collect();
    assert_eq!(types, ["AuthUserV2", "UserV1", "SyncCompleteV1"]);
    assert_eq!(first[0]["data"]["id"], user_id);

    // 5. Backup. Foreground uploads carry the real file name on the file part.
    let (photo, video) = (content(1, 300_000), content(2, 900_000));
    let cloud = json!([{ "key": "mobile-app", "value": { "iCloudId": "A1:001:x", "createdAt": CREATED } }]);
    let photo_id = Upload::new("IMG_0001.HEIC", photo.clone())
        .field("metadata", cloud.to_string())
        .store(&server, &phone)
        .await;
    let ready = next_text(&mut socket).await;
    let ready: Value = serde_json::from_str(ready.strip_prefix("42").unwrap()).unwrap();
    assert_eq!(ready[0], "AssetUploadReadyV2");
    spec.check_named("SyncAssetV2", &ready[1]["asset"]);
    spec.check_named("SyncAssetExifV1", &ready[1]["exif"]);
    assert_eq!(ready[1]["asset"]["checksum"], sha1_base64(&photo));
    assert_eq!(ready[1]["asset"]["ownerId"], user_id);

    let video_id = Upload::new("IMG_0002.MOV", video.clone())
        .field("duration", "12500")
        .store(&server, &phone)
        .await;
    assert!(next_text(&mut socket).await.contains(&video_id));

    // A Live Photo: the hidden video first, named after the still, then the still pointing at it.
    let (live_video, live_still) = (content(3, 400_000), content(4, 200_000));
    let live_video_id = Upload::new("IMG_0003.MOV", live_video.clone())
        .field("visibility", "hidden")
        .store(&server, &phone)
        .await;
    let live_still_id = Upload::new("IMG_0003.HEIC", live_still.clone())
        .field("livePhotoVideoId", live_video_id.clone())
        .store(&server, &phone)
        .await;
    let ready = next_text(&mut socket).await;
    assert!(
        ready.contains(&live_still_id),
        "hidden halves are not announced: {ready}"
    );

    // Background uploads (URLSession) name the file part after a temporary file and send `filename`.
    let background = content(5, 150_000);
    let background_id = Upload::new("CFNetworkDownload_x7.tmp", background.clone())
        .field("filename", "IMG_0004.JPG")
        .created("2023-12-31T16:59:59.000Z")
        .store(&server, &phone)
        .await;

    // After uploading, the iOS app records the iCloud id of assets that lack one.
    let bulk = phone
        .put(server.api("/assets/metadata"))
        .json(&json!({ "items": [
            { "assetId": video_id, "key": "mobile-app", "value": { "iCloudId": "A1:002:y" } },
        ] }))
        .send()
        .await
        .unwrap();
    assert_eq!(bulk.status(), 200);

    // The files are in the library, dated folders, real names, capture time as modification time.
    let month = month_folder(CREATED);
    let mut expected = vec![
        format!("{month}/IMG_0001.HEIC"),
        format!("{month}/IMG_0002.MOV"),
        format!("{month}/IMG_0003.HEIC"),
        format!("{month}/IMG_0003.MOV"),
        format!("{}/IMG_0004.JPG", month_folder("2023-12-31T16:59:59.000Z")),
    ];
    expected.sort();
    assert_eq!(server.library_files(), expected);
    assert_eq!(std::fs::read(server.library.path().join(&expected[1])).unwrap(), photo);
    assert_eq!(
        modified(&server, &format!("{month}/IMG_0001.HEIC")),
        CREATED.parse::<DateTime<Utc>>().unwrap()
    );
    assert!(server.staged_files().is_empty());

    // 6. The next sync is what turns the phone's items into "backed up": same checksum, same owner.
    let second = sync(&server, &phone, false).await;
    let assets = of_type(&second, "AssetV2");
    assert_eq!(assets.len(), 5);
    let checksum_of = |id: &str| {
        assets.iter().find(|line| line["data"]["id"] == id).unwrap()["data"]["checksum"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(checksum_of(&photo_id), sha1_base64(&photo));
    assert_eq!(checksum_of(&video_id), sha1_base64(&video));
    assert_eq!(checksum_of(&live_video_id), sha1_base64(&live_video));
    assert_eq!(checksum_of(&live_still_id), sha1_base64(&live_still));
    assert_eq!(checksum_of(&background_id), sha1_base64(&background));
    assert!(assets.iter().all(|line| line["data"]["ownerId"] == user_id));
    let still = assets
        .iter()
        .find(|line| line["data"]["id"] == live_still_id.as_str())
        .unwrap();
    assert_eq!(still["data"]["livePhotoVideoId"], live_video_id.as_str());
    assert_eq!(of_type(&second, "AssetExifV1").len(), 5);
    let metadata = of_type(&second, "AssetMetadataV1");
    assert_eq!(
        metadata.len(),
        2,
        "the iCloud ids come back, so the app does not send them again"
    );
    assert!(
        of_type(&second, "AuthUserV2").is_empty(),
        "acknowledged lines are not repeated"
    );

    // Nothing changed: an empty round.
    let idle = sync(&server, &phone, false).await;
    assert_eq!(idle.len(), 1);

    // 7. The Mac app quits and starts again; the phone app relaunches with its stored cookie.
    drop(socket);
    let server = server.restart();
    let relaunched = Client::builder().user_agent("immich-ios/4.0.1").build().unwrap();
    let cookie = format!("immich_access_token={token}; immich_auth_type=password; immich_is_authenticated=true");
    let valid = relaunched
        .post(server.api("/auth/validateToken"))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(valid.status(), 200, "the session survives a server restart");
    let stream = |reset: bool| {
        let mut body = json!({ "types": common::MOBILE_SYNC_TYPES });
        body["reset"] = Value::Bool(reset);
        relaunched
            .post(server.api("/sync/stream"))
            .header("Cookie", &cookie)
            .json(&body)
            .send()
    };
    let after_restart = stream(false).await.unwrap().text().await.unwrap();
    assert_eq!(
        after_restart.lines().count(),
        1,
        "checkpoints survive too: {after_restart}"
    );
    // The app asks for everything again after a local database reset.
    let everything = stream(true).await.unwrap().text().await.unwrap();
    assert_eq!(everything.matches("\"type\":\"AssetV2\"").count(), 5);

    // 8. A reinstalled app (new login) learns the same five assets and so uploads nothing.
    let reinstalled = common::logged_in_phone(&server).await;
    let fresh = sync(&server, &reinstalled, false).await;
    let known: Vec<&str> = of_type(&fresh, "AssetV2")
        .iter()
        .map(|line| line["data"]["checksum"].as_str().unwrap())
        .collect();
    for bytes in [&photo, &video, &live_video, &live_still, &background] {
        assert!(known.contains(&sha1_base64(bytes).as_str()));
    }

    // Should it send one anyway, the answer is "duplicate" and the library does not grow.
    let again = Upload::new("IMG_0001.HEIC", photo.clone())
        .send(&server, &reinstalled)
        .await;
    assert_eq!(again.status(), 200);
    let again: Value = again.json().await.unwrap();
    assert_eq!(
        (&again["status"], again["id"].as_str().unwrap()),
        (&json!("duplicate"), photo_id.as_str())
    );
    assert_eq!(server.library_files(), expected);

    let status = server.handle.status().unwrap();
    assert_eq!((status.stored_files, status.devices.len()), (5, 2));
    let stored = server
        .events()
        .iter()
        .filter(|event| {
            matches!(
                event,
                ServerEvent::UploadFinished {
                    outcome: UploadOutcome::Duplicate { .. },
                    ..
                }
            )
        })
        .count();
    assert_eq!(stored, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wifi_import_shows_up_next_to_usb_imports_and_can_be_undone() {
    let server = TestServer::start();
    let phone = common::logged_in_phone(&server).await;
    let video_id = Upload::new("IMG_0003.MOV", content(3, 5000))
        .field("visibility", "hidden")
        .store(&server, &phone)
        .await;
    Upload::new("IMG_0003.HEIC", content(4, 3000))
        .field("livePhotoVideoId", video_id)
        .store(&server, &phone)
        .await;

    let imports = kho_anh_iphone::list_imports(server.library.path()).unwrap();
    assert_eq!(imports.len(), 1);
    assert_eq!(
        (imports[0].file_count, imports[0].bytes, imports[0].undone),
        (2, 8000, false)
    );
    assert_eq!(imports[0].device_name, "iPhone15,2 (Immich)");
    let files = kho_anh_iphone::imported_files(server.library.path(), imports[0].id).unwrap();
    let month = month_folder(CREATED);
    assert_eq!(
        files.iter().map(|file| file.path.clone()).collect::<Vec<_>>(),
        [format!("{month}/IMG_0003.MOV"), format!("{month}/IMG_0003.HEIC")]
    );

    let mut remove = |path: &std::path::Path| std::fs::remove_file(path);
    let report = kho_anh_iphone::undo_import(server.library.path(), imports[0].id, &mut remove).unwrap();
    assert_eq!((report.moved, report.errors.len()), (2, 0));
    assert!(server.library_files().is_empty());

    // The app then tells the server, and the phone learns the assets are gone so it can back them up again.
    let forgotten = server
        .handle
        .store()
        .forget_missing_files(server.library.path())
        .unwrap();
    assert_eq!(forgotten.len(), 2);
    let lines = sync(&server, &phone, false).await;
    assert_eq!(of_type(&lines, "AssetDeleteV1").len(), 2);
    assert!(of_type(&lines, "AssetV2").is_empty());
    Upload::new("IMG_0003.MOV", content(3, 5000))
        .store(&server, &phone)
        .await;
}
