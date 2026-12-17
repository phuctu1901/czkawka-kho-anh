//! Request handling of the fake Google endpoints.

use std::{collections::HashMap, net::TcpStream, sync::Mutex};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    FOLDER_MIME, FakeFile, GRANULARITY, Inner, Session,
    http::{Request, Response, read_body},
};

fn file_json(file: &FakeFile) -> Value {
    let mut value = json!({
        "id": file.id,
        "name": file.name,
        "trashed": file.trashed,
        "createdTime": format!("2026-12-17T00:00:{:02}.{:03}Z", file.created / 1000 % 60, file.created % 1000),
    });
    if !file.is_folder() {
        value["size"] = json!(file.data.len().to_string());
        value["md5Checksum"] = json!(crate::md5_hex(&file.data));
    }
    value
}

fn form(body: &[u8]) -> HashMap<String, String> {
    url::form_urlencoded::parse(body).into_owned().collect()
}

/// Text between `start` and the next unescaped quote.
fn quoted_after<'a>(query: &'a str, start: &str) -> Option<&'a str> {
    let rest = &query[query.find(start)? + start.len()..];
    rest.find('\'').map(|end| &rest[..end])
}

/// Returns `None` when the connection must be dropped without an answer.
pub fn handle(inner: &Mutex<Inner>, base: &str, stream: &mut TcpStream, request: &mut Request) -> Option<Response> {
    let range = request
        .header("range")
        .map_or_else(String::new, |range| format!(" range={range}"));
    inner
        .lock()
        .unwrap()
        .log
        .push(format!("{} {}{range}", request.method, request.path));
    if request.path == "/token" {
        let body = read_body(stream, request, u64::MAX);
        return Some(token(&mut inner.lock().unwrap(), &form(&body)));
    }
    if request.path == "/revoke" {
        let body = read_body(stream, request, u64::MAX);
        if let Some(token) = form(&body).get("token") {
            inner.lock().unwrap().refresh_tokens.remove(token);
        }
        return Some(Response::new(200));
    }
    let is_chunk = request.method == "PUT"
        && request
            .header("content-range")
            .is_some_and(|range| !range.starts_with("bytes */"));
    let rejection = reject(&mut inner.lock().unwrap(), request);
    if let Some(response) = rejection {
        // Drain the body so the client reads the answer instead of a connection reset.
        read_body(stream, request, u64::MAX);
        return Some(response);
    }
    if is_chunk {
        return upload_chunk(inner, stream, request);
    }
    let body = read_body(stream, request, u64::MAX);
    let mut state = inner.lock().unwrap();
    let id = request.path.strip_prefix("/drive/v3/files/").map(str::to_owned);
    Some(match (request.method.as_str(), request.path.as_str(), id) {
        ("GET", "/drive/v3/about", _) => Response::json(
            200,
            &json!({ "user": { "emailAddress": "owner@example.com" }, "storageQuota": { "limit": "214748364800", "usage": "1048576" } }),
        ),
        ("GET", "/drive/v3/files", _) => list(&state, request),
        ("POST", "/drive/v3/files", _) => create_folder(&mut state, &body),
        ("POST", "/upload/drive/v3/files", _) => start_session(&mut state, base, request, &body),
        ("PUT", "/upload/drive/v3/files", _) => session_status(&state, request),
        ("GET", _, Some(id)) if request.query("alt") == Some("media") => download(&mut state, &id, request),
        ("GET", _, Some(id)) => state.files.get(&id).map_or_else(
            || Response::error(404, "notFound"),
            |file| Response::json(200, &file_json(file)),
        ),
        ("DELETE", _, Some(id)) => {
            if state.files.remove(&id).is_some() {
                Response::new(204)
            } else {
                Response::error(404, "notFound")
            }
        }
        ("PATCH", _, Some(id)) => match state.files.get_mut(&id) {
            Some(file) => {
                let patch: Value = serde_json::from_slice(&body).unwrap();
                file.trashed = patch["trashed"].as_bool().unwrap_or(file.trashed);
                Response::json(200, &json!({ "id": file.id }))
            }
            None => Response::error(404, "notFound"),
        },
        _ => Response::error(400, "badRequest"),
    })
}

/// Authentication and injected faults, checked before a request is handled.
fn reject(state: &mut Inner, request: &Request) -> Option<Response> {
    let bearer = request
        .header("authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    if !state.access_tokens.contains(bearer) {
        return Some(Response::error(401, "authError"));
    }
    let fault = state.faults.iter_mut().find(|fault| {
        fault.remaining > 0 && fault.method == request.method && request.path.contains(fault.path_contains)
    })?;
    fault.remaining -= 1;
    Some(Response::error(fault.status, fault.reason))
}

