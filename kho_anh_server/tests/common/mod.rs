//! Shared by the integration tests: a server on an ephemeral loopback port over temporary folders, the requests
//! the Immich clients make, and the vendored `OpenAPI` schemas to hold the answers against.
#![allow(dead_code, reason = "each test binary uses its own part of the helpers")]

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use kho_anh_server::{Config, Handle, LibrarySink, Server, ServerEvent, Store};
use reqwest::{
    Client, Response,
    multipart::{Form, Part},
};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tempfile::TempDir;

pub const EMAIL: &str = "owner@example.com";
pub const PASSWORD: &str = "correct horse battery";

/// Every request type the phone app of the traced release asks the sync stream for.
pub const MOBILE_SYNC_TYPES: &[&str] = &[
    "AuthUsersV2",
    "UsersV1",
    "AssetsV2",
    "AssetExifsV1",
    "AssetEditsV1",
    "AssetMetadataV1",
    "PartnersV1",
    "PartnerAssetsV2",
    "PartnerAssetExifsV1",
    "AlbumsV3",
    "AlbumUsersV1",
    "AlbumAssetsV2",
    "AlbumAssetExifsV1",
    "AlbumToAssetsV1",
    "MemoriesV2",
    "MemoryToAssetsV2",
    "StacksV1",
    "PartnerStacksV1",
    "UserMetadataV1",
    "PeopleV1",
    "AssetFacesV3",
    "AssetOcrV1",
];

pub struct TestServer {
    pub handle: Handle,
    pub data: TempDir,
    pub library: TempDir,
    pub events: Arc<Mutex<Vec<ServerEvent>>>,
}

impl TestServer {
    pub fn start() -> Self {
        Self::start_with(|_| {})
    }

    pub fn start_with(adjust: impl FnOnce(&mut Config)) -> Self {
        let (data, library) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        Store::open(data.path())
            .unwrap()
            .set_owner(EMAIL, PASSWORD, "Owner")
            .unwrap();
        Self::start_in(data, library, adjust)
    }

    pub fn start_in(data: TempDir, library: TempDir, adjust: impl FnOnce(&mut Config)) -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut config = Config::new(data.path(), Arc::new(LibrarySink::new(library.path())));
        config.bind = "127.0.0.1".parse().unwrap();
        config.port = 0;
        config.free_space_floor = 0;
        config.limits.shutdown_grace = Duration::from_millis(500);
        let sink = Arc::clone(&events);
        config.on_event = Some(Arc::new(move |event| sink.lock().unwrap().push(event.clone())));
        adjust(&mut config);
        let handle = Server::start(config).unwrap();
        Self {
            handle,
            data,
            library,
            events,
        }
    }

    /// Stops the server and starts a new one over the same folders, as after quitting the Mac app.
    pub fn restart(self) -> Self {
        let Self {
            handle, data, library, ..
        } = self;
        handle.stop();
        drop(handle);
        Self::start_in(data, library, |_| {})
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.handle.local_addr())
    }

    pub fn api(&self, path: &str) -> String {
        self.url(&format!("/api{path}"))
    }

    pub fn events(&self) -> Vec<ServerEvent> {
        self.events.lock().unwrap().clone()
    }

    /// Every file under the library, relative, sorted; the work folder is left out.
    pub fn library_files(&self) -> Vec<String> {
        let mut files = Vec::new();
        collect_files(self.library.path(), self.library.path(), &mut files);
        files.retain(|file| !file.starts_with(kho_anh_server::WORK_FOLDER));
        files.sort();
        files
    }

    pub fn staged_files(&self) -> Vec<PathBuf> {
        let staging = self
            .library
            .path()
            .join(kho_anh_server::WORK_FOLDER)
            .join(kho_anh_server::STAGING_FOLDER);
        std::fs::read_dir(staging).map_or_else(
            |_| Vec::new(),
            |entries| entries.map(|entry| entry.unwrap().path()).collect(),
        )
    }
}

fn collect_files(root: &Path, folder: &Path, files: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_files(root, &path, files);
        } else {
            files.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
        }
    }
}

/// A client like the phone app: cookies kept, its device headers on every request.
pub fn phone_client() -> Client {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("deviceModel", "iPhone15,2".parse().unwrap());
    headers.insert("deviceType", "iOS".parse().unwrap());
    Client::builder()
        .cookie_store(true)
        .user_agent("immich-ios/4.0.1")
        .default_headers(headers)
        .build()
        .unwrap()
}

pub fn plain_client() -> Client {
    Client::builder().build().unwrap()
}

