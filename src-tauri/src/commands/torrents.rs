use crate::*;

#[tauri::command]
pub(crate) fn choose_torrent_file(
    app: AppHandle,
    locale: Option<String>,
) -> Result<Option<String>, String> {
    crate::torrents::choose_torrent_file(app, locale.as_deref())
}

#[tauri::command]
pub(crate) fn queue_torrent_download(
    source: String,
    selection: Option<RequestedTorrentFiles>,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<DownloadQueueReceipt, String> {
    if state.aria2_path().is_none() {
        return Err(crate::components::torrent_engine_required_error());
    }
    let destination_root = crate::downloads::choose_job_download_root(&app, &state)?;
    crate::torrents::queue_torrent_download(source, selection, destination_root, state)
}

#[tauri::command]
pub(crate) async fn preview_torrent_files(source: String) -> Result<TorrentFilesPreview, String> {
    tauri::async_runtime::spawn_blocking(move || crate::torrents::inspect_torrent_files(&source))
        .await
        .map_err(|_| "torrent_preview_unavailable".to_string())?
}

#[tauri::command]
pub(crate) fn torrent_transfer_details(
    id: i64,
    state: State<'_, LocalState>,
) -> Result<TorrentTransferDetails, String> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| "torrent_storage_unavailable")?;
    crate::torrents::transfer_details(&connection, id)
}

#[tauri::command]
pub(crate) fn set_torrent_transfer_limits(
    id: i64,
    settings: TorrentTransferLimits,
    state: State<'_, LocalState>,
) -> Result<TorrentTransferLimits, String> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| "torrent_storage_unavailable")?;
    crate::torrents::save_transfer_limits(&connection, id, settings)
}

#[tauri::command]
pub(crate) async fn torrent_manifest_details(
    id: i64,
    state: State<'_, LocalState>,
) -> Result<TorrentManifestDetails, String> {
    let db_path = state.db_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let connection =
            Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| "torrent_storage_unavailable")?;
        let input = crate::torrents::manifest_input(&connection, id)?;
        Ok(input.details())
    })
    .await
    .map_err(|_| "torrent_preview_unavailable".to_string())?
}