fn token(state: &mut Inner, form: &HashMap<String, String>) -> Response {
    let field = |name: &str| form.get(name).map_or("", String::as_str);
    let oauth_error = |code: &str| {
        Response::json(
            400,
            &json!({ "error": code, "error_description": format!("fake {code}") }),
        )
    };
    if field("client_id") != "test-client" || field("client_secret") != "test-secret" {
        return Response::json(401, &json!({ "error": "invalid_client" }));
    }
    let mut answer =
        json!({ "expires_in": 3599, "token_type": "Bearer", "scope": "https://www.googleapis.com/auth/drive.file" });
    match field("grant_type") {
        "authorization_code" => {
            let Some(challenge) = state.codes.remove(field("code")) else {
                return oauth_error("invalid_grant");
            };
            let verifier = field("code_verifier");
            let pkce_ok = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) == challenge
                && (43..=128).contains(&verifier.len());
            if !pkce_ok || !field("redirect_uri").starts_with("http://127.0.0.1:") {
                return oauth_error("invalid_grant");
            }
            let refresh = state.new_id("refresh-");
            state.refresh_tokens.insert(refresh.clone());
            answer["refresh_token"] = json!(refresh);
        }
        "refresh_token" => {
            if !state.refresh_tokens.contains(field("refresh_token")) {
                return oauth_error("invalid_grant");
            }
            state.refreshes += 1;
        }
        _ => return oauth_error("unsupported_grant_type"),
    }
    let access = state.new_id("access-");
    state.access_tokens.insert(access.clone());
    answer["access_token"] = json!(access);
    Response::json(200, &answer)
}

fn list(state: &Inner, request: &Request) -> Response {
    let query = request.query("q").unwrap_or_default();
    assert!(
        query.contains("trashed = false"),
        "listings must skip the trash: {query}"
    );
    let name = quoted_after(query, "name = '");
    let parent = query.find("' in parents").map(|end| {
        let before = &query[..end];
        &before[before.rfind('\'').unwrap() + 1..]
    });
    let property = quoted_after(query, "key = '").zip(quoted_after(query, "value = '"));
    let mut matches: Vec<&FakeFile> = state
        .files
        .values()
        .filter(|file| !file.trashed)
        .filter(|file| name.is_none_or(|name| file.name == name))
        .filter(|file| parent.is_none_or(|parent| file.parents.iter().any(|candidate| candidate == parent)))
        .filter(|file| property.is_none_or(|(key, value)| file.properties.get(key).is_some_and(|found| found == value)))
        .collect();
    matches.sort_by_key(|file| file.created);
    let start: usize = request
        .query("pageToken")
        .and_then(|token| token.parse().ok())
        .unwrap_or(0);
    let page: Vec<Value> = matches
        .iter()
        .skip(start)
        .take(state.list_page_size)
        .map(|file| file_json(file))
        .collect();
    let mut answer = json!({ "files": page });
    if start + state.list_page_size < matches.len() {
        answer["nextPageToken"] = json!((start + state.list_page_size).to_string());
    }
    Response::json(200, &answer)
}

fn properties_of(metadata: &Value) -> HashMap<String, String> {
    metadata["appProperties"].as_object().map_or_else(HashMap::new, |map| {
        map.iter()
            .map(|(key, value)| (key.clone(), value.as_str().unwrap_or_default().to_owned()))
            .collect()
    })
}

fn parents_of(metadata: &Value) -> Vec<String> {
    metadata["parents"].as_array().map_or_else(
        || vec!["root".to_owned()],
        |parents| {
            parents
                .iter()
                .filter_map(|parent| parent.as_str().map(str::to_owned))
                .collect()
        },
    )
}

fn create_folder(state: &mut Inner, body: &[u8]) -> Response {
    let metadata: Value = serde_json::from_slice(body).unwrap();
    assert_eq!(
        metadata["mimeType"], FOLDER_MIME,
        "metadata-only creation is for folders"
    );
    let parents = parents_of(&metadata);
    if parents
        .iter()
        .any(|parent| parent != "root" && !state.files.contains_key(parent))
    {
        return Response::error(404, "notFound");
    }
    let file = FakeFile {
        id: state.new_id("folder-"),
        name: metadata["name"].as_str().unwrap().to_owned(),
        parents,
        mime: FOLDER_MIME.to_owned(),
        data: Vec::new(),
        properties: properties_of(&metadata),
        trashed: false,
        created: state.next_id,
    };
    let answer = Response::json(200, &file_json(&file));
    state.files.insert(file.id.clone(), file);
    answer
}

