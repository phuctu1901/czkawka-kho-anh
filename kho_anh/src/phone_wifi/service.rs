//! Starting, stopping and configuring the server, and what the rest of the app tells it about files that
//! moved or went away.

use std::{
    io,
    net::{IpAddr, Ipv4Addr},
    path::Path,
    sync::Arc,
};

use kho_anh_server::{
    Config, DATABASE_FILE, LibrarySink, MIN_PASSWORD_LENGTH, Server, ServerError, ServerStatus, Store, UploadSink,
};

use super::{
    PhoneWifi, Running, WifiDevice, WifiLastUpload, WifiStatus,
    addresses::reachable_addresses,
    lock,
    sink::{AppSink, DbKnownContent},
};
use crate::{
    db::WifiSettings,
    error::{KhoError, KhoResult},
    library::Library,
};

/// Ports below this need root.
const MIN_PORT: u16 = 1024;
const OFFLINE_NOTICE: &str =
    "Không truy cập được thư mục nhận ảnh (ổ đĩa chưa được cắm?). Điện thoại sẽ tự thử lại ở lần sao lưu sau.";

/// The server's errors in Vietnamese for the UI; the English text goes to the log.
#[expect(clippy::needless_pass_by_value, reason = "the shape `map_err` wants")]
fn wifi_error(error: ServerError) -> KhoError {
    log::error!("Wi-Fi backup: {error}");
    KhoError::Message(match &error {
        ServerError::Bind { addr, source } if source.kind() == io::ErrorKind::AddrInUse => format!(
            "Cổng {} đang được ứng dụng khác dùng (Immich, hoặc một Kho Ảnh khác đang mở?). Hãy đổi sang cổng \
             khác hoặc tắt ứng dụng đó rồi bật lại.",
            addr.port()
        ),
        ServerError::Bind { addr, source } => format!("Không mở được cổng {}: {source}", addr.port()),
        ServerError::InvalidEmail(_) => "Địa chỉ e-mail không hợp lệ".to_string(),
        ServerError::WeakPassword => format!("Mật khẩu cần ít nhất {MIN_PASSWORD_LENGTH} ký tự"),
        ServerError::SchemaTooNew(_) => {
            "Dữ liệu sao lưu qua Wi-Fi do bản Kho Ảnh mới hơn tạo ra; hãy cập nhật ứng dụng".to_string()
        }
        other => format!("Lỗi của máy chủ sao lưu qua Wi-Fi: {other}"),
    })
}

pub(super) fn devices_of(status: &ServerStatus) -> Vec<WifiDevice> {
    status
        .devices
        .iter()
        .map(|device| WifiDevice {
            id: device.device.session_id.clone(),
            name: device.device.label(),
            app_version: device.device.app_version.clone(),
            created_at: device.created_at.clone(),
            last_seen_at: device.last_seen_at.clone(),
            online: device.online,
        })
        .collect()
}

impl PhoneWifi {
    /// The server's account database. Without `create` it is only opened when it exists, so looking at the
    /// status does not make one.
    fn server_store(&self, create: bool) -> KhoResult<Option<Store>> {
        let mut cached = lock(&self.store);
        if let Some(store) = cached.as_ref() {
            return Ok(Some(store.clone()));
        }
        if !create && !self.data_dir.join(DATABASE_FILE).is_file() {
            return Ok(None);
        }
        let store = Store::open(&self.data_dir).map_err(wifi_error)?;
        *cached = Some(store.clone());
        Ok(Some(store))
    }

    fn owner_email(&self) -> KhoResult<Option<String>> {
        let Some(store) = self.server_store(false)? else {
            return Ok(None);
        };
        Ok(store.owner_info().map_err(wifi_error)?.map(|owner| owner.email))
    }

    fn handle(&self) -> Option<Arc<kho_anh_server::Handle>> {
        lock(&self.state)
            .running
            .as_ref()
            .map(|running| Arc::clone(&running.handle))
    }

    /// Stops the server when it runs; uploads in flight get a few seconds, then are cut (the phone sends
    /// them again). The caller holds `control`.
    fn stop_server(&self) {
        let running = lock(&self.state).running.take();
        if let Some(running) = running {
            running.handle.stop();
            self.update(|state| state.flights.clear(), true);
        }
    }

    /// Stops the server for good, at app exit.
    pub fn shut_down(&self) {
        let _control = lock(&self.control);
        self.stop_server();
    }
}

