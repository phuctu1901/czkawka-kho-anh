//! Integration tests against a local fake of Google's OAuth and Drive endpoints.
#![expect(clippy::unwrap_used, reason = "test helpers, failures should abort")]
#![expect(clippy::indexing_slicing, reason = "test helpers, failures should abort")]
#![expect(clippy::string_slice, reason = "test helpers on ASCII protocol text")]

mod auth_tests;
mod backup_tests;
mod fake;
mod hooks_tests;
mod rename_tests;
mod resilience_tests;
mod restore_tests;
mod upload_tests;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    thread,
    time::{Duration, UNIX_EPOCH},
};

use fake::FakeDrive;
use kho_anh_backup::{
    Authenticator, BackupEngine, BackupKey, BackupOptions, DriveClient, Endpoints, MemorySecretStore, OAuthClient,
    RestoreEngine, RestoreOptions, RetryPolicy, SourceFile,
};
use tempfile::TempDir;

pub const KIB: usize = 1024;
pub static NEVER: AtomicBool = AtomicBool::new(false);

pub fn fast_retry(max_attempts: u32) -> RetryPolicy {
    RetryPolicy {
        max_attempts,
        base_delay: Duration::from_millis(5),
        max_delay: Duration::from_millis(40),
    }
}

/// Deterministic bytes that do not compress into a pattern age chunks could hide.
pub fn content(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

pub fn md5_hex(data: &[u8]) -> String {
    use md5::Digest;
    md5::Md5::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat()
}

pub fn oauth_client() -> OAuthClient {
    OAuthClient {
        client_id: "test-client".to_owned(),
        client_secret: "test-secret".to_owned(),
    }
}

/// Plays the browser: "consents", then follows the redirect to the loopback listener.
pub fn sign_in(fake: &FakeDrive, auth: &Authenticator) -> kho_anh_backup::Result<()> {
    let pending = auth.begin_sign_in()?;
    let url = url::Url::parse(pending.authorization_url()).unwrap();
    let param = |name: &str| url.query_pairs().find(|(key, _)| key == name).unwrap().1.into_owned();
    assert_eq!(param("response_type"), "code");
    assert_eq!(param("code_challenge_method"), "S256");
    assert_eq!(param("scope"), "https://www.googleapis.com/auth/drive.file");
    assert_eq!(param("client_id"), "test-client");
    let redirect = param("redirect_uri");
    assert!(redirect.starts_with("http://127.0.0.1:"), "{redirect}");
    let code = format!("code-{}", rand::random::<u32>());
    fake.issue_code(&code, &param("code_challenge"));
    let callback = format!("{redirect}/?state={}&code={code}&scope=drive.file", param("state"));
    let browser = thread::spawn(move || ureq::get(&callback).call().map(|response| response.status().as_u16()));
    let result = pending.complete(Duration::from_secs(10), &NEVER);
    assert_eq!(browser.join().unwrap().unwrap(), 200);
    result
}

/// A signed-in client against a fresh fake Drive, with a library and cache in a temp directory.
pub struct Harness {
    pub fake: FakeDrive,
    pub secrets: Arc<MemorySecretStore>,
    pub auth: Arc<Authenticator>,
    pub drive: Arc<DriveClient>,
    pub key: BackupKey,
    pub dir: TempDir,
}

impl Default for Harness {
    fn default() -> Self {
        Self::new()
    }
}

impl Harness {
    pub fn new() -> Self {
        Self::with_policy(fast_retry(6), 256 * KIB as u64)
    }

    pub fn with_policy(retry: RetryPolicy, chunk_bytes: u64) -> Self {
        let fake = FakeDrive::start();
        let secrets = Arc::new(MemorySecretStore::new());
        let auth = Arc::new(Authenticator::new(
            oauth_client(),
            Endpoints::with_base(&fake.base_url),
            secrets.clone(),
        ));
        sign_in(&fake, &auth).unwrap();
        let drive = Arc::new(
            DriveClient::new(auth.clone())
                .with_retry(retry)
                .with_chunk_bytes(chunk_bytes),
        );
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("library")).unwrap();
        Self {
            fake,
            secrets,
            auth,
            drive,
            key: BackupKey::generate(),
            dir,
        }
    }

    /// Another client on the same account, as after an app restart or on a new Mac.
    pub fn new_client(&self, retry: RetryPolicy, chunk_bytes: u64) -> Arc<DriveClient> {
        let auth = Arc::new(Authenticator::new(
            oauth_client(),
            Endpoints::with_base(&self.fake.base_url),
            self.secrets.clone(),
        ));
        Arc::new(DriveClient::new(auth).with_retry(retry).with_chunk_bytes(chunk_bytes))
    }

    pub fn library(&self) -> PathBuf {
        self.dir.path().join("library")
    }

    pub fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    pub fn options(&self) -> BackupOptions {
        let mut options = BackupOptions::new(self.cache());
        options.workers = 3;
        options
    }

    pub fn engine(&self) -> BackupEngine {
        self.engine_with(self.drive.clone(), "state.sqlite", self.options())
    }

    pub fn engine_with(&self, drive: Arc<DriveClient>, state_name: &str, options: BackupOptions) -> BackupEngine {
        BackupEngine::new(self.key.clone(), drive, &self.dir.path().join(state_name), options).unwrap()
    }

    pub fn restorer(&self) -> RestoreEngine {
        RestoreEngine::new(self.key.clone(), self.drive.clone(), RestoreOptions::default())
    }

    /// Writes a library file and returns what the app would list for it.
    pub fn write(&self, relative: &str, bytes: &[u8]) -> SourceFile {
        let path = self.library().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        source_file(&self.library(), relative)
    }

    pub fn cache_files(&self) -> Vec<String> {
        fs::read_dir(self.cache()).map_or_else(
            |_| Vec::new(),
            |entries| {
                entries
                    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            },
        )
    }
}

pub fn source_file(library: &Path, relative: &str) -> SourceFile {
    let path = library.join(relative);
    let metadata = fs::metadata(&path).unwrap();
    SourceFile {
        absolute_path: path,
        relative_path: relative.to_owned(),
        size: metadata.len(),
        mtime_ns: metadata
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos() as i64,
    }
}

/// Every file below `root` with its content, sorted by relative path.
pub fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<(String, Vec<u8>)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                found.push((
                    path.strip_prefix(root).unwrap().to_string_lossy().into_owned(),
                    fs::read(&path).unwrap(),
                ));
            }
        }
    }
    let mut found = Vec::new();
    walk(root, root, &mut found);
    found.sort();
    found
}
