//! Kho Ảnh backend: SQLite index of a photo library, thumbnails, the `kho://` media protocol and the Tauri
//! commands used by the Svelte UI in `ui/`.

pub mod activity;
pub mod backup;
pub mod cleanup;
mod commands;
pub mod db;
#[cfg(test)]
mod destructive_tests;
pub mod error;
pub mod instance;
pub mod library;
pub mod media;
pub mod ml;
pub mod model;
pub mod paths;
pub mod phone;
pub mod phone_wifi;
pub mod priority;
pub mod protocol;
pub mod scan;
pub mod search;
pub mod tiles;
pub mod watch;

use std::sync::Arc;

// The fake Drive server compiled into the backup tests expects this helper at the crate root.
#[cfg(test)]
pub(crate) use backup::tests::md5_hex;
use tauri::Emitter;

use crate::library::Library;

fn log_filter(record: &log::Record<'_>) -> bool {
    record.module_path().is_none_or(|module| {
        ["kho_anh", "czkawka", "log_panics", "tauri"]
            .iter()
            .any(|m| module.starts_with(m))
    })
}

/// Forwards import progress to the UI and starts watching for iPhones. `ImageCaptureSource::start` queues its
/// work on the main thread and returns at once, so it is fine to call from `setup`.
fn start_phone(app: &tauri::AppHandle, library: &Library) {
    let status_handle = app.clone();
    library.phone.set_listener(Box::new(move |status| {
        if let Err(e) = status_handle.emit("import-status", status) {
            log::warn!("Cannot send import status: {e}");
        }
    }));
    let source = match kho_anh_iphone::ImageCaptureSource::start() {
        Ok(source) => source,
        Err(e) => {
            log::error!("Cannot watch for iPhones: {e}");
            return;
        }
    };
    let changes = source.subscribe();
    library.phone.set_source(Arc::new(source));
    let devices_handle = app.clone();
    let spawned = std::thread::Builder::new()
        .name("kho-phone-devices".to_string())
        .spawn(move || {
            for devices in changes {
                log::info!("Phones connected: {}", devices.len());
                if let Err(e) = devices_handle.emit("phone-devices", &devices) {
                    log::warn!("Cannot send the device list: {e}");
                }
            }
        });
    match spawned {
        Ok(_) => log::info!("Watching for iPhones on USB"),
        Err(e) => log::error!("Cannot start the device event thread: {e}"),
    }
}

/// Forwards backup and restore progress to the UI and loads the backup state off the main thread (it may read
/// the Keychain).
fn start_backup_service(app: &tauri::AppHandle, library: &Arc<Library>) {
    let status_handle = app.clone();
    library.backup.status.set_listener(Box::new(move |status| {
        if let Err(e) = status_handle.emit("backup-status", status) {
            log::warn!("Cannot send backup status: {e}");
        }
    }));
    let restore_handle = app.clone();
    library.backup.restore_status.set_listener(Box::new(move |status| {
        if let Err(e) = restore_handle.emit("restore-status", status) {
            log::warn!("Cannot send restore status: {e}");
        }
    }));
    let loading = Arc::clone(library);
    let spawned = std::thread::Builder::new()
        .name("kho-backup-init".to_string())
        .spawn(move || loading.init_backup());
    if let Err(e) = spawned {
        log::error!("Cannot start the backup set-up thread: {e}");
    }
}

/// Starts the Wi-Fi backup server off the main thread: opening its database and the port must not delay
/// the window.
fn start_wifi(library: &Arc<Library>) {
    let starting = Arc::clone(library);
    let spawned = std::thread::Builder::new()
        .name("kho-wifi-init".to_string())
        .spawn(move || starting.start_wifi());
    if let Err(e) = spawned {
        log::error!("Cannot start the Wi-Fi backup set-up thread: {e}");
    }
}