impl Library {
    fn start_wifi_server(self: &Arc<Self>, settings: &WifiSettings) -> KhoResult<Running> {
        let target = self.import_target_unchecked(settings.destination.as_deref())?;
        if target.destination != target.root
            && let Some(destination) = target.destination.to_str()
        {
            // The import history looks for journals in the roots and in remembered folders.
            self.db.remember_import_destination(destination)?;
        }
        let known = Arc::new(DbKnownContent {
            library: Arc::downgrade(self),
        });
        let sink = Arc::new(AppSink {
            inner: LibrarySink::new(&target.destination).with_known_content(known),
            library: Arc::downgrade(self),
        });
        let mut config = Config::new(&self.wifi.data_dir, Arc::clone(&sink) as Arc<dyn UploadSink>);
        config.port = settings.port;
        config.bind = IpAddr::V4(if settings.all_interfaces {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        });
        let library = Arc::downgrade(self);
        let root = target.root;
        config.on_event = Some(Arc::new(move |event| {
            if let Some(library) = library.upgrade() {
                library.wifi.on_event(event, &root);
            }
        }));
        self.wifi.ensure_indexer(self)?;
        let handle = Server::start(config).map_err(wifi_error)?;
        log::info!(
            "Wi-Fi backup: listening on {}, uploads go to {:?}",
            handle.local_addr(),
            sink.inner.root()
        );
        Ok(Running {
            handle: Arc::new(handle),
            sink,
        })
    }

    /// Brings the server in line with the settings: stopped when turned off or without an account, otherwise
    /// (re)started. A start that fails (port taken) is reported in the status, not as an error of the caller.
    pub fn wifi_apply(self: &Arc<Self>) -> KhoResult<()> {
        let _control = lock(&self.wifi.control);
        self.wifi.stop_server();
        let settings = self.db.wifi_settings()?;
        let mut error = None;
        if settings.enabled && self.wifi.owner_email()?.is_some() {
            match self.start_wifi_server(&settings) {
                Ok(running) => lock(&self.wifi.state).running = Some(running),
                Err(e) => error = Some(e.to_string()),
            }
        }
        self.wifi.update(|state| state.status.error = error, true);
        self.wifi_refresh()
    }

    /// Starts the server at launch when it is turned on; a failure only shows in the status.
    pub fn start_wifi(self: &Arc<Self>) {
        if let Err(e) = self.wifi_apply() {
            log::error!("Cannot start the Wi-Fi backup server: {e}");
        }
    }

    /// Reads settings, account, devices and addresses afresh into the published status.
    fn wifi_refresh(&self) -> KhoResult<()> {
        let settings = self.db.wifi_settings()?;
        let owner_email = self.wifi.owner_email()?;
        let handle = self.wifi.handle();
        let (devices, port) = match &handle {
            Some(handle) => (
                devices_of(&handle.status().map_err(wifi_error)?),
                handle.local_addr().port(),
            ),
            None => (self.wifi_sessions()?, settings.port),
        };
        let target = self.import_target_unchecked(settings.destination.as_deref()).ok();
        let offline = handle.is_some() && target.as_ref().is_some_and(|target| !target.root.is_dir());
        let saved_upload = self
            .db
            .wifi_last_upload()?
            .and_then(|json| serde_json::from_str::<WifiLastUpload>(&json).ok());
        self.wifi.update(
            |state| {
                let status = &mut state.status;
                status.enabled = settings.enabled;
                status.port = port;
                status.all_interfaces = settings.all_interfaces;
                status.destination.clone_from(&settings.destination);
                status.destination_path = target.map(|target| target.destination.display().to_string());
                status.addresses = reachable_addresses(port, settings.all_interfaces);
                status.owner_email = owner_email;
                status.devices = devices;
                if status.last_upload.is_none() {
                    status.last_upload = saved_upload;
                }
                if offline {
                    status.notice = Some(OFFLINE_NOTICE.to_string());
                } else if status.notice.as_deref() == Some(OFFLINE_NOTICE) {
                    status.notice = None;
                }
            },
            true,
        );
        Ok(())
    }

    fn wifi_sessions(&self) -> KhoResult<Vec<WifiDevice>> {
        let Some(store) = self.wifi.server_store(false)? else {
            return Ok(Vec::new());
        };
        Ok(store
            .sessions()
            .map_err(wifi_error)?
            .into_iter()
            .map(|session| WifiDevice {
                id: session.device.session_id.clone(),
                name: session.device.label(),
                app_version: session.device.app_version,
                created_at: session.created_at,
                last_seen_at: session.last_seen_at,
                online: false,
            })
            .collect())
    }

    pub fn wifi_status(&self) -> KhoResult<WifiStatus> {
        self.wifi_refresh()?;
        Ok(self.wifi.snapshot())
    }

