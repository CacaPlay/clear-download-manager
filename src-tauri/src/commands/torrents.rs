use crate::*;

#[tauri::command]
pub(crate) fn choose_torrent_file(app: AppHandle) -> Result<Option<String>, String> {
    crate::torrents::choose_torrent_file(app)
}

#[tauri::command]
pub(crate) fn queue_torrent_download(
    source: String,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<DownloadQueueReceipt, String> {
    if state.aria2_path().is_none() {
        return Err(crate::components::torrent_engine_required_error());
    }
    let destination_root = crate::downloads::choose_job_download_root(&app, &state)?;
    crate::torrents::queue_torrent_download(source, destination_root, state)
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
