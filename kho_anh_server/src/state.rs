//! What every request handler shares.

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use log::info;
use tokio::sync::{broadcast, watch};

use crate::{EventCallback, LastUpload, Limits, ServerEvent, Store, UploadSink};

/// Unknown routes remembered for the "log once" rule; a scanner cannot grow the set past this.
const MAX_REMEMBERED_ROUTES: usize = 512;

pub(crate) struct AppState {
    pub(crate) store: Store,
    pub(crate) sink: Arc<dyn UploadSink>,
    pub(crate) free_space_floor: u64,
    pub(crate) limits: Limits,
    pub(crate) events: Events,
    pub(crate) limiter: LoginLimiter,
    /// Socket.IO packets for every connected app.
    pub(crate) hub: broadcast::Sender<Arc<str>>,
    /// Held from the duplicate check until the row is inserted, so the same content is never placed twice.
    pub(crate) place_lock: Mutex<()>,
    pub(crate) shutdown: watch::Receiver<bool>,
    live: Mutex<Live>,
    unknown_routes: Mutex<HashSet<String>>,
    upload_ids: AtomicU64,
}

#[derive(Default)]
struct Live {
    /// Session id to the number of open websockets.
    online: HashMap<String, usize>,
    uploads_in_flight: usize,
    last_upload: Option<LastUpload>,
}

impl AppState {
    pub(crate) fn new(
        store: Store,
        sink: Arc<dyn UploadSink>,
        free_space_floor: u64,
        limits: Limits,
        events: Events,
        shutdown: watch::Receiver<bool>,
    ) -> Self {
        Self {
            store,
            sink,
            free_space_floor,
            limiter: LoginLimiter::new(limits.max_failed_logins, limits.login_lockout),
            limits,
            events,
            hub: broadcast::channel(256).0,
            place_lock: Mutex::new(()),
            shutdown,
            live: Mutex::default(),
            unknown_routes: Mutex::default(),
            upload_ids: AtomicU64::new(1),
        }
    }

    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn next_upload_id(&self) -> u64 {
        self.upload_ids.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn upload_started(&self) {
        self.live().uploads_in_flight += 1;
    }

    pub(crate) fn upload_ended(&self, stored: Option<LastUpload>) {
        let mut live = self.live();
        live.uploads_in_flight = live.uploads_in_flight.saturating_sub(1);
        if stored.is_some() {
            live.last_upload = stored;
        }
    }

    pub(crate) fn socket_opened(&self, session_id: &str) {
        *self.live().online.entry(session_id.to_string()).or_default() += 1;
    }

    pub(crate) fn socket_closed(&self, session_id: &str) {
        let mut live = self.live();
        if let Some(count) = live.online.get_mut(session_id) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                live.online.remove(session_id);
            }
        }
    }

    pub(crate) fn is_online(&self, session_id: &str) -> bool {
        self.live().online.contains_key(session_id)
    }

    pub(crate) fn uploads_in_flight(&self) -> usize {
        self.live().uploads_in_flight
    }

    pub(crate) fn last_upload(&self) -> Option<LastUpload> {
        self.live().last_upload.clone()
    }

    /// Logs a route this server does not have, the first time it is asked for.
    pub(crate) fn note_unknown_route(&self, method: &str, path: &str) {
        let key = format!("{method} {path}");
        let mut seen = self.unknown_routes.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.len() < MAX_REMEMBERED_ROUTES && seen.insert(key.clone()) {
            info!("No such route: {key}");
        }
    }
}

/// Fans events out to the configured callback and to [`crate::Handle::subscribe`] receivers.
pub(crate) struct Events {
    callback: Option<EventCallback>,
    sender: broadcast::Sender<ServerEvent>,
}

impl Events {
    pub(crate) fn new(callback: Option<EventCallback>) -> Self {
        Self {
            callback,
            sender: broadcast::channel(1024).0,
        }
    }

    pub(crate) fn emit(&self, event: ServerEvent) {
        if let Some(callback) = &self.callback {
            callback(&event);
        }
        // Nobody listening is fine.
        drop(self.sender.send(event));
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<ServerEvent> {
        self.sender.subscribe()
    }
}

/// Counts failed logins per address and overall; too many lock logins out until the window has passed.
pub(crate) struct LoginLimiter {
    max_failures: u32,
    lockout: Duration,
    failures: Mutex<Failures>,
}

#[derive(Default)]
struct Failures {
    by_address: HashMap<IpAddr, Window>,
    overall: Option<Window>,
}

#[derive(Clone, Copy)]
struct Window {
    count: u32,
    started: Instant,
}

/// All addresses together may fail this many times more than one address before everyone is locked out.
const OVERALL_FACTOR: u32 = 10;

impl LoginLimiter {
    pub(crate) fn new(max_failures: u32, lockout: Duration) -> Self {
        Self {
            max_failures: max_failures.max(1),
            lockout,
            failures: Mutex::default(),
        }
    }

    fn current(&self, window: Option<Window>) -> u32 {
        window
            .filter(|window| window.started.elapsed() < self.lockout)
            .map_or(0, |window| window.count)
    }

    pub(crate) fn is_locked(&self, address: IpAddr) -> bool {
        let failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        self.current(failures.by_address.get(&address).copied()) >= self.max_failures
            || self.current(failures.overall) >= self.max_failures.saturating_mul(OVERALL_FACTOR)
    }

    fn bump(&self, window: Option<Window>) -> Window {
        Window {
            count: self.current(window) + 1,
            started: window
                .filter(|window| window.started.elapsed() < self.lockout)
                .map_or_else(Instant::now, |window| window.started),
        }
    }

    /// Returns whether the address is locked out now.
    pub(crate) fn record_failure(&self, address: IpAddr) -> bool {
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        let lockout = self.lockout;
        failures
            .by_address
            .retain(|_, window| window.started.elapsed() < lockout);
        let window = self.bump(failures.by_address.get(&address).copied());
        failures.by_address.insert(address, window);
        failures.overall = Some(self.bump(failures.overall));
        window.count >= self.max_failures
    }

    pub(crate) fn record_success(&self, address: IpAddr) {
        self.failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .by_address
            .remove(&address);
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    #[test]
    fn an_address_is_locked_after_too_many_failures_and_freed_by_time() {
        let limiter = LoginLimiter::new(3, Duration::from_millis(80));
        let (a, b) = (
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)),
        );
        assert!(!limiter.record_failure(a));
        assert!(!limiter.record_failure(a));
        assert!(!limiter.is_locked(a));
        assert!(limiter.record_failure(a));
        assert!(limiter.is_locked(a));
        assert!(!limiter.is_locked(b));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!limiter.is_locked(a));
    }

    #[test]
    fn success_clears_the_count_of_that_address() {
        let limiter = LoginLimiter::new(2, Duration::from_secs(60));
        let a = IpAddr::V4(Ipv4Addr::LOCALHOST);
        limiter.record_failure(a);
        limiter.record_success(a);
        assert!(!limiter.record_failure(a));
    }

    #[test]
    fn many_addresses_failing_lock_everyone() {
        let limiter = LoginLimiter::new(1, Duration::from_secs(60));
        for last in 0..OVERALL_FACTOR as u8 {
            limiter.record_failure(IpAddr::V4(Ipv4Addr::new(10, 0, 0, last)));
        }
        assert!(limiter.is_locked(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1))));
    }
}
