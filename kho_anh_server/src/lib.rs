//! Immich-compatible upload server: lets the official Immich phone app back its photos and videos up into the
//! Kho Ảnh library over Wi-Fi. Upload only; the phone cannot browse the library. See `docs/ARCHITECTURE.md`.
//!
//! ```no_run
//! use std::sync::Arc;
//!
//! use kho_anh_server::{Config, LibrarySink, Server, Store};
//!
//! # fn main() -> Result<(), kho_anh_server::ServerError> {
//! let data_dir = std::path::Path::new("/path/to/app-data/server");
//! Store::open(data_dir)?.set_owner("me@example.com", "a long password", "Me")?;
//! let handle = Server::start(Config::new(data_dir, Arc::new(LibrarySink::new("/path/to/library"))))?;
//! println!("listening on {}", handle.local_addr());
//! handle.stop();
//! # Ok(())
//! # }
//! ```

mod config;
mod db;
mod error;
mod events;
mod http;
mod server;
mod state;
mod storage;
mod version;

pub use config::{Config, DEFAULT_FREE_SPACE_FLOOR, DEFAULT_PORT, EventCallback, Limits};
pub use db::{ApiKeyInfo, DATABASE_FILE, NewApiKey, OwnerInfo, SessionInfo, Store};
pub use error::{MIN_PASSWORD_LENGTH, ServerError};
pub use events::{DeviceInfo, DeviceStatus, LastUpload, ServerEvent, ServerStatus, StoredFile, UploadOutcome};
pub use server::{Handle, Server};
pub use storage::{
    Companion, KnownContent, LibrarySink, Placed, STAGING_FOLDER, SinkError, StagedUpload, UNDATED_FOLDER, UploadSink,
    WORK_FOLDER, available_bytes, sanitize_file_name,
};
/// Receiver type of [`Handle::subscribe`].
pub use tokio::sync::broadcast::Receiver as EventReceiver;
pub use version::{FEATURE_LEVEL, IMMICH_TAG, IMMICH_VERSION};
