//! Tauri commands, see `api-contract.md`. Each one runs on a blocking thread so neither the UI thread nor
//! the async runtime waits for the database or the disk.

use std::sync::Arc;

use kho_anh_iphone::{ImportPlan, ImportRecord, PhoneDevice};
use tauri::State;

use crate::{
    backup::{BackupConfig, BackupStatus, RemoteSummary, RestoreStatus},
    cleanup::types::{
        BrokenFilter, BrokenItemsPage, CleanupOptions, CleanupStatus, CleanupTool, DuplicateGroupsPage, IgnoredGroups,
        OrganizeItem, OrganizeLastPlan, OrganizeOptions, OrganizePlan, OrganizeRecord, OrganizeUndoResult,
        SimilarGroupsPage,
    },
    db::WifiSettings,
    error::KhoResult,
    library::Library,
    model::{
        Album, AssetDetail, AssetFilter, AssetSummary, EmptyTrashResult, IndexStatus, MapPoint, Memory, MlStatus,
        Person, ScanSettings, TimelineBucket,
    },
    phone::{ImportStatus, UndoResult},
    phone_wifi::WifiStatus,
};

type Lib<'a> = State<'a, Arc<Library>>;
type CommandResult<T> = Result<T, String>;

async fn blocking<T: Send + 'static>(
    library: &Arc<Library>,
    work: impl FnOnce(&Library) -> KhoResult<T> + Send + 'static,
) -> CommandResult<T> {
    let library = Arc::clone(library);
    tauri::async_runtime::spawn_blocking(move || work(&library))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_roots(library: Lib<'_>) -> CommandResult<Vec<String>> {
    blocking(&library, |l| l.db.roots()).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn set_roots(library: Lib<'_>, roots: Vec<String>) -> CommandResult<()> {
    blocking(&library, move |l| {
        l.set_roots(&roots)?;
        l.watch.wake();
        Ok(())
    })
    .await?;
    // Uploads from the phone follow the library folders.
    blocking_shared(&library, |l| {
        if l.wifi.is_running() {
            l.wifi_apply()?;
        }
        Ok(())
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn scan_settings(library: Lib<'_>) -> CommandResult<ScanSettings> {
    blocking(&library, |l| {
        Ok(ScanSettings {
            full_scan_interval_days: l.db.full_scan_interval_days()?,
        })
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn set_scan_settings(library: Lib<'_>, settings: ScanSettings) -> CommandResult<()> {
    blocking(&library, move |l| {
        l.db.set_full_scan_interval_days(settings.full_scan_interval_days)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn start_index(library: Lib<'_>) -> CommandResult<()> {
    if library.cleanup.organizing() {
        return Err("Đang sắp xếp thư mục ảnh, hãy đợi xong rồi quét lại".to_string());
    }
    library.start_index();
    Ok(())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn index_status(library: Lib<'_>) -> CommandResult<IndexStatus> {
    blocking(&library, Library::index_status).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn timeline_buckets(library: Lib<'_>, filter: Option<AssetFilter>) -> CommandResult<Vec<TimelineBucket>> {
    blocking(&library, move |l| l.db.timeline_buckets(&filter.unwrap_or_default())).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn bucket_assets(
    library: Lib<'_>,
    key: String,
    filter: Option<AssetFilter>,
) -> CommandResult<Vec<AssetSummary>> {
    blocking(&library, move |l| l.db.bucket_assets(&key, &filter.unwrap_or_default())).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_detail(library: Lib<'_>, id: i64) -> CommandResult<AssetDetail> {
    blocking(&library, move |l| l.asset_detail(id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn set_favorite(library: Lib<'_>, ids: Vec<i64>, favorite: bool) -> CommandResult<()> {
    blocking(&library, move |l| l.db.set_favorite(&ids, favorite)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn trash_assets(library: Lib<'_>, ids: Vec<i64>) -> CommandResult<()> {
    blocking(&library, move |l| l.db.trash_assets(&ids)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn restore_assets(library: Lib<'_>, ids: Vec<i64>) -> CommandResult<()> {
    blocking(&library, move |l| l.db.restore_assets(&ids)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn empty_trash(library: Lib<'_>, ids: Option<Vec<i64>>) -> CommandResult<EmptyTrashResult> {
    blocking(&library, move |l| l.empty_trash(ids.as_deref())).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn list_albums(library: Lib<'_>) -> CommandResult<Vec<Album>> {
    blocking(&library, |l| l.db.list_albums()).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn create_album(library: Lib<'_>, name: String, ids: Option<Vec<i64>>) -> CommandResult<Album> {
    blocking(&library, move |l| l.db.create_album(&name, &ids.unwrap_or_default())).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn rename_album(library: Lib<'_>, id: i64, name: String) -> CommandResult<()> {
    blocking(&library, move |l| l.db.rename_album(id, &name)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_album(library: Lib<'_>, id: i64) -> CommandResult<()> {
    blocking(&library, move |l| l.db.delete_album(id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn add_to_album(library: Lib<'_>, album_id: i64, ids: Vec<i64>) -> CommandResult<()> {
    blocking(&library, move |l| l.db.add_to_album(album_id, &ids)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn remove_from_album(library: Lib<'_>, album_id: i64, ids: Vec<i64>) -> CommandResult<()> {
    blocking(&library, move |l| l.db.remove_from_album(album_id, &ids)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn memories(library: Lib<'_>, today: String) -> CommandResult<Vec<Memory>> {
    blocking(&library, move |l| l.db.memories(&today)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn map_points(library: Lib<'_>, filter: Option<AssetFilter>) -> CommandResult<Vec<MapPoint>> {
    blocking(&library, move |l| l.db.map_points(&filter.unwrap_or_default())).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn search_assets(library: Lib<'_>, query: String, limit: Option<u32>) -> CommandResult<Vec<AssetSummary>> {
    blocking(&library, move |l| l.search(&query, limit.unwrap_or(500))).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn list_people(library: Lib<'_>, include_hidden: Option<bool>) -> CommandResult<Vec<Person>> {
    blocking(&library, move |l| l.db.list_people(include_hidden.unwrap_or(false))).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn rename_person(library: Lib<'_>, id: i64, name: String) -> CommandResult<()> {
    blocking(&library, move |l| l.db.rename_person(id, &name)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn merge_people(library: Lib<'_>, target_id: i64, source_ids: Vec<i64>) -> CommandResult<()> {
    blocking(&library, move |l| l.db.merge_people(target_id, &source_ids)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn set_person_hidden(library: Lib<'_>, id: i64, hidden: bool) -> CommandResult<()> {
    blocking(&library, move |l| l.db.set_person_hidden(id, hidden)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn ml_status(library: Lib<'_>) -> CommandResult<MlStatus> {
    blocking(&library, |l| l.ml.status(&l.db)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn start_ml(library: Lib<'_>) -> CommandResult<()> {
    library.start_ml();
    Ok(())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn reveal_in_finder(library: Lib<'_>, id: i64) -> CommandResult<()> {
    blocking(&library, move |l| l.reveal_in_finder(id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn phone_devices(library: Lib<'_>) -> CommandResult<Vec<PhoneDevice>> {
    blocking(&library, |l| l.phone.devices()).await
}

/// Waits for the device, which answers through the main thread; the blocking pool keeps it off that thread.
#[tauri::command(rename_all = "camelCase")]
pub async fn phone_plan_import(
    library: Lib<'_>,
    device_id: String,
    destination: Option<String>,
) -> CommandResult<ImportPlan> {
    blocking(&library, move |l| l.plan_import(&device_id, destination.as_deref())).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn phone_start_import(library: Lib<'_>, device_id: String, destination: Option<String>) -> CommandResult<()> {
    blocking_shared(&library, move |l| l.start_import(device_id, destination.as_deref())).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn phone_cancel_import(library: Lib<'_>) -> CommandResult<()> {
    library.phone.cancel();
    Ok(())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn import_status(library: Lib<'_>) -> CommandResult<ImportStatus> {
    Ok(library.phone.status())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn import_history(library: Lib<'_>) -> CommandResult<Vec<ImportRecord>> {
    blocking(&library, Library::import_history).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn undo_import(library: Lib<'_>, id: u64) -> CommandResult<UndoResult> {
    blocking(&library, move |l| l.undo_import(id)).await
}

/// Runs `work` on the blocking pool with the shared library handle, for work that starts a background job.
async fn blocking_shared<T: Send + 'static>(
    library: &Arc<Library>,
    work: impl FnOnce(&Arc<Library>) -> KhoResult<T> + Send + 'static,
) -> CommandResult<T> {
    let library = Arc::clone(library);
    tauri::async_runtime::spawn_blocking(move || work(&library))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_config(library: Lib<'_>) -> CommandResult<BackupConfig> {
    blocking(&library, Library::backup_config).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_set_client(library: Lib<'_>, client_id: String, client_secret: String) -> CommandResult<()> {
    blocking(&library, move |l| l.backup_set_client(&client_id, &client_secret)).await
}

/// Waits for the browser redirect, up to five minutes.
#[tauri::command(rename_all = "camelCase")]
pub async fn backup_sign_in(library: Lib<'_>) -> CommandResult<String> {
    blocking(&library, Library::backup_sign_in).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_sign_out(library: Lib<'_>) -> CommandResult<()> {
    blocking(&library, Library::backup_sign_out).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_create_key(library: Lib<'_>) -> CommandResult<String> {
    blocking(&library, Library::backup_create_key).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_import_key(library: Lib<'_>, recovery_code: String) -> CommandResult<()> {
    blocking(&library, move |l| l.backup_import_key(&recovery_code)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_set_options(
    library: Lib<'_>,
    enabled: bool,
    auto_backup: bool,
    bandwidth_limit_kbps: Option<u64>,
) -> CommandResult<()> {
    blocking(&library, move |l| {
        l.backup_set_options(enabled, auto_backup, bandwidth_limit_kbps)
    })
    .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_start(library: Lib<'_>) -> CommandResult<()> {
    blocking_shared(&library, Library::start_backup).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_stop(library: Lib<'_>) -> CommandResult<()> {
    library.stop_backup();
    Ok(())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_status(library: Lib<'_>) -> CommandResult<BackupStatus> {
    blocking_shared(&library, Library::backup_status).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn restore_start(library: Lib<'_>, target: String, ids: Option<Vec<i64>>) -> CommandResult<()> {
    blocking_shared(&library, move |l| l.start_restore(&target, ids.as_deref())).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn restore_library_snapshot(library: Lib<'_>, target: String) -> CommandResult<String> {
    blocking(&library, move |l| l.restore_library_snapshot(&target)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn backup_remote_summary(library: Lib<'_>) -> CommandResult<RemoteSummary> {
    blocking(&library, Library::backup_remote_summary).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn restore_status(library: Lib<'_>) -> CommandResult<RestoreStatus> {
    Ok(library.backup.restore_status.get())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn restore_stop(library: Lib<'_>) -> CommandResult<()> {
    library.stop_restore();
    Ok(())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cleanup_start(library: Lib<'_>, tool: CleanupTool, options: Option<CleanupOptions>) -> CommandResult<()> {
    blocking_shared(&library, move |l| l.cleanup_start(tool, options.unwrap_or_default())).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cleanup_stop(library: Lib<'_>) -> CommandResult<()> {
    library.cleanup.request_stop();
    Ok(())
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cleanup_status(library: Lib<'_>) -> CommandResult<CleanupStatus> {
    blocking(&library, Library::cleanup_status).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn duplicate_groups(library: Lib<'_>, offset: u32, limit: u32) -> CommandResult<DuplicateGroupsPage> {
    blocking(&library, move |l| l.duplicate_groups(offset, limit)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn similar_groups(library: Lib<'_>, offset: u32, limit: u32) -> CommandResult<SimilarGroupsPage> {
    blocking(&library, move |l| l.similar_groups(offset, limit)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn broken_items(
    library: Lib<'_>,
    offset: u32,
    limit: u32,
    filter: Option<BrokenFilter>,
) -> CommandResult<BrokenItemsPage> {
    blocking(&library, move |l| l.broken_items(offset, limit, filter)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cleanup_ignore_group(library: Lib<'_>, tool: CleanupTool, group_id: i64) -> CommandResult<()> {
    blocking(&library, move |l| l.cleanup_ignore_group(tool, group_id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cleanup_unignore_group(library: Lib<'_>, tool: CleanupTool, group_id: i64) -> CommandResult<()> {
    blocking(&library, move |l| l.cleanup_unignore_group(tool, group_id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cleanup_ignored_groups(library: Lib<'_>, tool: CleanupTool) -> CommandResult<IgnoredGroups> {
    blocking(&library, move |l| l.cleanup_ignored_groups(tool)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cleanup_trash(library: Lib<'_>, tool: CleanupTool, ids: Vec<i64>) -> CommandResult<()> {
    blocking(&library, move |l| l.cleanup_trash(tool, &ids)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn organize_last_plan(library: Lib<'_>) -> CommandResult<Option<OrganizeLastPlan>> {
    blocking(&library, Library::organize_last_plan).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn cleanup_select_extras(library: Lib<'_>, tool: CleanupTool) -> CommandResult<Vec<i64>> {
    blocking(&library, move |l| l.cleanup_select_extras(tool)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn organize_plan(library: Lib<'_>, options: OrganizeOptions) -> CommandResult<OrganizePlan> {
    blocking(&library, move |l| l.organize_plan(&options)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn organize_plan_items(library: Lib<'_>, offset: usize, limit: usize) -> CommandResult<Vec<OrganizeItem>> {
    Ok(library.organize_plan_items(offset, limit))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn organize_apply(library: Lib<'_>) -> CommandResult<()> {
    blocking_shared(&library, Library::organize_apply).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn organize_history(library: Lib<'_>) -> CommandResult<Vec<OrganizeRecord>> {
    blocking(&library, Library::organize_history).await
}

/// Moves the files back before it answers; progress arrives as `cleanup-status` events.
#[tauri::command(rename_all = "camelCase")]
pub async fn organize_undo(library: Lib<'_>, id: i64) -> CommandResult<OrganizeUndoResult> {
    blocking(&library, move |l| l.organize_undo(id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wifi_status(library: Lib<'_>) -> CommandResult<WifiStatus> {
    blocking(&library, Library::wifi_status).await
}

/// Restarts the server with the new settings; a port that cannot be opened is reported in the status.
#[tauri::command(rename_all = "camelCase")]
pub async fn wifi_set_settings(library: Lib<'_>, settings: WifiSettings) -> CommandResult<WifiStatus> {
    blocking_shared(&library, move |l| l.wifi_set_settings(&settings)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wifi_set_owner(library: Lib<'_>, email: String, password: String) -> CommandResult<WifiStatus> {
    blocking_shared(&library, move |l| l.wifi_set_owner(&email, &password)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wifi_revoke_device(library: Lib<'_>, id: String) -> CommandResult<WifiStatus> {
    blocking(&library, move |l| l.wifi_revoke_device(&id)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn wifi_revoke_all(library: Lib<'_>) -> CommandResult<WifiStatus> {
    blocking(&library, Library::wifi_revoke_all).await
}
