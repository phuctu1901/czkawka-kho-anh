//! OAuth 2.0 for installed apps: loopback redirect on 127.0.0.1 with PKCE, refresh token kept
//! in the secret store, access token kept in memory only.

use std::{
    fmt,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use ureq::Agent;
use url::Url;

use super::{
    Endpoints,
    http::{error_from_response, network_error, new_agent},
};
use crate::{
    error::{BackupError, Result},
    secrets::{ACCOUNT_REFRESH_TOKEN, SecretStore},
};

/// Per-file access: the app sees only files it created. Also enough for `about.get`
/// (account e-mail and storage quota).
pub const SCOPE_DRIVE_FILE: &str = "https://www.googleapis.com/auth/drive.file";

const EXPIRY_MARGIN: Duration = Duration::from_secs(60);
const REQUEST_HEAD_LIMIT: usize = 16 * 1024;
const ACCEPT_POLL: Duration = Duration::from_millis(50);

/// OAuth client of type "Desktop app", created by the owner in Google Cloud Console.
#[derive(Clone)]
pub struct OAuthClient {
    pub client_id: String,
    pub client_secret: String,
}

impl fmt::Debug for OAuthClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthClient")
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

struct AccessToken {
    token: String,
    expires_at: Instant,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    scope: Option<String>,
}

/// Owns the Google credentials of one account and hands out access tokens.
pub struct Authenticator {
    client: OAuthClient,
    endpoints: Endpoints,
    store: Arc<dyn SecretStore>,
    agent: Agent,
    cached: Mutex<Option<AccessToken>>,
}

impl Authenticator {
    pub fn new(client: OAuthClient, endpoints: Endpoints, store: Arc<dyn SecretStore>) -> Self {
        Self {
            client,
            endpoints,
            store,
            agent: new_agent(),
            cached: Mutex::new(None),
        }
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.endpoints
    }

    /// True when a refresh token is stored. Google may still have revoked it.
    pub fn is_signed_in(&self) -> Result<bool> {
        Ok(self.store.get(ACCOUNT_REFRESH_TOKEN)?.is_some())
    }

    /// Starts listening on a random loopback port and builds the consent URL.
    /// Open `authorization_url()` in the browser, then call `complete`.
    pub fn begin_sign_in(&self) -> Result<PendingSignIn<'_>> {
        let listener =
            TcpListener::bind(("127.0.0.1", 0)).map_err(BackupError::io("bind the OAuth loopback listener"))?;
        let port = listener
            .local_addr()
            .map_err(BackupError::io("read the OAuth loopback port"))?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{port}");
        let verifier = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 48]>());
        let state = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 24]>());
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let url = Url::parse_with_params(
            &self.endpoints.auth_url,
            [
                ("client_id", self.client.client_id.as_str()),
                ("redirect_uri", redirect_uri.as_str()),
                ("response_type", "code"),
                ("scope", SCOPE_DRIVE_FILE),
                ("code_challenge", challenge.as_str()),
                ("code_challenge_method", "S256"),
                ("state", state.as_str()),
                ("access_type", "offline"),
                ("prompt", "consent"),
            ],
        )
        .map_err(|error| BackupError::SignIn(format!("invalid authorization URL: {error}")))?;
        Ok(PendingSignIn {
            auth: self,
            listener,
            redirect_uri,
            verifier,
            state,
            url: url.into(),
        })
    }

    /// A valid access token, refreshed when it is about to expire.
    pub fn access_token(&self) -> Result<String> {
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(token) = cached.as_ref()
            && token.expires_at > Instant::now()
        {
            return Ok(token.token.clone());
        }
        let refresh_token = self
            .store
            .get(ACCOUNT_REFRESH_TOKEN)?
            .ok_or(BackupError::SignInRequired)?;
        let response = self.token_request(&[
            ("client_id", self.client.client_id.as_str()),
            ("client_secret", self.client.client_secret.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.as_str()),
        ]);
        let response = match response {
            // Revoked, expired (7 days while the consent screen is in "Testing"), or unused for 6 months.
            Err(BackupError::Http {
                status: 400 | 401,
                reason,
                ..
            }) if reason.as_deref() == Some("invalid_grant") => {
                *cached = None;
                self.store.delete(ACCOUNT_REFRESH_TOKEN)?;
                return Err(BackupError::SignInRequired);
            }
            other => other?,
        };
        let token = response.access_token.clone();
        *cached = Some(Self::cache_entry(&response));
        Ok(token)
    }

    /// Forces a refresh on the next `access_token` call, after Drive answered 401.
    pub fn invalidate_access_token(&self) {
        *self.cached.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Forgets the account. Revoking at Google is best effort; the local token is always removed.
    pub fn sign_out(&self) -> Result<()> {
        self.invalidate_access_token();
        if let Some(refresh_token) = self.store.get(ACCOUNT_REFRESH_TOKEN)? {
            let revoked = self
                .agent
                .post(&self.endpoints.revoke_url)
                .send_form([("token", refresh_token.as_str())]);
            match revoked {
                Ok(response) if response.status().is_success() => {}
                Ok(response) => log::warn!("Google token revocation answered HTTP {}", response.status()),
                Err(error) => log::warn!("Google token revocation failed: {error}"),
            }
        }
        self.store.delete(ACCOUNT_REFRESH_TOKEN)
    }

    fn cache_entry(response: &TokenResponse) -> AccessToken {
        let lifetime = Duration::from_secs(response.expires_in).saturating_sub(EXPIRY_MARGIN);
        AccessToken {
            token: response.access_token.clone(),
            expires_at: Instant::now() + lifetime,
        }
    }

    fn token_request(&self, form: &[(&str, &str)]) -> Result<TokenResponse> {
        let mut response = self
            .agent
            .post(&self.endpoints.token_url)
            .send_form(form.iter().copied())
            .map_err(|error| network_error(&error))?;
        if !response.status().is_success() {
            return Err(error_from_response(response));
        }
        response
            .body_mut()
            .read_json()
            .map_err(|error| BackupError::Protocol(format!("token response: {error}")))
    }

    fn exchange_code(&self, code: &str, verifier: &str, redirect_uri: &str) -> Result<()> {
        let response = self
            .token_request(&[
                ("client_id", self.client.client_id.as_str()),
                ("client_secret", self.client.client_secret.as_str()),
                ("code", code),
                ("code_verifier", verifier),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect_uri),
            ])
            .map_err(|error| BackupError::SignIn(error.to_string()))?;
        // With granular consent the user can untick the Drive permission.
        if let Some(scope) = &response.scope
            && !scope.split_whitespace().any(|granted| granted == SCOPE_DRIVE_FILE)
        {
            return Err(BackupError::SignIn(
                "the Google Drive permission was not granted".to_owned(),
            ));
        }
        let refresh_token = response
            .refresh_token
            .as_deref()
            .ok_or_else(|| BackupError::SignIn("Google did not return a refresh token".to_owned()))?;
        self.store.set(ACCOUNT_REFRESH_TOKEN, refresh_token)?;
        *self.cached.lock().unwrap_or_else(PoisonError::into_inner) = Some(Self::cache_entry(&response));
        Ok(())
    }
}

