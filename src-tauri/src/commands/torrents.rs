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
pub(crate) async fn preview_torrent_files(
    source: String,
    state: State<'_, LocalState>,
) -> Result<TorrentFilesPreview, String> {
    let engine = state.aria2_path();
    tauri::async_runtime::spawn_blocking(move || {
        crate::torrents::inspect_torrent_files_with_engine(&source, engine.as_deref())
    })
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
    let engine = state.aria2_path();
    tauri::async_runtime::spawn_blocking(move || {
        let connection =
            Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| "torrent_storage_unavailable")?;
        let input = crate::torrents::manifest_input_for_engine(&connection, id, engine)?;
        Ok(input.details())
    })
    .await
    .map_err(|_| "torrent_preview_unavailable".to_string())?
}

#[tauri::command]
pub(crate) fn set_torrent_file_selection(
    id: i64,
    selection: RequestedTorrentFiles,
    state: State<'_, LocalState>,
) -> Result<(), String> {
    // A paused row can still have a process winding down. Do not edit its
    // selection until the last worker lease has been released.
    let running = state
        .active_media_pids
        .lock()
        .map_err(|_| "torrent_storage_unavailable")?;
    if running.contains_key(&id) {
        return Err("torrent_selection_requires_pause".into());
    }
    let mut connection = state
        .connection
        .lock()
        .map_err(|_| "torrent_storage_unavailable")?;
    let engine = state.aria2_path();
    crate::torrents::change_paused_selection_for_engine(
        &mut connection,
        id,
        selection,
        engine.as_deref(),
    )
}

#[tauri::command]
pub(crate) fn set_torrent_file_priority(
    id: i64,
    fingerprint: String,
    index: u32,
    priority: crate::torrents::FilePriority,
    state: State<'_, LocalState>,
) -> Result<(), String> {
    if !crate::torrents::supports_file_priorities(state.aria2_path().as_deref()) {
        return Err("torrent_file_priority_unavailable".into());
    }
    let mut connection = state
        .connection
        .lock()
        .map_err(|_| "torrent_storage_unavailable")?;
    crate::torrents::save_file_priority(&mut connection, id, &fingerprint, index, priority)
}

#[tauri::command]
pub(crate) async fn verify_torrent_payload(
    id: i64,
    state: State<'_, LocalState>,
) -> Result<&'static str, String> {
    static VERIFYING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let db_path = state.db_path.clone();
    let engine = state.aria2_path();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = VERIFYING
            .try_lock()
            .map_err(|_| "torrent_verification_busy")?;
        let connection =
            Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| "torrent_storage_unavailable")?;
        let input = crate::torrents::manifest_input_for_engine(&connection, id, engine)?;
        drop(connection);
        input.verify_payload()
    })
    .await
    .map_err(|_| "torrent_verification_unavailable".to_string())?
}
