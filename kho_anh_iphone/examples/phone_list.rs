//! Lists the cameras connected by USB: lock state, number of files, total size and the first five files
//! (names, sizes and dates only, nothing is downloaded).
//!
//! `cargo run -p kho_anh_iphone --example phone_list -- [--wait <seconds>]`
#![expect(clippy::print_stdout, reason = "command-line report")]

mod common;

use std::{process::ExitCode, sync::atomic::AtomicBool, time::Duration};

use chrono::{DateTime, Local};
use kho_anh_iphone::{DeviceItem, ImageCaptureSource, ItemKind, PhoneDevice, PhoneSource};

fn local_time(seconds: Option<i64>) -> String {
    seconds
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
        .map_or_else(
            || "-".to_string(),
            |time| time.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string(),
        )
}

fn print_items(items: &[DeviceItem]) {
    let count = |kind: ItemKind| items.iter().filter(|item| item.kind == kind).count();
    let bytes: u64 = items.iter().map(|item| item.size).sum();
    println!(
        "  {} files, {bytes} bytes: {} images, {} videos, {} sidecars, {} other",
        items.len(),
        count(ItemKind::Image),
        count(ItemKind::Video),
        count(ItemKind::Sidecar),
        count(ItemKind::Other)
    );
    let related = items
        .iter()
        .filter(|item| item.sidecar_of.is_some() || item.paired_raw.is_some())
        .count();
    println!("  {related} files carry a sidecar or RAW relation reported by the device");
    for item in items.iter().take(5) {
        println!(
            "  {}/{}  {} bytes  created {}  modified {}  uti {}",
            item.folder,
            item.name,
            item.size,
            local_time(item.created),
            local_time(item.modified),
            item.uti.as_deref().unwrap_or("-")
        );
    }
}

fn print_device(source: &ImageCaptureSource, device: &PhoneDevice) -> bool {
    println!(
        "{} ({}): locked {}, iCloud Photos {}",
        device.name, device.id, device.locked, device.icloud_photos_enabled
    );
    if device.locked {
        println!("  Unlock the phone and tap \"Trust\" to list its files");
        return true;
    }
    match source.list_items(&device.id, &AtomicBool::new(false)) {
        Ok(items) => {
            print_items(&items);
            true
        }
        Err(e) => {
            println!("  Cannot list files: {e}");
            false
        }
    }
}

fn main() {
    common::run_beside_main_loop(|| {
        let source = match ImageCaptureSource::start() {
            Ok(source) => source,
            Err(e) => {
                println!("Cannot start the device browser: {e}");
                return ExitCode::FAILURE;
            }
        };
        let wait = common::argument("--wait")
            .and_then(|seconds| seconds.parse().ok())
            .unwrap_or(0);
        let devices = common::connected_devices(&source, Duration::from_secs(wait));
        if devices.is_empty() {
            println!("No camera devices connected");
            return ExitCode::SUCCESS;
        }
        let failed = devices.iter().filter(|device| !print_device(&source, device)).count();
        if failed == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    })
}
