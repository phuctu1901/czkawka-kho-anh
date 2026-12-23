//! Everything the caller decides when starting the server.

use std::{
    net::{IpAddr, Ipv4Addr},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use crate::{ServerEvent, UploadSink};

/// Port the Immich apps assume.
pub const DEFAULT_PORT: u16 = 2283;
/// Free space kept on the destination volume, same reserve as the USB import.
pub const DEFAULT_FREE_SPACE_FLOOR: u64 = 256 * 1024 * 1024;

/// Called for every [`ServerEvent`], on a server thread; must return quickly.
pub type EventCallback = Arc<dyn Fn(&ServerEvent) + Send + Sync>;

/// Request limits; the defaults suit a phone on the same network.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Largest accepted file; bigger uploads get `413`.
    pub max_upload_bytes: u64,
    /// Largest JSON body.
    pub max_json_bytes: usize,
    /// An upload that sends nothing for this long is dropped.
    pub upload_idle_timeout: Duration,
    /// Time allowed for any request that is not an upload, a sync stream or the websocket.
    pub request_timeout: Duration,
    /// Failed logins per address before it is locked out for `login_lockout`.
    pub max_failed_logins: u32,
    pub login_lockout: Duration,
    /// How long `stop` waits for requests in flight before cutting them.
    pub shutdown_grace: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_upload_bytes: 64 * 1024 * 1024 * 1024,
            max_json_bytes: 8 * 1024 * 1024,
            upload_idle_timeout: Duration::from_secs(120),
            request_timeout: Duration::from_secs(30),
            max_failed_logins: 5,
            login_lockout: Duration::from_secs(300),
            shutdown_grace: Duration::from_secs(5),
        }
    }
}

/// Settings for [`crate::Server::start`].
#[derive(Clone)]
pub struct Config {
    /// Address to listen on. `0.0.0.0` serves the LAN and Tailscale; there is no TLS.
    pub bind: IpAddr,
    /// `0` picks a free port, reported by [`crate::Handle::local_addr`].
    pub port: u16,
    /// Holds this crate's own database (accounts, sessions, what was uploaded).
    pub data_dir: PathBuf,
    /// Where verified uploads go.
    pub storage: Arc<dyn UploadSink>,
    /// Uploads are refused while the destination has fewer free bytes than this.
    pub free_space_floor: u64,
    pub limits: Limits,
    pub on_event: Option<EventCallback>,
}

impl Config {
    pub fn new(data_dir: impl Into<PathBuf>, storage: Arc<dyn UploadSink>) -> Self {
        Self {
            bind: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: DEFAULT_PORT,
            data_dir: data_dir.into(),
            storage,
            free_space_floor: DEFAULT_FREE_SPACE_FLOOR,
            limits: Limits::default(),
            on_event: None,
        }
    }
}
