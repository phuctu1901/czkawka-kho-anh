//! A local stand-in for Google's OAuth and Drive v3 endpoints with fault injection.

mod http;
mod routes;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    net::{Shutdown, TcpListener},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

pub const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
/// Real Drive persists resumable data in multiples of 256 KiB.
pub const GRANULARITY: usize = 256 * 1024;

#[derive(Clone, Debug)]
pub struct FakeFile {
    pub id: String,
    pub name: String,
    pub parents: Vec<String>,
    pub mime: String,
    pub data: Vec<u8>,
    pub properties: HashMap<String, String>,
    pub trashed: bool,
    pub created: u64,
}

impl FakeFile {
    pub fn is_folder(&self) -> bool {
        self.mime == FOLDER_MIME
    }
}

pub struct Session {
    pub name: String,
    pub parents: Vec<String>,
    pub properties: HashMap<String, String>,
    pub total: u64,
    pub data: Vec<u8>,
    pub file_id: Option<String>,
}

/// Answer the next `remaining` matching requests with `status` instead of handling them.
pub struct Fault {
    pub method: &'static str,
    pub path_contains: &'static str,
    pub status: u16,
    pub reason: &'static str,
    pub remaining: u32,
}

#[derive(Default)]
pub struct Inner {
    pub files: HashMap<String, FakeFile>,
    pub sessions: HashMap<String, Session>,
    pub next_id: u64,
    pub access_tokens: HashSet<String>,
    pub refresh_tokens: HashSet<String>,
    /// Authorization code -> PKCE challenge it was issued for.
    pub codes: HashMap<String, String>,
    pub refreshes: u32,
    pub faults: Vec<Fault>,
    /// Each entry makes one upload chunk lose its connection after that many body bytes.
    pub upload_cuts: VecDeque<u64>,
    /// Each entry makes one download lose its connection after that many body bytes.
    pub download_cuts: VecDeque<usize>,
    pub corrupt_next_upload: bool,
    pub list_page_size: usize,
    /// `METHOD path` of every request, in order.
    pub log: Vec<String>,
    /// Ciphertext bytes received in upload chunk bodies, including bytes later re-sent.
    pub upload_bytes_received: u64,
}

impl Inner {
    pub fn new_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}{}", self.next_id)
    }
}

pub struct FakeDrive {
    pub base_url: String,
    inner: Arc<Mutex<Inner>>,
    shutdown: Arc<AtomicBool>,
    address: std::net::SocketAddr,
}

impl FakeDrive {
    pub fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let base_url = format!("http://{address}");
        let inner = Arc::new(Mutex::new(Inner {
            list_page_size: 1000,
            ..Inner::default()
        }));
        let shutdown = Arc::new(AtomicBool::new(false));
        let (thread_inner, thread_shutdown, thread_base) =
            (Arc::clone(&inner), Arc::clone(&shutdown), base_url.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                if thread_shutdown.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(mut stream) = stream else { continue };
                let (inner, base) = (Arc::clone(&thread_inner), thread_base.clone());
                thread::spawn(move || {
                    if let Some(mut request) = http::read_request(&mut stream) {
                        match routes::handle(&inner, &base, &mut stream, &mut request) {
                            Some(response) => http::write_response(&mut stream, &response),
                            None => drop(stream.shutdown(Shutdown::Both)),
                        }
                    }
                });
            }
        });
        Self {
            base_url,
            inner,
            shutdown,
            address,
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    /// Registers an authorization code the "browser" will bring back, bound to a PKCE challenge.
    pub fn issue_code(&self, code: &str, challenge: &str) {
        self.lock().codes.insert(code.to_owned(), challenge.to_owned());
    }

    pub fn fail_next(
        &self,
        method: &'static str,
        path_contains: &'static str,
        status: u16,
        reason: &'static str,
        times: u32,
    ) {
        self.lock().faults.push(Fault {
            method,
            path_contains,
            status,
            reason,
            remaining: times,
        });
    }

    pub fn cut_next_upload_after(&self, bytes: u64) {
        self.lock().upload_cuts.push_back(bytes);
    }

    pub fn cut_next_download_after(&self, bytes: usize) {
        self.lock().download_cuts.push_back(bytes);
    }

    pub fn corrupt_next_upload(&self) {
        self.lock().corrupt_next_upload = true;
    }

    pub fn expire_access_tokens(&self) {
        self.lock().access_tokens.clear();
    }

    pub fn revoke_refresh_tokens(&self) {
        let mut inner = self.lock();
        inner.refresh_tokens.clear();
        inner.access_tokens.clear();
    }

    pub fn expire_sessions(&self) {
        self.lock().sessions.clear();
    }

    pub fn set_list_page_size(&self, size: usize) {
        self.lock().list_page_size = size;
    }

    pub fn count(&self, method: &str, path_contains: &str) -> usize {
        let prefix = format!("{method} ");
        self.lock()
            .log
            .iter()
            .filter(|entry| entry.starts_with(&prefix) && entry.contains(path_contains))
            .count()
    }

    pub fn refreshes(&self) -> u32 {
        self.lock().refreshes
    }

    pub fn upload_bytes_received(&self) -> u64 {
        self.lock().upload_bytes_received
    }

    /// Non-folder, non-trashed files whose parent folder is called `folder_name`.
    pub fn files_in(&self, folder_name: &str) -> Vec<FakeFile> {
        let inner = self.lock();
        let folder_ids: HashSet<&str> = inner
            .files
            .values()
            .filter(|file| file.is_folder() && file.name == folder_name)
            .map(|file| file.id.as_str())
            .collect();
        let mut files: Vec<FakeFile> = inner
            .files
            .values()
            .filter(|file| {
                !file.is_folder()
                    && !file.trashed
                    && file.parents.iter().any(|parent| folder_ids.contains(parent.as_str()))
            })
            .cloned()
            .collect();
        files.sort_by(|a, b| a.name.cmp(&b.name));
        files
    }

    /// Every stored object of the backup (files inside the two-hex shard folders).
    pub fn objects(&self) -> Vec<FakeFile> {
        let inner = self.lock();
        let mut files: Vec<FakeFile> = inner
            .files
            .values()
            .filter(|file| {
                !file.is_folder()
                    && !file.trashed
                    && file.properties.get("khoAnhRole").is_some_and(|role| role == "object")
            })
            .cloned()
            .collect();
        files.sort_by(|a, b| a.name.cmp(&b.name));
        files
    }

    pub fn folders(&self) -> Vec<FakeFile> {
        self.lock()
            .files
            .values()
            .filter(|file| file.is_folder() && !file.trashed)
            .cloned()
            .collect()
    }

    pub fn file(&self, id: &str) -> Option<FakeFile> {
        self.lock().files.get(id).cloned()
    }

    pub fn remove_file(&self, id: &str) {
        self.lock().files.remove(id);
    }
}

impl Drop for FakeDrive {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        // Wakes the accept loop so it sees the flag.
        drop(std::net::TcpStream::connect(self.address));
    }
}