pub async fn login(server: &TestServer, client: &Client) -> Value {
    let response = client
        .post(server.api("/auth/login"))
        .json(&json!({ "email": EMAIL, "password": PASSWORD }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    response.json().await.unwrap()
}

pub async fn logged_in_phone(server: &TestServer) -> Client {
    let client = phone_client();
    login(server, &client).await;
    client
}

/// Bytes that differ per seed; the server never looks inside a file.
pub fn content(seed: u8, length: usize) -> Vec<u8> {
    (0..length)
        .map(|index| seed.wrapping_add((index % 251) as u8))
        .collect()
}

pub fn sha1_base64(bytes: &[u8]) -> String {
    STANDARD.encode(Sha1::digest(bytes))
}

pub fn sha1_hex(bytes: &[u8]) -> String {
    hex::encode(Sha1::digest(bytes))
}

/// One upload as the phone app builds it.
pub struct Upload<'a> {
    pub file_name: &'a str,
    pub bytes: Vec<u8>,
    pub created: &'a str,
    pub fields: Vec<(&'a str, String)>,
}

impl<'a> Upload<'a> {
    pub fn new(file_name: &'a str, bytes: Vec<u8>) -> Self {
        Self {
            file_name,
            bytes,
            created: "2024-03-05T03:00:00.000Z",
            fields: Vec::new(),
        }
    }

    pub fn created(mut self, created: &'a str) -> Self {
        self.created = created;
        self
    }

    pub fn field(mut self, name: &'a str, value: impl Into<String>) -> Self {
        self.fields.push((name, value.into()));
        self
    }

    pub fn form(self) -> Form {
        let mut form = Form::new()
            .text("fileCreatedAt", self.created.to_string())
            .text("fileModifiedAt", self.created.to_string())
            .text("isFavorite", "false")
            .text("duration", "0");
        for (name, value) in self.fields {
            form = form.text(name.to_string(), value);
        }
        form.part(
            "assetData",
            Part::bytes(self.bytes).file_name(self.file_name.to_string()),
        )
    }

    pub async fn send(self, server: &TestServer, client: &Client) -> Response {
        client
            .post(server.api("/assets"))
            .multipart(self.form())
            .send()
            .await
            .unwrap()
    }

    /// Sends and expects `201 created`; returns the asset id.
    pub async fn store(self, server: &TestServer, client: &Client) -> String {
        let response = self.send(server, client).await;
        assert_eq!(response.status(), 201);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["status"], "created");
        body["id"].as_str().unwrap().to_string()
    }
}

/// One sync round as the phone does it: stream, then acknowledge the last line of every type.
pub async fn sync(server: &TestServer, client: &Client, reset: bool) -> Vec<Value> {
    let lines = sync_without_ack(server, client, reset).await;
    let mut acks: Vec<&str> = Vec::new();
    for pair in lines.windows(2) {
        if pair[0]["type"] != pair[1]["type"] {
            acks.push(pair[0]["ack"].as_str().unwrap());
        }
    }
    acks.push(lines.last().unwrap()["ack"].as_str().unwrap());
    let response = client
        .post(server.api("/sync/ack"))
        .json(&json!({ "acks": acks }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 204);
    lines
}

pub async fn sync_without_ack(server: &TestServer, client: &Client, reset: bool) -> Vec<Value> {
    let mut body = json!({ "types": MOBILE_SYNC_TYPES });
    if reset {
        body["reset"] = Value::Bool(true);
    }
    let response = client
        .post(server.api("/sync/stream"))
        .header("Accept", "application/jsonlines+json")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "application/jsonlines+json");
    let text = response.text().await.unwrap();
    let lines: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(
        lines.last().unwrap()["type"],
        "SyncCompleteV1",
        "a stream always ends complete"
    );
    lines
}

pub fn of_type<'a>(lines: &'a [Value], entity_type: &str) -> Vec<&'a Value> {
    lines.iter().filter(|line| line["type"] == entity_type).collect()
}

/// The vendored subset of the Immich `OpenAPI` document.
pub struct Spec {
    document: Value,
}

impl Spec {
    pub fn load() -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/immich-openapi-subset.json");
        Self {
            document: serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap(),
        }
    }

    pub fn declared_tag(&self) -> String {
        self.document["tag"].as_str().unwrap().to_string()
    }

    pub fn routes(&self) -> Vec<String> {
        self.document["responses"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    }

    /// The declared answers of a route: status to schema (`null` when the answer has no JSON body).
    pub fn declared(&self, route: &str) -> &serde_json::Map<String, Value> {
        self.document["responses"][route]
            .as_object()
            .unwrap_or_else(|| panic!("{route} is not in the vendored spec"))
    }

    fn check(&self, schema: &Value, value: &Value, what: &str) {
        let mut root = schema.clone();
        root["components"] = json!({ "schemas": self.document["schemas"] });
        let validator = jsonschema::options()
            .should_validate_formats(true)
            .build(&root)
            .unwrap_or_else(|error| panic!("schema of {what} does not compile: {error}"));
        let errors: Vec<String> = validator
            .iter_errors(value)
            .map(|error| format!("{} at {}", error, error.instance_path))
            .collect();
        assert!(
            errors.is_empty(),
            "{what} does not match its schema: {errors:#?}\n{value:#}"
        );
    }

    pub fn check_named(&self, schema_name: &str, value: &Value) {
        assert!(
            self.document["schemas"].get(schema_name).is_some(),
            "{schema_name} is not vendored"
        );
        let schema = json!({ "$ref": format!("#/components/schemas/{schema_name}") });
        self.check(&schema, value, schema_name);
    }

    /// Holds an answer against what the spec declares for that route and status.
    pub async fn check_response(&self, route: &str, response: Response) -> Value {
        let status = response.status().as_u16().to_string();
        let declared = self.declared(route);
        let schema = declared
            .get(&status)
            .unwrap_or_else(|| panic!("{route} answered {status}, the spec declares {:?}", declared.keys()));
        let text = response.text().await.unwrap();
        if schema.is_null() {
            return Value::Null;
        }
        let value: Value =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{route} did not answer JSON ({error}): {text}"));
        self.check(schema, &value, route);
        value
    }
}

/// Immich's error body: `{"message": ...}` with a correlation id header.
pub async fn assert_error(response: Response, status: u16) -> String {
    assert_eq!(response.status().as_u16(), status);
    assert!(response.headers().contains_key("x-correlation-id"));
    let body: Value = response.json().await.unwrap();
    body["message"].as_str().expect("an error has a message").to_string()
}