fn start_session(state: &mut Inner, base: &str, request: &Request, body: &[u8]) -> Response {
    assert_eq!(request.query("uploadType"), Some("resumable"));
    let metadata: Value = serde_json::from_slice(body).unwrap();
    let parents = parents_of(&metadata);
    if parents.iter().any(|parent| !state.files.contains_key(parent)) {
        return Response::error(404, "notFound");
    }
    let upload_id = state.new_id("session-");
    state.sessions.insert(
        upload_id.clone(),
        Session {
            name: metadata["name"].as_str().unwrap().to_owned(),
            parents,
            properties: properties_of(&metadata),
            total: request.header("x-upload-content-length").unwrap().parse().unwrap(),
            data: Vec::new(),
            file_id: None,
        },
    );
    Response::new(200).header(
        "Location",
        format!("{base}/upload/drive/v3/files?uploadType=resumable&upload_id={upload_id}"),
    )
}

fn incomplete(received: usize) -> Response {
    let response = Response::new(308);
    if received == 0 {
        response
    } else {
        response.header("Range", format!("bytes=0-{}", received - 1))
    }
}

fn session_status(state: &Inner, request: &Request) -> Response {
    let Some(session) = request.query("upload_id").and_then(|id| state.sessions.get(id)) else {
        return Response::error(404, "notFound");
    };
    match &session.file_id {
        Some(file_id) => Response::json(200, &file_json(&state.files[file_id])),
        None => incomplete(session.data.len()),
    }
}

/// `bytes <first>-<last>/<total>`
fn parse_content_range(header: &str) -> (usize, usize, u64) {
    let (range, total) = header.strip_prefix("bytes ").unwrap().split_once('/').unwrap();
    let (first, last) = range.split_once('-').unwrap();
    (first.parse().unwrap(), last.parse().unwrap(), total.parse().unwrap())
}

fn upload_chunk(inner: &Mutex<Inner>, stream: &mut TcpStream, request: &mut Request) -> Option<Response> {
    let (first, last, total) = parse_content_range(request.header("content-range").unwrap());
    assert_eq!(
        request.content_length,
        (last - first + 1) as u64,
        "Content-Length must match Content-Range"
    );
    let cut = inner.lock().unwrap().upload_cuts.pop_front();
    let body = read_body(stream, request, cut.unwrap_or(u64::MAX));
    let mut state = inner.lock().unwrap();
    state.upload_bytes_received += body.len() as u64;
    let upload_id = request.query("upload_id").unwrap_or_default().to_owned();
    let Some(session) = state.sessions.get_mut(&upload_id) else {
        return Some(Response::error(404, "notFound"));
    };
    assert_eq!(total, session.total);
    if first != session.data.len() {
        return Some(incomplete(session.data.len()));
    }
    if cut.is_some() || (body.len() as u64) < request.content_length {
        // The connection died mid-chunk (injected, or the client went away); like Drive, keep
        // only whole 256 KiB blocks.
        let kept = body.len() / GRANULARITY * GRANULARITY;
        session.data.extend_from_slice(&body[..kept]);
        return None;
    }
    let is_last = last as u64 + 1 == total;
    assert!(
        is_last || body.len().is_multiple_of(GRANULARITY),
        "non-final chunks must be multiples of 256 KiB"
    );
    session.data.extend_from_slice(&body);
    if !is_last {
        return Some(incomplete(session.data.len()));
    }
    let mut file = FakeFile {
        id: String::new(),
        name: session.name.clone(),
        parents: session.parents.clone(),
        mime: "application/octet-stream".to_owned(),
        data: std::mem::take(&mut session.data),
        properties: session.properties.clone(),
        trashed: false,
        created: 0,
    };
    file.id = state.new_id("file-");
    file.created = state.next_id;
    if std::mem::take(&mut state.corrupt_next_upload) {
        let middle = file.data.len() / 2;
        file.data[middle] ^= 0xff;
    }
    let answer = Response::json(200, &file_json(&file));
    state.sessions.get_mut(&upload_id).unwrap().file_id = Some(file.id.clone());
    state.files.insert(file.id.clone(), file);
    Some(answer)
}

fn download(state: &mut Inner, id: &str, request: &Request) -> Response {
    let Some(file) = state.files.get(id).filter(|file| !file.trashed) else {
        return Response::error(404, "notFound");
    };
    let start: usize = request
        .header("range")
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.strip_suffix('-'))
        .map_or(0, |start| start.parse().unwrap());
    if start >= file.data.len() {
        return Response::error(416, "requestedRangeNotSatisfiable");
    }
    let mut response = Response::new(206);
    response.headers.push((
        "Content-Range".to_owned(),
        format!("bytes {start}-{}/{}", file.data.len() - 1, file.data.len()),
    ));
    response.body = file.data[start..].to_vec();
    response.cut_body_at = state.download_cuts.pop_front();
    response
}