pub fn run() {
    let data_dir = paths::data_dir();
    let cache_dir = paths::cache_dir();
    // The shared logger writes into the Czkawka cache folder, which must be resolved first. The app keeps its
    // settings in its own data folder, so no Czkawka config folder is made for it.
    let config_cache =
        czkawka_core::common::config_cache_path::set_cache_path_with_config_folder("Czkawka", data_dir.clone());
    czkawka_core::common::logger::setup_logger(false, "kho_anh", log_filter);
    czkawka_core::common::config_cache_path::print_infos_and_warnings(config_cache.infos, config_cache.warnings);
    log::info!("Library database in {data_dir:?}, cache in {cache_dir:?}");
    let _instance = match instance::InstanceLock::acquire(&data_dir) {
        Ok(Some(lock)) => Some(lock),
        Ok(None) => {
            log::error!("Another Kho Anh is already using {data_dir:?}; this one closes");
            instance::tell_already_running();
            std::process::exit(0);
        }
        Err(e) => {
            // A folder that cannot hold a lock file will fail more clearly when the database is opened.
            log::warn!("Cannot take the instance lock in {data_dir:?}: {e}");
            None
        }
    };
    let library = match Library::open(&data_dir, &cache_dir) {
        Ok(library) => Arc::new(library),
        Err(e) => {
            log::error!("Cannot open the library: {e}");
            std::process::exit(1);
        }
    };
    let protocol_library = Arc::clone(&library);
    let exit_library = Arc::clone(&library);

    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("kho", move |_context, request, responder| {
            let library = Arc::clone(&protocol_library);
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(protocol::handle(&library, &request));
            });
        })
        .manage(Arc::clone(&library))
        .setup(move |app| {
            let handle = app.handle().clone();
            library.set_listener(Box::new(move |status| {
                if let Err(e) = handle.emit("index-status", status) {
                    log::warn!("Cannot send index status: {e}");
                }
            }));
            let ml_handle = app.handle().clone();
            library.ml.set_listener(Box::new(move |status| {
                if let Err(e) = ml_handle.emit("ml-status", status) {
                    log::warn!("Cannot send AI status: {e}");
                }
            }));
            let cleanup_handle = app.handle().clone();
            library.cleanup.set_listener(Box::new(move |status| {
                if let Err(e) = cleanup_handle.emit("cleanup-status", status) {
                    log::warn!("Cannot send cleanup status: {e}");
                }
            }));
            start_phone(app.handle(), &library);
            start_backup_service(app.handle(), &library);
            let change_handle = app.handle().clone();
            library.watch.set_listener(Box::new(move |changed| {
                if let Err(e) = change_handle.emit("library-changed", changed) {
                    log::warn!("Cannot send library changes: {e}");
                }
            }));
            let wifi_handle = app.handle().clone();
            library.wifi.set_listener(Box::new(move |status| {
                if let Err(e) = wifi_handle.emit("wifi-status", status) {
                    log::warn!("Cannot send the Wi-Fi backup status: {e}");
                }
            }));
            start_wifi(&library);
            // The watcher scans a root only when it cannot learn otherwise what changed since the last run.
            library.start_watching();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_roots,
            commands::set_roots,
            commands::start_index,
            commands::index_status,
            commands::scan_settings,
            commands::set_scan_settings,
            commands::timeline_buckets,
            commands::bucket_assets,
            commands::asset_detail,
            commands::set_favorite,
            commands::trash_assets,
            commands::restore_assets,
            commands::empty_trash,
            commands::list_albums,
            commands::create_album,
            commands::rename_album,
            commands::delete_album,
            commands::add_to_album,
            commands::remove_from_album,
            commands::memories,
            commands::map_points,
            commands::search_assets,
            commands::list_people,
            commands::rename_person,
            commands::merge_people,
            commands::set_person_hidden,
            commands::ml_status,
            commands::start_ml,
            commands::reveal_in_finder,
            commands::phone_devices,
            commands::phone_plan_import,
            commands::phone_start_import,
            commands::phone_cancel_import,
            commands::import_status,
            commands::import_history,
            commands::undo_import,
            commands::backup_config,
            commands::backup_set_client,
            commands::backup_sign_in,
            commands::backup_sign_out,
            commands::backup_create_key,
            commands::backup_import_key,
            commands::backup_set_options,
            commands::backup_start,
            commands::backup_stop,
            commands::backup_status,
            commands::restore_start,
            commands::restore_status,
            commands::restore_stop,
            commands::restore_library_snapshot,
            commands::backup_remote_summary,
            commands::cleanup_start,
            commands::cleanup_stop,
            commands::cleanup_status,
            commands::duplicate_groups,
            commands::similar_groups,
            commands::broken_items,
            commands::cleanup_select_extras,
            commands::cleanup_ignore_group,
            commands::cleanup_unignore_group,
            commands::cleanup_ignored_groups,
            commands::cleanup_trash,
            commands::organize_last_plan,
            commands::organize_plan,
            commands::organize_plan_items,
            commands::organize_apply,
            commands::organize_history,
            commands::organize_undo,
            commands::wifi_status,
            commands::wifi_set_settings,
            commands::wifi_set_owner,
            commands::wifi_revoke_device,
            commands::wifi_revoke_all,
        ])
        .build(tauri::generate_context!());
    match result {
        Ok(app) => app.run(move |_, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                exit_library.ml.request_stop();
                exit_library.backup.request_stop();
                exit_library.cleanup.request_stop();
                exit_library.wifi.shut_down();
                exit_library.stop_watching();
            }
        }),
        Err(e) => {
            log::error!("Kho Anh stopped with an error: {e}");
            std::process::exit(1);
        }
    }
}
