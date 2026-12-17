//! Tauri commands, see `api-contract.md`. Each one runs on a blocking thread so neither the UI thread nor
//! the async runtime waits for the database or the disk.

use std::sync::Arc;

use kho_anh_iphone::{ImportPlan, ImportRecord, ImportStatus, PhoneDevice, UndoReport};
use tauri::State;

use crate::{
    error::KhoResult,
    library::Library,
    model::{
        Album, AssetDetail, AssetFilter, AssetSummary, EmptyTrashResult, IndexStatus, MapPoint, Memory, MlStatus,
        Person, TimelineBucket,
    },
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
    blocking(&library, move |l| l.set_roots(&roots)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn start_index(library: Lib<'_>) -> CommandResult<()> {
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
    blocking(&library, move |l| l.db.asset_detail(id)).await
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
    let library: Arc<Library> = Arc::clone(&library);
    tauri::async_runtime::spawn_blocking(move || library.start_import(device_id, destination.as_deref()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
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
pub async fn undo_import(library: Lib<'_>, id: u64) -> CommandResult<UndoReport> {
    blocking(&library, move |l| l.undo_import(id)).await
}