/// A sign-in waiting for the browser to come back to the loopback listener.
pub struct PendingSignIn<'a> {
    auth: &'a Authenticator,
    listener: TcpListener,
    redirect_uri: String,
    verifier: String,
    state: String,
    url: String,
}

enum Callback {
    Code(String),
    Denied(String),
    Unrelated,
}

impl PendingSignIn<'_> {
    /// The Google consent page to open in the user's browser.
    pub fn authorization_url(&self) -> &str {
        &self.url
    }

    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// Waits for the redirect, exchanges the code and stores the refresh token.
    pub fn complete(self, timeout: Duration, stop: &AtomicBool) -> Result<()> {
        self.listener
            .set_nonblocking(true)
            .map_err(BackupError::io("configure the OAuth loopback listener"))?;
        let deadline = Instant::now() + timeout;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(BackupError::Stopped);
            }
            if Instant::now() >= deadline {
                return Err(BackupError::SignIn("timed out waiting for the browser".to_owned()));
            }
            let Ok((mut stream, _)) = self.listener.accept() else {
                thread::sleep(ACCEPT_POLL);
                continue;
            };
            match self.read_callback(&mut stream) {
                Callback::Unrelated => respond(&mut stream, "404 Not Found", "Không có gì ở đây."),
                Callback::Denied(reason) => {
                    respond(
                        &mut stream,
                        "200 OK",
                        "Đăng nhập Google chưa hoàn tất. Hãy quay lại Kho Ảnh và thử lại.",
                    );
                    return Err(BackupError::SignIn(reason));
                }
                Callback::Code(code) => {
                    let result = self.auth.exchange_code(&code, &self.verifier, &self.redirect_uri);
                    let message = if result.is_ok() {
                        "Đã đăng nhập Google. Bạn có thể đóng thẻ này và quay lại Kho Ảnh."
                    } else {
                        "Đăng nhập Google thất bại. Hãy quay lại Kho Ảnh để xem chi tiết."
                    };
                    respond(&mut stream, "200 OK", message);
                    return result;
                }
            }
        }
    }

    fn read_callback(&self, stream: &mut TcpStream) -> Callback {
        let Some(target) = read_request_target(stream) else {
            return Callback::Unrelated;
        };
        let Ok(url) = Url::parse(&format!("{}{target}", self.redirect_uri)) else {
            return Callback::Unrelated;
        };
        let param = |name: &str| {
            url.query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
        // Requests without our state (favicon, port scanners, forged callbacks) are ignored.
        if param("state").as_deref() != Some(self.state.as_str()) {
            return Callback::Unrelated;
        }
        if let Some(error) = param("error") {
            return Callback::Denied(error);
        }
        param("code").map_or(Callback::Unrelated, Callback::Code)
    }
}

/// Reads the request head and returns the target of a `GET` request line.
fn read_request_target(stream: &mut TcpStream) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut head = Vec::new();
    let mut buffer = [0_u8; 2048];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") && head.len() < REQUEST_HEAD_LIMIT {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        head.extend_from_slice(buffer.get(..read)?);
    }
    let text = String::from_utf8_lossy(&head);
    let mut parts = text.lines().next()?.split(' ');
    (parts.next()? == "GET").then_some(())?;
    parts.next().map(str::to_owned)
}

fn respond(stream: &mut TcpStream, status: &str, message: &str) {
    let body = format!(
        "<!doctype html><html lang=\"vi\"><meta charset=\"utf-8\"><title>Kho Ảnh</title>\
         <body style=\"font-family:-apple-system,sans-serif;margin:4em auto;max-width:32em\"><h2>Kho Ảnh</h2><p>{message}</p></body></html>"
    );
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // The browser tab is a courtesy; the sign-in result does not depend on it.
    if let Err(error) = stream.write_all(response.as_bytes()) {
        log::debug!("could not answer the OAuth redirect: {error}");
    }
}
