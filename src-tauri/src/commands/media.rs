use crate::*;
use tauri::Emitter;

fn emit_download_queued(app: &AppHandle, receipt: &MediaQueueReceipt, kind: &str) {
    let _ = app.emit(
        "download-queued",
        serde_json::json!({ "job_id": receipt.job_id, "kind": kind }),
    );
}

#[tauri::command]
pub(crate) async fn analyze_media_url(
    url: String,
    app: AppHandle,
) -> Result<MediaAnalysisSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || crate::media::analyze_media_url(url, app))
        .await
        .map_err(|error| format!("El análisis multimedia terminó de forma inesperada: {error}"))?
}

#[tauri::command]
pub(crate) fn choose_media_cookies_file(app: AppHandle) -> Result<Option<String>, String> {
    crate::media::choose_media_cookies_file(app)
}

#[tauri::command]
pub(crate) fn media_session_settings(
    state: State<'_, LocalState>,
) -> Result<MediaSessionSettingsSnapshot, String> {
    crate::media::media_session_settings(state)
}

#[tauri::command]
pub(crate) fn save_media_session_settings(
    use_brave_cookies: bool,
    cookies_path: Option<String>,
    state: State<'_, LocalState>,
) -> Result<MediaSessionSettingsSnapshot, String> {
    crate::media::save_media_session_settings(use_brave_cookies, cookies_path, state)
}

#[tauri::command]
pub(crate) async fn analyze_media_url_with_session(
    url: String,
    use_brave_cookies: bool,
    cookies_path: Option<String>,
    app: AppHandle,
) -> Result<MediaAnalysisSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::media::analyze_media_url_with_session(url, use_brave_cookies, cookies_path, app)
    })
    .await
    .map_err(|error| format!("El análisis multimedia terminó de forma inesperada: {error}"))?
}

