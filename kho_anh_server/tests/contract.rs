//! Every route this server answers is held against the response the Immich `OpenAPI` document declares for it
//! (`tests/fixtures/immich-openapi-subset.json`, taken from the release in `IMMICH_TAG`).
#![expect(clippy::unwrap_used, reason = "test helpers, a failure should abort the test")]
#![expect(clippy::indexing_slicing, reason = "test helpers, a failure should abort the test")]

mod common;

use std::collections::BTreeSet;

use common::{EMAIL, MOBILE_SYNC_TYPES, PASSWORD, Spec, TestServer, Upload, assert_error, content, sha1_base64};
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};

/// Ids the path templates and bodies need.
struct Seeded {
    owner_id: String,
    photo_id: String,
    video_id: String,
    album_id: String,
    api_key_id: String,
    spare_session_id: String,
}

/// The path parameter as the spec writes it.
const ID_PLACEHOLDER: &str = concat!("{", "id}");

/// Routes that answer something the spec does not declare, on purpose (`docs/PROTOCOL.md`, "Deviations").
const DEVIATIONS: &[(&str, u16)] = &[
    ("GET /assets/{id}/thumbnail", 404),
    ("GET /assets/{id}/original", 404),
    ("GET /assets/{id}/video/playback", 404),
    ("GET /users/{id}/profile-image", 404),
    ("GET /people/{id}/thumbnail", 404),
    ("GET /users/me/license", 404),
    ("GET /server/license", 404),
    ("DELETE /assets", 400),
];

/// Handled by their own steps because they end or need a particular session.
const SEPARATE: &[&str] = &[
    "POST /auth/login",
    "POST /auth/logout",
    "POST /assets",
    "DELETE /sessions/{id}",
    "DELETE /api-keys/{id}",
    "GET /api-keys/me",
];

fn body_for(route: &str, seeded: &Seeded) -> Option<Value> {
    let checksum = sha1_base64(&content(1, 2048));
    Some(match route {
        "POST /auth/change-password" => json!({ "password": PASSWORD, "newPassword": PASSWORD }),
        "POST /api-keys" => json!({ "name": "contract", "permissions": ["all"] }),
        "POST /assets/bulk-upload-check" => json!({ "assets": [
            { "id": "known", "checksum": checksum },
            { "id": "new", "checksum": sha1_base64(b"never uploaded") },
        ] }),
        "PUT /assets/metadata" => json!({ "items": [
            { "assetId": seeded.photo_id, "key": "mobile-app", "value": { "iCloudId": "cloud-1" } },
        ] }),
        "PUT /assets/{id}/metadata" => {
            json!({ "items": [{ "key": "mobile-app", "value": { "iCloudId": "cloud-2" } }] })
        }
        "POST /albums" => json!({ "albumName": "Recents", "description": "", "assetIds": [seeded.photo_id] }),
        "PUT /albums/{id}/assets" => json!({ "ids": [seeded.photo_id, seeded.video_id] }),
        "POST /sync/stream" => json!({ "types": MOBILE_SYNC_TYPES }),
        "POST /sync/ack" => json!({ "acks": ["AssetV2|1"] }),
        "DELETE /sync/ack" => json!({ "types": ["AssetV2"] }),
        "POST /stacks" => json!({ "assetIds": [seeded.photo_id, seeded.video_id] }),
        "PATCH /users/me" => json!({ "name": "Owner" }),
        "PATCH /users/me/preferences" => json!({ "memories": { "enabled": false } }),
        route if route.starts_with("POST /search/") || route.starts_with("POST /trash/") => json!({}),
        _ => return None,
    })
}

fn request_for(server: &TestServer, client: &Client, route: &str, seeded: &Seeded) -> RequestBuilder {
    let (method, template) = route.split_once(' ').unwrap();
    let id = match template {
        "/users/{id}" | "/users/{id}/profile-image" => &seeded.owner_id,
        "/albums/{id}" | "/albums/{id}/assets" => &seeded.album_id,
        "/people/{id}/thumbnail" => &seeded.video_id,
        "/sessions/{id}" => &seeded.spare_session_id,
        "/api-keys/{id}" => &seeded.api_key_id,
        _ => &seeded.photo_id,
    };
    let path = template.replace(ID_PLACEHOLDER, id);
    let request = client.request(Method::from_bytes(method.as_bytes()).unwrap(), server.api(&path));
    match body_for(route, seeded) {
        Some(body) => request.json(&body),
        None => request,
    }
}

