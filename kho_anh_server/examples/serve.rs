//! Runs the server from a terminal, for trying a phone or the Immich CLI against it before the app wires it in.
//!
//! ```text
//! KHO_ANH_SERVER_EMAIL=me@example.com KHO_ANH_SERVER_PASSWORD='a long password' \
//!     cargo run -p kho_anh_server --example serve -- <data dir> <library dir> [port] [bind address]
//! ```
//!
//! The two variables set (or replace) the owner account and may be left out once it exists.
//! `KHO_ANH_SERVER_API_KEY=1` also creates an API key and prints it once. Stop with Ctrl-C.
#![expect(clippy::print_stdout, reason = "a terminal tool")]
#![expect(clippy::print_stderr, reason = "a terminal tool")]

use std::{env, error::Error, net::IpAddr, sync::Arc};

use kho_anh_server::{Config, LibrarySink, Server, ServerEvent, Store};
use log::{Level, LevelFilter, Log, Metadata, Record};

struct StderrLog;

impl Log for StderrLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= Level::Debug && metadata.target().starts_with("kho_anh_server")
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("[{}] {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let (Some(data_dir), Some(library)) = (arguments.first(), arguments.get(1)) else {
        return Err("usage: serve <data dir> <library dir> [port] [bind address]".into());
    };
    log::set_logger(&StderrLog).map_err(|error| error.to_string())?;
    log::set_max_level(LevelFilter::Debug);

    let store = Store::open(data_dir.as_ref())?;
    if let (Ok(email), Ok(password)) = (env::var("KHO_ANH_SERVER_EMAIL"), env::var("KHO_ANH_SERVER_PASSWORD")) {
        store.set_owner(&email, &password, "Owner")?;
    }
    if store.owner_info()?.is_none() {
        return Err("no owner yet: set KHO_ANH_SERVER_EMAIL and KHO_ANH_SERVER_PASSWORD".into());
    }
    if env::var("KHO_ANH_SERVER_API_KEY").is_ok() {
        println!("API key: {}", store.create_api_key("serve example")?.secret);
    }

    let mut config = Config::new(data_dir, Arc::new(LibrarySink::new(library)));
    if let Some(port) = arguments.get(2) {
        config.port = port.parse()?;
    }
    if let Some(bind) = arguments.get(3) {
        config.bind = bind.parse::<IpAddr>()?;
    }
    let handle = Server::start(config)?;
    println!("Listening on http://{}", handle.local_addr());

    let mut events = handle.subscribe();
    loop {
        match events.blocking_recv() {
            Ok(ServerEvent::UploadProgress { .. }) => {}
            Ok(ServerEvent::Stopped) | Err(tokio::sync::broadcast::error::RecvError::Closed) => return Ok(()),
            Ok(event) => println!("{}", serde_json::to_string(&event)?),
            Err(tokio::sync::broadcast::error::RecvError::Lagged(missed)) => eprintln!("{missed} events missed"),
        }
    }
}
