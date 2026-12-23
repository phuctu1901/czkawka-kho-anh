//! Who gets in and what the server shows to everyone else: credentials, rate limiting, unknown routes, and
//! the start/stop lifecycle.
#![expect(clippy::unwrap_used, reason = "test helpers, a failure should abort the test")]
#![expect(clippy::indexing_slicing, reason = "test helpers, a failure should abort the test")]

mod common;

use std::time::Duration;

use common::{EMAIL, PASSWORD, TestServer, Upload, assert_error, content};
use kho_anh_server::ServerEvent;
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_gets_in() {
    let server = TestServer::start();
    let stranger = common::plain_client();
    let protected = [
        ("GET", "/users/me"),
        ("POST", "/assets"),
        ("POST", "/sync/stream"),
        ("POST", "/assets/bulk-upload-check"),
        ("GET", "/albums"),
        ("GET", "/server/storage"),
        ("GET", "/timeline/buckets"),
        ("GET", "/socket.io/?EIO=4&transport=websocket"),
        ("GET", "/no/such/route"),
        ("POST", "/auth/validateToken"),
        ("POST", "/auth/logout"),
    ];
    for (method, path) in protected {
        let request = |client: &reqwest::Client| client.request(method.parse().unwrap(), server.api(path));
        assert_error(request(&stranger).send().await.unwrap(), 401).await;
        for (header, value) in [
            ("x-immich-user-token", "made-up"),
            ("x-api-key", "made-up"),
            ("Authorization", "Bearer made-up"),
            ("Cookie", "immich_access_token=made-up"),
        ] {
            let response = request(&stranger).header(header, value).send().await.unwrap();
            assert_error(response, 401).await;
        }
    }
    assert!(server.library_files().is_empty());

    // Every way a real token may arrive.
    let token = common::login(&server, &common::phone_client()).await["accessToken"]
        .as_str()
        .unwrap()
        .to_string();
    let me = |name: &str, value: String| stranger.get(server.api("/users/me")).header(name, value).send();
    assert_eq!(me("x-immich-user-token", token.clone()).await.unwrap().status(), 200);
    assert_eq!(me("x-immich-session-token", token.clone()).await.unwrap().status(), 200);
    assert_eq!(
        me("Authorization", format!("Bearer {token}")).await.unwrap().status(),
        200
    );
    assert_eq!(
        me("Cookie", format!("immich_access_token={token}"))
            .await
            .unwrap()
            .status(),
        200
    );

    // A web page elsewhere cannot use the cookie for a state-changing request.
    let cross = stranger
        .post(server.api("/auth/logout"))
        .header("Cookie", format!("immich_access_token={token}"))
        .header("Origin", "http://evil.example")
        .send()
        .await
        .unwrap();
    assert_error(cross, 403).await;
    assert!(
        !cross_origin_headers(&server, &stranger).await,
        "no CORS grant for other origins"
    );

    // API keys work for uploads but not for the session-bound sync.
    let key = server.handle.store().create_api_key("cli").unwrap();
    let with_key = |path: &str| stranger.post(server.api(path)).header("x-api-key", &key.secret);
    let sync_with_key = with_key("/sync/stream")
        .json(&json!({ "types": ["AssetsV2"] }))
        .send()
        .await
        .unwrap();
    assert_error(sync_with_key, 403).await;
    let upload = with_key("/assets")
        .multipart(Upload::new("k.jpg", content(1, 100)).form())
        .send()
        .await
        .unwrap();
    assert_eq!(upload.status(), 201);
    let more_keys = with_key("/api-keys")
        .json(&json!({ "name": "x" }))
        .send()
        .await
        .unwrap();
    assert_error(more_keys, 403).await;
    server.handle.store().revoke_api_key(&key.info.id).unwrap();
    assert_error(with_key("/auth/validateToken").send().await.unwrap(), 401).await;

    // Logging out ends that session only.
    let logout = stranger
        .post(server.api("/auth/logout"))
        .header("x-immich-user-token", &token)
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), 200);
    assert_error(me("x-immich-user-token", token).await.unwrap(), 401).await;
}

async fn cross_origin_headers(server: &TestServer, client: &reqwest::Client) -> bool {
    let response = client
        .get(server.api("/server/ping"))
        .header("Origin", "http://evil.example")
        .send()
        .await
        .unwrap();
    response.headers().contains_key("access-control-allow-origin")
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_logins_are_rate_limited() {
    let server = TestServer::start_with(|config| {
        config.limits.max_failed_logins = 3;
        config.limits.login_lockout = Duration::from_millis(600);
    });
    let client = common::plain_client();
    let attempt = |email: &str, password: &str| {
        client
            .post(server.api("/auth/login"))
            .json(&json!({ "email": email, "password": password }))
            .send()
    };
    assert_eq!(attempt(EMAIL, PASSWORD).await.unwrap().status(), 201);
    for _ in 0..3 {
        let message = assert_error(attempt(EMAIL, "wrong password").await.unwrap(), 401).await;
        assert_eq!(message, "Incorrect email or password");
    }
    assert_error(attempt(EMAIL, PASSWORD).await.unwrap(), 429).await;
    assert!(
        server
            .events()
            .iter()
            .any(|event| matches!(event, ServerEvent::LoginFailed { locked_out: true, .. }))
    );
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_error(attempt("someone@else.example", PASSWORD).await.unwrap(), 401).await;
    assert_eq!(attempt(&EMAIL.to_uppercase(), PASSWORD).await.unwrap().status(), 201);
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_routes_answer_404_in_the_immich_shape() {
    let server = TestServer::start();
    let phone = common::logged_in_phone(&server).await;
    for (method, path) in [
        ("GET", "/api/nothing/here"),
        ("PATCH", "/api/server/ping"),
        ("DELETE", "/api/albums"),
    ] {
        let response = phone
            .request(method.parse().unwrap(), server.url(path))
            .send()
            .await
            .unwrap();
        let message = assert_error(response, 404).await;
        assert_eq!(message, format!("Cannot {method} {path}"));
    }
    // Outside the API there is nothing at all: no index, no listing.
    for path in ["/", "/index.html", "/api", "/.well-known/"] {
        let response = common::plain_client().get(server.url(path)).send().await.unwrap();
        assert!(matches!(response.status().as_u16(), 401 | 404), "{path}");
    }
    let delete = phone
        .delete(server.api("/assets"))
        .json(&json!({ "ids": [], "force": true }))
        .send()
        .await
        .unwrap();
    assert_error(delete, 400).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_logs_in_before_an_owner_exists_and_stop_frees_the_port() {
    let (data, library) = (tempfile::TempDir::new().unwrap(), tempfile::TempDir::new().unwrap());
    let server = TestServer::start_in(data, library, |_| {});
    let client = common::plain_client();
    let config: Value = client
        .get(server.api("/server/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(config["isInitialized"], false);
    let login = client
        .post(server.api("/auth/login"))
        .json(&json!({ "email": EMAIL, "password": PASSWORD }))
        .send()
        .await
        .unwrap();
    assert_error(login, 401).await;

    // The owner can be set while the server runs.
    server.handle.store().set_owner(EMAIL, PASSWORD, "Owner").unwrap();
    common::login(&server, &client).await;

    let address = server.handle.local_addr();
    server.handle.stop();
    assert!(!server.handle.is_running());
    server.handle.stop();
    client.get(server.api("/server/ping")).send().await.unwrap_err();
    std::net::TcpListener::bind(address).unwrap();
    assert!(matches!(server.events().last(), Some(ServerEvent::Stopped)));
}
