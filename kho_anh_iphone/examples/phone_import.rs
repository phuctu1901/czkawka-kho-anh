//! Imports new photos and videos from the first unlocked device into a folder.
//!
//! `cargo run -p kho_anh_iphone --example phone_import -- --dest <dir> [--limit N] [--staging <dir>] [--wait <s>]`
//!
//! The folder itself stands in for the library index (names and sizes). Prints sizes and hashes of what was
//! placed; never opens the files.
#![expect(clippy::print_stdout, reason = "command-line report")]

mod common;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::AtomicBool,
    time::Duration,
};

use kho_anh_iphone::{ImageCaptureSource, ImportOptions, ImportStatus, Importer, MemoryLibraryIndex, PhoneError};

fn import(source: &ImageCaptureSource, device_id: &str, destination: &Path) -> Result<bool, PhoneError> {
    let index = if destination.is_dir() {
        MemoryLibraryIndex::from_folder(destination)?
    } else {
        MemoryLibraryIndex::new()
    };
    let options = ImportOptions {
        limit: common::argument("--limit").and_then(|limit| limit.parse().ok()),
        staging_dir: common::argument("--staging").map(PathBuf::from),
        ..ImportOptions::default()
    };
    let importer = Importer::new(source, &index).with_options(options);
    let cancel = AtomicBool::new(false);

    let plan = importer.plan(device_id, destination, &cancel)?;
    println!(
        "Plan: {} media files, {} new ({} bytes), {} already in the library, {} bytes free",
        plan.summary.total,
        plan.summary.new_items,
        plan.summary.new_bytes,
        plan.summary.already_in_library,
        plan.summary.free_bytes
    );

    let mut last_done = usize::MAX;
    let mut on_status = |status: &ImportStatus| {
        if status.done != last_done {
            last_done = status.done;
            println!(
                "  {:?}: {}/{} files, {}/{} bytes",
                status.stage, status.done, status.total, status.done_bytes, status.total_bytes
            );
        }
    };
    let outcome = importer.run(device_id, destination, &cancel, &mut on_status)?;
    println!(
        "Import {:?}: {} placed, {} already in the library, {} errors",
        outcome.import_id,
        outcome.placed.len(),
        outcome.already_in_library,
        outcome.errors.len()
    );
    for file in &outcome.placed {
        println!(
            "  {}  {} bytes  blake3 {}",
            file.record.path, file.record.size, file.record.blake3
        );
    }
    for error in &outcome.errors {
        println!("  error: {error}");
    }
    Ok(outcome.errors.is_empty())
}

fn main() {
    common::run_beside_main_loop(|| {
        let Some(destination) = common::argument("--dest").map(PathBuf::from) else {
            println!("Usage: phone_import --dest <dir> [--limit N] [--staging <dir>] [--wait <seconds>]");
            return ExitCode::FAILURE;
        };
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
        let Some(device) = devices.iter().find(|device| !device.locked) else {
            println!("No unlocked camera device among {} connected", devices.len());
            return ExitCode::FAILURE;
        };
        println!("Importing from {} ({})", device.name, device.id);
        match import(&source, &device.id, &destination) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            Err(e) => {
                println!("Import failed: {e}");
                ExitCode::FAILURE
            }
        }
    })
}
