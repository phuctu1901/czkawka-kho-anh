//! Shared by the examples: a stderr logger and running work beside the main run loop.
#![expect(clippy::print_stderr, reason = "command-line tool")]

use std::{process::ExitCode, thread, time::Duration};

use kho_anh_iphone::{ImageCaptureSource, PhoneDevice, PhoneSource};
use log::{LevelFilter, Log, Metadata, Record};

struct StderrLog;

impl Log for StderrLog {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &Record<'_>) {
        eprintln!("[{}] {}", record.level(), record.args());
    }

    fn flush(&self) {}
}

/// Runs `work` on a second thread while the main thread serves the run loop `ImageCaptureCore` needs, then exits
/// with what `work` returned.
pub fn run_beside_main_loop(work: impl FnOnce() -> ExitCode + Send + 'static) -> ! {
    if log::set_logger(&StderrLog).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
    thread::spawn(move || {
        let code = work();
        std::process::exit(i32::from(code != ExitCode::SUCCESS));
    });
    kho_anh_iphone::run_main_loop();
    std::process::exit(1);
}

/// Devices seen once the browser finished its first scan, waiting up to `wait` for one to show up.
pub fn connected_devices(source: &ImageCaptureSource, wait: Duration) -> Vec<PhoneDevice> {
    if !source.wait_for_initial_scan(Duration::from_secs(15)) {
        eprintln!("The device browser did not finish its first scan in 15 s");
    }
    let changes = source.subscribe();
    let mut devices = source.devices().unwrap_or_default();
    let deadline = std::time::Instant::now() + wait;
    while devices.is_empty()
        && let Some(left) = deadline.checked_duration_since(std::time::Instant::now())
    {
        match changes.recv_timeout(left) {
            Ok(changed) => devices = changed,
            Err(_) => break,
        }
    }
    devices
}

/// Value of `--name value` in the arguments.
pub fn argument(name: &str) -> Option<String> {
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        if argument == name {
            return arguments.next();
        }
    }
    None
}
