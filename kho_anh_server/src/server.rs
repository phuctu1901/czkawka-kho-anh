//! Starting and stopping. The server owns a small tokio runtime, so the caller needs none and every method
//! here is an ordinary blocking call.

use std::{
    fs,
    net::{SocketAddr, TcpListener},
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::Duration,
};

use log::{info, warn};
use tokio::{
    runtime::{Builder, Runtime},
    sync::{broadcast, watch},
};

use crate::{
    Config, DeviceStatus, ServerError, ServerEvent, ServerStatus, Store, UploadSink,
    db::now_wire,
    http,
    state::{AppState, Events},
    version,
};

/// Extension of uploads in flight inside the sink's staging folder.
const PART_EXTENSION: &str = "part";
/// Grace for runtime threads after the listener has closed.
const RUNTIME_SHUTDOWN: Duration = Duration::from_secs(2);

/// Entry point: [`Server::start`].
pub struct Server;

/// A running server. Dropping it stops the server.
pub struct Handle {
    address: SocketAddr,
    started_at: String,
    state: Arc<AppState>,
    running: Mutex<Option<Running>>,
}

struct Running {
    runtime: Runtime,
    shutdown: watch::Sender<bool>,
    finished: mpsc::Receiver<()>,
}

/// Uploads cut off by a crash or power loss leave `*.part` files behind; nothing else lives in that folder.
fn remove_stale_parts(sink: &dyn UploadSink) {
    let staging = match sink.staging_dir() {
        Ok(staging) => staging,
        Err(error) => {
            warn!("The upload destination is not available yet: {error}");
            return;
        }
    };
    let Ok(entries) = fs::read_dir(&staging) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == PART_EXTENSION)
            && let Err(error) = fs::remove_file(&path)
        {
            warn!("Cannot remove stale upload {path:?}: {error}");
        }
    }
}

impl Server {
    /// Opens the database in `config.data_dir`, binds the port and starts serving. Returns once the port is
    /// open. Without an owner account ([`Store::set_owner`]) the server runs but nobody can log in.
    pub fn start(config: Config) -> Result<Handle, ServerError> {
        let store = Store::open(&config.data_dir)?;
        remove_stale_parts(config.storage.as_ref());

        let requested = SocketAddr::new(config.bind, config.port);
        let bind_error = |source| ServerError::Bind {
            addr: requested,
            source,
        };
        let listener = TcpListener::bind(requested).map_err(bind_error)?;
        listener.set_nonblocking(true).map_err(bind_error)?;
        let address = listener.local_addr().map_err(bind_error)?;

        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("kho-anh-server")
            .enable_all()
            .build()
            .map_err(ServerError::Runtime)?;
        let (shutdown, shutdown_receiver) = watch::channel(false);
        let state = Arc::new(AppState::new(
            store,
            config.storage,
            config.free_space_floor,
            config.limits.clone(),
            Events::new(config.on_event),
            shutdown_receiver.clone(),
        ));
        let (finished_sender, finished) = mpsc::channel();
        let router = http::router(Arc::clone(&state));
        let grace = config.limits.shutdown_grace;
        let listener = {
            let _in_runtime = runtime.enter();
            tokio::net::TcpListener::from_std(listener).map_err(bind_error)?
        };
        runtime.spawn(async move {
            let mut stop = shutdown_receiver.clone();
            let mut cut = shutdown_receiver;
            let serve = axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
                .with_graceful_shutdown(async move {
                    // An error means the handle is gone, which is a stop as well.
                    drop(stop.wait_for(|stopping| *stopping).await);
                });
            let cut_after_grace = async move {
                drop(cut.wait_for(|stopping| *stopping).await);
                tokio::time::sleep(grace).await;
            };
            tokio::select! {
                result = serve => {
                    if let Err(error) = result {
                        warn!("The server stopped with an error: {error}");
                    }
                }
                () = cut_after_grace => warn!("Requests still running after {grace:?} were cut"),
            }
            // The handle not waiting any more is fine.
            let _ = finished_sender.send(());
        });

        info!(
            "Immich-compatible server {} listening on {address}",
            version::version_text()
        );
        state.events.emit(ServerEvent::Started { address });
        Ok(Handle {
            address,
            started_at: now_wire(),
            state,
            running: Mutex::new(Some(Running {
                runtime,
                shutdown,
                finished,
            })),
        })
    }
}

impl Handle {
    /// The address actually bound; differs from the configuration when port `0` was asked for.
    pub const fn local_addr(&self) -> SocketAddr {
        self.address
    }

    /// The account database, for setting the owner, listing or revoking devices and API keys.
    pub fn store(&self) -> &Store {
        &self.state.store
    }

    /// Events from now on; the callback in [`Config::on_event`] sees the same ones.
    pub fn subscribe(&self) -> broadcast::Receiver<ServerEvent> {
        self.state.events.subscribe()
    }

    pub fn is_running(&self) -> bool {
        self.running.lock().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    pub fn status(&self) -> Result<ServerStatus, ServerError> {
        let devices = self
            .state
            .store
            .sessions()?
            .into_iter()
            .map(|session| DeviceStatus {
                online: self.state.is_online(&session.device.session_id),
                device: session.device,
                created_at: session.created_at,
                last_seen_at: session.last_seen_at,
            })
            .collect();
        let (images, videos, stored_bytes) = self.state.store.asset_totals()?;
        Ok(ServerStatus {
            address: self.address,
            started_at: self.started_at.clone(),
            immich_version: version::version_text(),
            devices,
            uploads_in_flight: self.state.uploads_in_flight(),
            last_upload: self.state.last_upload(),
            stored_files: images + videos,
            stored_bytes,
        })
    }

    /// Stops accepting, lets requests in flight finish for [`crate::Limits::shutdown_grace`], then cuts the
    /// rest (a cut upload leaves nothing in the library and the phone sends it again). Blocks for at most the
    /// grace period plus a moment; safe to call from any thread, more than once.
    pub fn stop(&self) {
        let Some(running) = self.running.lock().unwrap_or_else(PoisonError::into_inner).take() else {
            return;
        };
        // Nobody listening means the serve task already ended.
        let _ = running.shutdown.send(true);
        let wait = self.state.limits.shutdown_grace + RUNTIME_SHUTDOWN;
        if running.finished.recv_timeout(wait).is_err() {
            warn!("The server did not stop within {wait:?}");
        }
        // Not `drop`: that would panic when the caller is itself inside an async runtime.
        running.runtime.shutdown_background();
        info!("Immich-compatible server on {} stopped", self.address);
        self.state.events.emit(ServerEvent::Stopped);
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop();
    }
}
