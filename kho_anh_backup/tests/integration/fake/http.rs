//! Just enough HTTP/1.1 for the fake: one request per connection, `Connection: close`.

use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{Shutdown, TcpStream},
    time::Duration,
};

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub content_length: u64,
    /// Body bytes that arrived together with the head.
    pub early_body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    pub fn query(&self, name: &str) -> Option<&str> {
        self.query.get(name).map(String::as_str)
    }
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Send only this many body bytes, then drop the connection (simulated network loss).
    pub cut_body_at: Option<usize>,
}

impl Response {
    pub fn new(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
            cut_body_at: None,
        }
    }

    pub fn json(status: u16, value: &serde_json::Value) -> Self {
        let mut response = Self::new(status);
        response
            .headers
            .push(("Content-Type".to_owned(), "application/json; charset=UTF-8".to_owned()));
        response.body = value.to_string().into_bytes();
        response
    }

    pub fn error(status: u16, reason: &str) -> Self {
        Self::json(
            status,
            &serde_json::json!({ "error": { "code": status, "message": format!("fake {reason}"), "errors": [{ "reason": reason }] } }),
        )
    }

    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }
}

pub fn read_request(stream: &mut TcpStream) -> Option<Request> {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    let mut data = Vec::new();
    let mut buffer = [0_u8; 4096];
    let head_end = loop {
        if let Some(position) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            break position;
        }
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        data.extend_from_slice(&buffer[..read]);
    };
    let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next()?.split(' ');
    let method = request_line.next()?.to_owned();
    let target = request_line.next()?;
    let url = url::Url::parse(&format!("http://fake{target}")).ok()?;
    let headers: HashMap<String, String> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_lowercase(), value.trim().to_owned()))
        .collect();
    assert!(
        !headers.contains_key("transfer-encoding"),
        "the client must send Content-Length, not chunked bodies"
    );
    Some(Request {
        method,
        path: url.path().to_owned(),
        query: url.query_pairs().into_owned().collect(),
        content_length: headers
            .get("content-length")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        headers,
        early_body: data[head_end + 4..].to_vec(),
    })
}

/// Reads the body, at most `limit` bytes of it.
pub fn read_body(stream: &mut TcpStream, request: &mut Request, limit: u64) -> Vec<u8> {
    let wanted = request.content_length.min(limit) as usize;
    let mut body = std::mem::take(&mut request.early_body);
    body.truncate(wanted);
    let mut buffer = vec![0_u8; 64 * 1024];
    while body.len() < wanted {
        let want = (wanted - body.len()).min(buffer.len());
        match stream.read(&mut buffer[..want]) {
            Ok(0) | Err(_) => break,
            Ok(read) => body.extend_from_slice(&buffer[..read]),
        }
    }
    body
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        308 => "Resume Incomplete",
        _ => "Status",
    }
}

pub fn write_response(stream: &mut TcpStream, response: &Response) {
    let headers: String = response
        .headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect::<Vec<_>>()
        .concat();
    let head = format!(
        "HTTP/1.1 {} {}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n",
        response.status,
        reason(response.status),
        response.body.len()
    );
    let body = match response.cut_body_at {
        Some(cut) => &response.body[..cut.min(response.body.len())],
        None => &response.body[..],
    };
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
}