async fn seed(server: &TestServer, client: &Client, spec: &Spec) -> Seeded {
    let login = client
        .post(server.api("/auth/login"))
        .json(&json!({ "email": EMAIL, "password": PASSWORD }))
        .send()
        .await
        .unwrap();
    let login = spec.check_response("POST /auth/login", login).await;

    let photo = Upload::new("IMG_0001.HEIC", content(1, 2048))
        .send(server, client)
        .await;
    let photo = spec.check_response("POST /assets", photo).await;
    assert_eq!(photo["status"], "created");
    let again = Upload::new("IMG_0001.HEIC", content(1, 2048))
        .send(server, client)
        .await;
    assert_eq!(again.status(), 200);
    let again = spec.check_response("POST /assets", again).await;
    assert_eq!((&again["status"], &again["id"]), (&json!("duplicate"), &photo["id"]));
    let video = Upload::new("IMG_0002.MOV", content(2, 4096))
        .field("duration", "1500")
        .send(server, client)
        .await;
    let video = spec.check_response("POST /assets", video).await;

    let album = client
        .post(server.api("/albums"))
        .json(&json!({ "albumName": "Camera Roll", "description": "" }))
        .send()
        .await
        .unwrap();
    let album = spec.check_response("POST /albums", album).await;
    let api_key = server.handle.store().create_api_key("to be deleted").unwrap();

    // A second device, so deleting a session does not log this client out.
    common::login(server, &common::phone_client()).await;
    let sessions: Value = client
        .get(server.api("/sessions"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let spare = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|session| session["current"] == false)
        .unwrap();

    Seeded {
        owner_id: login["userId"].as_str().unwrap().to_string(),
        photo_id: photo["id"].as_str().unwrap().to_string(),
        video_id: video["id"].as_str().unwrap().to_string(),
        album_id: album["id"].as_str().unwrap().to_string(),
        api_key_id: api_key.info.id,
        spare_session_id: spare["id"].as_str().unwrap().to_string(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_answers_what_the_spec_declares() {
    let (server, spec, client) = (TestServer::start(), Spec::load(), common::phone_client());
    let seeded = seed(&server, &client, &spec).await;
    let deviations: BTreeSet<&str> = DEVIATIONS.iter().map(|(route, _)| *route).collect();

    let mut checked = 0;
    for route in spec.routes() {
        if SEPARATE.contains(&route.as_str()) || deviations.contains(route.as_str()) {
            continue;
        }
        let response = request_for(&server, &client, &route, &seeded).send().await.unwrap();
        if route == "POST /sync/stream" {
            // Declared without a body schema: the lines are checked in `sync_lines_match_their_schemas`.
            assert_eq!(response.status(), 200, "{route}");
        } else {
            spec.check_response(&route, response).await;
        }
        checked += 1;
    }
    assert!(checked > 60, "only {checked} routes were checked");

    for (route, status) in DEVIATIONS {
        let response = request_for(&server, &client, route, &seeded).send().await.unwrap();
        assert_error(response, *status).await;
    }

    // What the Immich CLI does first: the key describes itself.
    let key = server.handle.store().create_api_key("cli").unwrap();
    let with_key = common::plain_client()
        .get(server.api("/api-keys/me"))
        .header("x-api-key", &key.secret)
        .send()
        .await
        .unwrap();
    spec.check_response("GET /api-keys/me", with_key).await;
    server.handle.store().revoke_api_key(&key.info.id).unwrap();

    for route in ["DELETE /sessions/{id}", "DELETE /api-keys/{id}"] {
        let response = request_for(&server, &client, route, &seeded).send().await.unwrap();
        spec.check_response(route, response).await;
    }
    let keys = server.handle.store().api_keys().unwrap();
    assert_eq!(
        keys.iter().map(|key| key.name.as_str()).collect::<Vec<_>>(),
        ["contract"]
    );
    assert_eq!(server.handle.store().sessions().unwrap().len(), 1);

    let logout = client.post(server.api("/auth/logout")).send().await.unwrap();
    let logout = spec.check_response("POST /auth/logout", logout).await;
    assert_eq!(logout["successful"], true);
    let after = client.get(server.api("/users/me")).send().await.unwrap();
    assert_error(after, 401).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn discovery_answers_without_a_login() {
    let (server, spec, client) = (TestServer::start(), Spec::load(), common::plain_client());
    let well_known: Value = client
        .get(server.url("/.well-known/immich"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(well_known, json!({ "api": { "endpoint": "/api" } }));
    for route in [
        "GET /server/ping",
        "GET /server/version",
        "GET /server/version-history",
        "GET /server/features",
        "GET /server/config",
        "GET /server/media-types",
        "GET /public/config",
    ] {
        let path = route.split_once(' ').unwrap().1;
        let response = client.get(server.api(path)).send().await.unwrap();
        assert_eq!(response.status(), 200, "{route}");
        let value = spec.check_response(route, response).await;
        if route == "GET /server/version" {
            let (major, minor, patch) = kho_anh_server::IMMICH_VERSION;
            assert_eq!(
                (&value["major"], &value["minor"], &value["patch"]),
                (&json!(major), &json!(minor), &json!(patch))
            );
            assert_eq!(
                spec.declared_tag(),
                kho_anh_server::IMMICH_TAG,
                "bump the fixture with the version"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_lines_match_their_schemas() {
    let (server, spec) = (TestServer::start(), Spec::load());
    let client = common::logged_in_phone(&server).await;
    let photo = Upload::new("IMG_0001.HEIC", content(1, 2048))
        .store(&server, &client)
        .await;
    let video = Upload::new("IMG_0001.MOV", content(2, 2048))
        .field("visibility", "hidden")
        .store(&server, &client)
        .await;
    let album = client
        .post(server.api("/albums"))
        .json(&json!({ "albumName": "Recents", "assetIds": [photo, video] }))
        .send()
        .await
        .unwrap();
    assert_eq!(album.status(), 201);
    let metadata = client
        .put(server.api("/assets/metadata"))
        .json(&json!({ "items": [{ "assetId": photo, "key": "mobile-app", "value": { "iCloudId": "abc" } }] }))
        .send()
        .await
        .unwrap();
    assert_eq!(metadata.status(), 200);
    spec.check_named("SyncStreamDto", &json!({ "types": MOBILE_SYNC_TYPES }));

    let lines = common::sync_without_ack(&server, &client, false).await;
    let mut seen = BTreeSet::new();
    for line in &lines {
        let entity_type = line["type"].as_str().unwrap();
        spec.check_named("SyncEntityType", &line["type"]);
        assert!(line["ack"].as_str().unwrap().starts_with(&format!("{entity_type}|")));
        let schema = match entity_type {
            "AuthUserV2" => "SyncAuthUserV2",
            "UserV1" => "SyncUserV1",
            "AssetV2" => "SyncAssetV2",
            "AssetExifV1" => "SyncAssetExifV1",
            "AssetMetadataV1" => "SyncAssetMetadataV1",
            "AlbumV3" => "SyncAlbumV3",
            "AlbumUserV1" => "SyncAlbumUserV1",
            "AlbumToAssetV1" => "SyncAlbumToAssetV1",
            "SyncCompleteV1" => "SyncCompleteV1",
            other => panic!("unexpected sync line {other}"),
        };
        spec.check_named(schema, &line["data"]);
        seen.insert(entity_type);
    }
    assert_eq!(seen.len(), 9, "every kind of line was produced: {seen:?}");

    // Older request types the same app falls back to.
    let older = client
        .post(server.api("/sync/stream"))
        .json(&json!({ "types": ["AuthUsersV1", "AlbumsV2"] }))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    for line in older.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()) {
        match line["type"].as_str().unwrap() {
            "AuthUserV1" => spec.check_named("SyncAuthUserV1", &line["data"]),
            "AlbumV2" => spec.check_named("SyncAlbumV2", &line["data"]),
            "SyncCompleteV1" => {}
            other => panic!("unexpected sync line {other}"),
        }
    }
}

#[test]
fn the_validator_does_reject_wrong_shapes() {
    let spec = Spec::load();
    let wrong = [
        (
            "AssetMediaResponseDto",
            json!({ "id": "not-a-uuid", "status": "created" }),
        ),
        (
            "AssetMediaResponseDto",
            json!({ "id": "7b9c2f0e-9a53-4c57-8f0b-0a8a4b6a2f11", "status": "stored" }),
        ),
        ("ServerPingResponse", json!({})),
        ("SyncAssetV2", json!({ "id": "7b9c2f0e-9a53-4c57-8f0b-0a8a4b6a2f11" })),
    ];
    for (schema, value) in wrong {
        let outcome = std::panic::catch_unwind(|| Spec::load().check_named(schema, &value));
        assert!(outcome.is_err(), "{schema} accepted {value}");
    }
    spec.check_named(
        "AssetMediaResponseDto",
        &json!({ "id": "7b9c2f0e-9a53-4c57-8f0b-0a8a4b6a2f11", "status": "created" }),
    );
}
