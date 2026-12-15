use crate::app::state::finish_window_operation;
use crate::*;

#[tauri::command]
pub(crate) async fn choose_torrent_file(
    app: AppHandle,
    locale: Option<String>,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::torrents::choose_torrent_file(app, locale.as_deref())
    })
    .await
    .map_err(|_| "Could not open the torrent file picker.".to_string())?
}

#[tauri::command]
pub(crate) async fn choose_torrent_existing_folder(
    app: AppHandle,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    tauri::async_runtime::spawn_blocking(move || {
        let title = if crate::commands::settings::application_ui_locale(&app) == "es" {
            "Elegir carpeta con archivos del torrent"
        } else {
            "Choose folder with existing torrent files"
        };
        let Some(folder) = app.dialog().file().set_title(title).blocking_pick_folder() else {
            return Ok(None);
        };
        folder
            .into_path()
            .map_err(|_| "torrent_adopt_unreadable".to_string())
            .map(|path| Some(path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|_| "torrent_adopt_unreadable".to_string())?
}

const ADOPTION_OPERATION: &str = "torrent-adoption";

#[tauri::command]
pub(crate) fn cancel_torrent_adoption(state: State<'_, LocalState>) {
    invalidate_window_operation(&state.preparation_operations, ADOPTION_OPERATION);
}

#[tauri::command]
pub(crate) async fn queue_torrent_download(
    source: String,
    selection: Option<RequestedTorrentFiles>,
    adoption: Option<crate::torrents::TorrentAdoption>,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<DownloadQueueReceipt, String> {
    let operation = adoption
        .as_ref()
        .map(|_| begin_window_operation(&state.preparation_operations, ADOPTION_OPERATION));
    let registry = state.preparation_operations.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<LocalState>();
        let result = (|| {
            if state.aria2_path().is_none() {
                return Err(crate::components::torrent_engine_required_error());
            }
            let destination_root = crate::downloads::choose_job_download_root(&app, &state)?;
            let cancelled = || {
                operation
                    .as_ref()
                    .is_some_and(|operation| window_operation_is_cancelled(operation))
            };
            crate::torrents::queue_torrent_download(
                source,
                selection,
                destination_root,
                adoption,
                cancelled,
                &state,
            )
        })();
        if let Some(operation) = operation {
            finish_window_operation(&registry, ADOPTION_OPERATION, &operation);
        }
        result
    })
    .await
    .map_err(|_| "torrent_queue_unavailable".to_string())?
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

/// One browser review at a time. A queued torrent keeps its own vetted snapshot.
#[derive(Default)]
pub(crate) struct BrowserTorrentReview(std::sync::Mutex<Option<tempfile::TempDir>>);

#[derive(serde::Serialize)]
pub(crate) struct PreparedBrowserTorrent {
    source: String,
    filename: String,
    preview: TorrentFilesPreview,
}

fn browser_torrent_request_current(created_at: u64) -> bool {
    let elapsed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    elapsed.is_ok_and(|time| {
        let now = time.as_secs();
        created_at <= now && now - created_at < 10
    })
}

fn browser_torrent_filename(hint: &str) -> String {
    let leaf = hint.rsplit(['/', '\\']).next().unwrap_or("").trim();
    if leaf.to_ascii_lowercase().ends_with(".torrent") && leaf.len() > ".torrent".len() {
        return sanitize_filename(leaf);
    }
    "Torrent.torrent".into()
}

fn fetch_browser_torrent(
    source: &str,
    filename: String,
    engine: &std::path::Path,
) -> Result<(tempfile::TempDir, PreparedBrowserTorrent), String> {
    use std::{io::Read, time::Duration};

    const FAILED: &str = "browser_torrent_review_unavailable";
    let url = parse_public_http_url(source, FAILED)?;
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .referer(false)
        .dns_resolver(public_dns_resolver())
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() > 4 || !url_has_public_http_target(attempt.url()) {
                return attempt.error("Invalid torrent metadata redirect");
            }
            attempt.follow()
        }))
        .timeout(Duration::from_secs(4))
        .build()
        .map_err(|_| FAILED)?;
    let response = client.get(url).send().map_err(|_| FAILED)?;
    let limit = crate::torrents::MAX_METADATA_BYTES as u64;
    if response.status() != reqwest::StatusCode::OK
        || response
            .content_length()
            .is_some_and(|length| length > limit)
    {
        return Err(FAILED.into());
    }

    let mut data = Vec::new();
    response
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|_| FAILED)?;
    if data.len() as u64 > limit || data.first() != Some(&b'd') {
        return Err(FAILED.into());
    }
    let directory = tempfile::Builder::new()
        .prefix("cdm-browser-")
        .tempdir()
        .map_err(|_| FAILED)?;
    let path = directory.path().join(&filename);
    std::fs::write(&path, data).map_err(|_| FAILED)?;
    let source = path.to_str().ok_or(FAILED)?.to_owned();
    let preview = crate::torrents::inspect_torrent_files_with_engine(&source, Some(engine))
        .map_err(|_| FAILED)?;
    Ok((
        directory,
        PreparedBrowserTorrent {
            source,
            filename,
            preview,
        },
    ))
}

#[tauri::command]
pub(crate) async fn prepare_browser_torrent_review(
    source: String,
    created_at: u64,
    filename: String,
    state: State<'_, LocalState>,
    review: State<'_, BrowserTorrentReview>,
) -> Result<PreparedBrowserTorrent, String> {
    if !browser_torrent_request_current(created_at) || source.len() > 4096 {
        return Err("browser_torrent_review_expired".into());
    }
    let engine = state
        .aria2_path()
        .ok_or_else(crate::components::torrent_engine_required_error)?;
    let filename = browser_torrent_filename(&filename);
    let (directory, prepared) = tauri::async_runtime::spawn_blocking(move || {
        fetch_browser_torrent(&source, filename, &engine)
    })
    .await
    .map_err(|_| "browser_torrent_review_unavailable")??;
    if !browser_torrent_request_current(created_at) {
        return Err("browser_torrent_review_expired".into());
    }
    *review
        .0
        .lock()
        .map_err(|_| "browser_torrent_review_unavailable")? = Some(directory);
    Ok(prepared)
}

#[tauri::command]
pub(crate) fn respond_browser_torrent_review(
    request_id: String,
    created_at: u64,
    opened: bool,
) -> Result<(), String> {
    if !browser_torrent_request_current(created_at) {
        return Err("browser_torrent_review_expired".into());
    }
    let status = if opened {
        "torrent_review_opened"
    } else {
        "unsupported"
    };
    crate::extension_bridge::write_capture_response(
        &request_id,
        &serde_json::json!({ "ok": opened, "status": status, "requestId": request_id }),
    )
}

#[cfg(test)]
mod browser_torrent_tests {
    use super::browser_torrent_filename;

    #[test]
    fn torrent_review_names_stay_inside_the_temp_dir() {
        assert_eq!(
            browser_torrent_filename(r"C:\Users\Public\Example.torrent"),
            "Example.torrent"
        );
        assert_eq!(browser_torrent_filename("../CON.TORRENT"), "_CON.TORRENT");
        assert_eq!(browser_torrent_filename("index.html"), "Torrent.torrent");
        assert_eq!(browser_torrent_filename(""), "Torrent.torrent");
    }
}