#[tauri::command]
pub(crate) async fn analyze_media_url_with_session_for_window(
    url: String,
    use_brave_cookies: bool,
    cookies_path: Option<String>,
    window_label: String,
    analysis_request_id: Option<u64>,
    analysis_generation: Option<u64>,
    preparation_generation: Option<u64>,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<MediaAnalysisSnapshot, String> {
    let label = window_label.trim().to_string();
    if label != window.label() {
        return Err("La ventana de preparación no coincide".into());
    }
    let operation = current_window_operation_for_generation(
        &state.preparation_operations,
        &label,
        preparation_generation,
    )
    .ok_or_else(|| "La operación de preparación ya no está activa".to_string())?;
    #[cfg(feature = "qa-media-performance")]
    let exact_owner = analysis_request_id.and_then(|request| {
        crate::media::begin_exact_preparation(
            &label,
            &operation,
            request,
            &url,
            use_brave_cookies,
            cookies_path.as_deref(),
        )
    });
    let observer = analysis_request_id.zip(analysis_generation).map(
        |(request_id, generation)| -> crate::media::AnalysisProgressCallback {
            let destination = app.clone();
            let label = label.clone();
            let owner = operation.clone();
            Box::new(move |preview| {
                if !window_operation_is_cancelled(&owner) {
                    #[allow(unused_mut)]
                    let mut payload = serde_json::json!({
                        "requestId": request_id, "generation": generation,
                        "preparationGeneration": owner.generation, "preview": &preview
                    });
                    #[cfg(feature = "qa-media-performance")]
                    if let Some(exact_owner) = exact_owner.as_ref() {
                        payload["exactChoices"] =
                            serde_json::json!(crate::media::issue_exact_preparation_options(
                                exact_owner,
                                &owner,
                                &preview
                            ));
                    }
                    if !window_operation_is_cancelled(&owner) {
                        let _ = destination.emit_to(
                            label.as_str(),
                            "media-analysis-first-usable",
                            payload,
                        );
                    }
                }
            })
        },
    );
    tauri::async_runtime::spawn_blocking(move || {
        crate::media::analyze_media_url_with_session_for_window(
            url,
            use_brave_cookies,
            cookies_path,
            app,
            operation.clone(),
            observer,
        )
    })
    .await
    .map_err(|error| format!("El análisis multimedia terminó de forma inesperada: {error}"))?
}

#[tauri::command]
pub(crate) async fn search_video_suggestions(
    query: String,
    limit: Option<usize>,
    app: AppHandle,
) -> Result<Vec<MediaSearchResult>, String> {
    crate::media::search_video_suggestions(query, limit, app).await
}

#[tauri::command]
pub(crate) async fn search_video_suggestions_page(
    query: String,
    limit: Option<usize>,
    offset: Option<usize>,
    app: AppHandle,
) -> Result<Vec<MediaSearchResult>, String> {
    crate::media::search_video_suggestions_page(query, limit, offset, app).await
}

#[tauri::command]
pub(crate) async fn search_media_by_title(
    query: String,
    limit: Option<usize>,
    app: AppHandle,
) -> Result<Vec<MediaSearchResult>, String> {
    crate::media::search_media_by_title(query, limit, app).await
}

#[tauri::command]
pub(crate) async fn search_media_by_title_page(
    query: String,
    limit: Option<usize>,
    offset: Option<usize>,
    app: AppHandle,
) -> Result<Vec<MediaSearchResult>, String> {
    crate::media::search_media_by_title_page(query, limit, offset, app).await
}

#[tauri::command]
pub(crate) fn recover_media_source(
    request: MediaRecoveryRequest,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<MediaRecoverySnapshot, String> {
    crate::media::recover_media_source(request, app, state)
}

#[tauri::command]
pub(crate) fn media_runtime_status(state: State<'_, LocalState>) -> MediaRuntimeSnapshot {
    crate::media::media_runtime_status(state)
}

#[tauri::command]
pub(crate) async fn player_media_snapshot(
    job_id: i64,
    app: AppHandle,
    state: State<'_, LocalState>,
    _window: tauri::WebviewWindow,
) -> Result<PlayerMediaSnapshot, String> {
    #[cfg(target_os = "linux")]
    if _window.label() != "player" {
        return Err("Solo el reproductor puede abrir este archivo".into());
    }
    crate::media::player_media_snapshot(job_id, app, state).await
}

#[tauri::command]
pub(crate) fn player_playlist_queue_snapshot(
    batch_id: i64,
    state: State<'_, LocalState>,
) -> Result<PlayerPlaylistQueueSnapshot, String> {
    crate::media::player_playlist_queue_snapshot(batch_id, state)
}

#[tauri::command]
pub(crate) async fn player_online_preview_snapshot(
    url: String,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<PlayerOnlinePreviewSnapshot, String> {
    let operation = current_window_operation(&state.preparation_operations, "player")
        .ok_or_else(|| "La preparación del reproductor ya no está activa".to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::media::player_online_preview_snapshot_with_operation(
            url,
            app,
            Some(operation.clone()),
        )
    })
    .await
    .map_err(|error| format!("La vista previa terminó de forma inesperada: {error}"))?
}

#[tauri::command]
pub(crate) fn resolve_online_embed(url: String) -> Result<PlayerOnlineEmbedSnapshot, String> {
    crate::media::resolve_online_embed(url)
}

#[tauri::command]
pub(crate) async fn open_online_media_player(url: String, app: AppHandle) -> Result<(), String> {
    crate::media::open_online_media_player(url, app).await
}

#[tauri::command]
pub(crate) async fn player_resize_for_media(
    width: f64,
    height: f64,
    kind: String,
    details_open: bool,
    app: AppHandle,
) -> Result<(), String> {
    crate::media::player_resize_for_media(width, height, kind, details_open, app).await
}

#[tauri::command]
pub(crate) async fn open_media_player(job_id: i64, app: AppHandle) -> Result<(), String> {
    crate::media::open_media_player(job_id, app).await
}

#[tauri::command]
pub(crate) async fn open_playlist_media_player(
    batch_id: i64,
    app: AppHandle,
) -> Result<(), String> {
    crate::media::open_playlist_media_player(batch_id, app).await
}

#[tauri::command]
pub(crate) async fn player_start_dragging(app: AppHandle) -> Result<(), String> {
    crate::media::player_start_dragging(app).await
}

#[tauri::command]
pub(crate) async fn player_window_action(action: String, app: AppHandle) -> Result<(), String> {
    crate::media::player_window_action(action, app).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn queue_media_download(
    url: String,
    title: String,
    thumbnail: Option<String>,
    format_selector: String,
    output_mode: String,
    expected_duration_seconds: Option<f64>,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<MediaQueueReceipt, String> {
    if state.media_runtime().is_none() {
        return Err(crate::components::media_tools_required_error());
    }
    let destination_root = crate::downloads::choose_job_download_root(&app, &state)?;
    let receipt = crate::media::queue_media_download(
        url,
        title,
        thumbnail,
        format_selector,
        output_mode,
        expected_duration_seconds,
        destination_root,
        state,
    )?;
    emit_download_queued(&app, &receipt, "media");
    Ok(receipt)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn queue_media_download_named(
    url: String,
    title: String,
    thumbnail: Option<String>,
    format_selector: String,
    output_mode: String,
    expected_duration_seconds: Option<f64>,
    filename: Option<String>,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<MediaQueueReceipt, String> {
    if state.media_runtime().is_none() {
        return Err(crate::components::media_tools_required_error());
    }
    let destination_root = crate::downloads::choose_job_download_root(&app, &state)?;
    let receipt = crate::media::queue_media_download_named(
        url,
        title,
        thumbnail,
        format_selector,
        output_mode,
        expected_duration_seconds,
        filename,
        destination_root,
        state,
    )?;
    emit_download_queued(&app, &receipt, "media");
    Ok(receipt)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn queue_media_download_secure(
    url: String,
    title: String,
    thumbnail: Option<String>,
    format_selector: String,
    output_mode: String,
    expected_duration_seconds: Option<f64>,
    filename: Option<String>,
    use_brave_cookies: bool,
    cookies_path: Option<String>,
    early_choice_token: Option<String>,
    analysis_request_id: Option<u64>,
    preparation_generation: Option<u64>,
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<MediaQueueReceipt, String> {
    #[cfg(feature = "qa-media-exact-desktop-test")]
    crate::qa_exact_desktop::record_submit_stage(
        &url,
        crate::qa_exact_desktop::SubmitStage::Entered,
    );
    if state.media_runtime().is_none() {
        return Err(crate::components::media_tools_required_error());
    }
    #[cfg(feature = "qa-media-exact-desktop-test")]
    crate::qa_exact_desktop::record_submit_stage(
        &url,
        crate::qa_exact_desktop::SubmitStage::RuntimeAvailable,
    );
    let destination_root = crate::downloads::choose_job_download_root(&app, &state)?;
    #[cfg(feature = "qa-media-exact-desktop-test")]
    crate::qa_exact_desktop::record_submit_stage(
        &url,
        crate::qa_exact_desktop::SubmitStage::DestinationReady,
    );
    if let Some(token) = early_choice_token {
        #[cfg(feature = "qa-media-performance")]
        {
            let request = analysis_request_id.ok_or_else(|| {
                "La opción anticipada no corresponde al análisis actual".to_string()
            })?;
            let label = window.label().to_owned();
            let operation = current_window_operation_for_generation(
                &state.preparation_operations,
                &label,
                preparation_generation,
            )
            .ok_or_else(|| {
                "La opción anticipada ya no es válida; vuelve a analizar el enlace".to_string()
            })?;
            #[cfg(feature = "qa-media-exact-desktop-test")]
            crate::qa_exact_desktop::record_submit_stage(
                &url,
                crate::qa_exact_desktop::SubmitStage::CurrentOperation,
            );
            #[cfg(feature = "qa-media-exact-desktop-test")]
            let qa_source = url.clone();
            let receipt = crate::media::redeem_exact_preparation(
                &label,
                &operation,
                request,
                &token,
                url,
                title,
                thumbnail,
                output_mode,
                expected_duration_seconds,
                filename,
                use_brave_cookies,
                cookies_path,
                destination_root,
                state,
            )?;
            #[cfg(feature = "qa-media-exact-desktop-test")]
            crate::qa_exact_desktop::record_queue(&qa_source, receipt.job_id);
            emit_download_queued(&app, &receipt, "media");
            return Ok(receipt);
        }
        #[cfg(not(feature = "qa-media-performance"))]
        {
            let _ = (token, analysis_request_id, preparation_generation, window);
            return Err(
                "La confirmación anticipada sólo está disponible en la edición de prueba".into(),
            );
        }
    }
    let receipt = crate::media::queue_media_download_secure(
        url,
        title,
        thumbnail,
        format_selector,
        output_mode,
        expected_duration_seconds,
        filename,
        use_brave_cookies,
        cookies_path,
        destination_root,
        state,
    )?;
    emit_download_queued(&app, &receipt, "media");
    Ok(receipt)
}

#[tauri::command]
pub(crate) fn queue_playlist_selection(
    playlist_title: String,
    items: Vec<PlaylistSelectionInput>,
    format: String,
    folder_name: Option<String>,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<PlaylistQueueReceipt, String> {
    crate::media::queue_playlist_selection(playlist_title, items, format, folder_name, app, state)
}

#[tauri::command]
pub(crate) fn set_playlist_batch_paused(
    batch_id: i64,
    paused: bool,
    state: State<'_, LocalState>,
) -> Result<(), String> {
    crate::media::set_playlist_batch_paused(batch_id, paused, state)
}

#[tauri::command]
pub(crate) fn retry_failed_playlist_items(
    batch_id: i64,
    state: State<'_, LocalState>,
) -> Result<usize, String> {
    crate::media::retry_failed_playlist_items(batch_id, state)
}

#[tauri::command]
pub(crate) fn playlist_runtime_snapshot(
    batch_id: i64,
    state: State<'_, LocalState>,
) -> Result<PlaylistRuntimeSnapshot, String> {
    crate::media::playlist_runtime_snapshot(batch_id, state)
}

#[tauri::command]
pub(crate) fn replace_playlist_item_with_alternative(
    input: PlaylistAlternativeInput,
    state: State<'_, LocalState>,
) -> Result<(), String> {
    crate::media::replace_playlist_item_with_alternative(input, state)
}