    pub fn wifi_set_settings(self: &Arc<Self>, settings: &WifiSettings) -> KhoResult<WifiStatus> {
        let mut settings = settings.clone();
        // Port 0 (any free port) is for tests only.
        if settings.port < MIN_PORT && !(cfg!(test) && settings.port == 0) {
            return Err(KhoError::Message(format!("Cổng phải từ {MIN_PORT} đến {}", u16::MAX)));
        }
        settings.destination = settings
            .destination
            .map(|folder| folder.trim().trim_end_matches('/').to_string())
            .filter(|folder| !folder.is_empty());
        if settings.destination.is_some() {
            self.import_target_unchecked(settings.destination.as_deref())?;
        }
        self.db.set_wifi_settings(&settings)?;
        self.wifi_apply()?;
        Ok(self.wifi.snapshot())
    }

    /// Creates the account the phone logs in with, or changes its e-mail and password. The password goes
    /// straight to the server crate, which keeps only an Argon2id hash.
    pub fn wifi_set_owner(self: &Arc<Self>, email: &str, password: &str) -> KhoResult<WifiStatus> {
        let store = self
            .wifi
            .server_store(true)?
            .ok_or_else(|| KhoError::Message("Không mở được dữ liệu sao lưu qua Wi-Fi".to_string()))?;
        store.set_owner(email, password, "Kho Ảnh").map_err(wifi_error)?;
        log::info!("Wi-Fi backup: the account was set");
        if self.wifi.is_running() {
            self.wifi_refresh()?;
        } else {
            self.wifi_apply()?;
        }
        Ok(self.wifi.snapshot())
    }

    /// Logs one phone out; it must sign in again with the password.
    pub fn wifi_revoke_device(&self, id: &str) -> KhoResult<WifiStatus> {
        if let Some(store) = self.wifi.server_store(false)? {
            store.revoke_session(id).map_err(wifi_error)?;
        }
        self.wifi_status()
    }

    pub fn wifi_revoke_all(&self) -> KhoResult<WifiStatus> {
        if let Some(store) = self.wifi.server_store(false)? {
            store.revoke_all_sessions().map_err(wifi_error)?;
        }
        self.wifi_status()
    }

    /// The folder uploads go to, when the server has ever been set up.
    fn wifi_destination(&self) -> Option<std::path::PathBuf> {
        let settings = self.db.wifi_settings().ok()?;
        Some(
            self.import_target_unchecked(settings.destination.as_deref())
                .ok()?
                .destination,
        )
    }

    /// Call after files left the library (import undone, trash emptied): uploads whose file is gone are
    /// forgotten and the phone offers them for backup again. Does nothing while the drive is unplugged.
    pub(crate) fn wifi_forget_missing(&self) {
        let (Ok(Some(store)), Some(destination)) = (self.wifi.server_store(false), self.wifi_destination()) else {
            return;
        };
        if !destination.is_dir() {
            return;
        }
        match store.forget_missing_files(&destination) {
            Ok(forgotten) if forgotten.is_empty() => {}
            Ok(forgotten) => log::info!(
                "Wi-Fi backup: {} uploads are gone from the library; the phone will offer them again",
                forgotten.len()
            ),
            Err(e) => log::warn!("Wi-Fi backup: cannot check which uploads are gone: {e}"),
        }
    }

    /// Call after an import was undone: later uploads must start a new journal, and what was removed is
    /// forgotten.
    pub(crate) fn wifi_import_undone(&self) {
        if let Some(running) = lock(&self.wifi.state).running.as_ref() {
            running.sink.inner.close_journal();
        }
        self.wifi_forget_missing();
    }

    /// Call after the app or the user moved a library file: an upload keeps its record under the new path,
    /// so the phone does not send it again.
    pub(crate) fn wifi_note_move(&self, from: &Path, to: &Path) {
        let (Ok(Some(store)), Some(destination)) = (self.wifi.server_store(false), self.wifi_destination()) else {
            return;
        };
        let relative = |path: &Path| {
            let inside = path.strip_prefix(&destination).ok()?;
            Some(inside.to_str()?.replace(std::path::MAIN_SEPARATOR, "/"))
        };
        // A file that left the destination keeps its row until `wifi_forget_missing` drops it.
        let (Some(from), Some(to)) = (relative(from), relative(to)) else {
            return;
        };
        if let Err(e) = store.rename_path(&from, &to) {
            log::warn!("Wi-Fi backup: cannot follow the move of {from}: {e}");
        }
    }
}
