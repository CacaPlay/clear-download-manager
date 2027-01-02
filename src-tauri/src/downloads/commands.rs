#![allow(clippy::invisible_characters)]

use super::response_classification;
use super::{
    canonical_google_docs_export_url, categorized_download_dir, category_folder_for_filename,
    category_folder_for_media_mode, choose_job_download_root, create_http_download_job,
    current_downloads_dir, deduplicate_storage_paths, filename_extension, filename_from_url,
    job_final_storage_paths, job_is_active, job_partial_storage_paths, load_job_storage_record,
    original_or_generated_filename, read_download_behavior_settings,
    read_download_concurrency_settings, remote_download_probe, remove_managed_storage_path,
    run_download_worker, sanitize_filename, schedule_job_deletion_after_idle,
    stop_job_for_deletion, stop_job_internal, validate_managed_candidate, wait_for_job_idle,
    CancelJobReceipt, DeleteJobReceipt, DeletePlaylistReceipt, JobStoragePreview,
    DOWNLOAD_DIRECTORY_PICKER_LOCK, DOWNLOAD_LOCATION_CANCELLED,
};
use crate::extension_bridge;
use crate::{
    ensure_public_network_resolution, html_attribute_values, html_page_title,
    job_uses_legacy_removed_provider, kill_process_tree, legacy_removed_provider_error,
    normalize_schedule_time, page_candidate_score, parse_public_http_url, read_currency_snapshot,
    read_download_activity, read_schedule, resolve_download_filename,
    resolve_extension_download_filename, resume_download_worker_when_idle,
    resume_media_worker_when_idle, resume_torrent_worker_when_idle, terminate_external_processes,
    url_has_public_http_target, url_has_public_network_target, validate_schedule_action,
    DesktopSettingsSnapshot, DesktopSnapshot, DownloadActivitySnapshot, DownloadQueueReceipt,
    DownloadScheduleSnapshot, DownloadUrlInspection, FileMetadataSnapshot, LocalState,
    PageDownloadCandidate, PageDownloadDiscovery, QueueActionReceipt, RecentFileSnapshot,
    StorageSnapshot,
};
use reqwest::blocking::Client;
use reqwest::header::CONTENT_TYPE;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use std::time::UNIX_EPOCH;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use url::Url;

pub(crate) struct BrowserDownloadCaptureService;

impl BrowserDownloadCaptureService {
    pub(crate) fn capture_refusal(capture: &Value) -> Option<&'static str> {
        if capture
            .get("incognito")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Some("Las descargas privadas no se transfieren automáticamente");
        }
        // No known danger is not proof of a completed antivirus check. Keep
        // browser warning, scanning, accepted-warning and unknown states with
        // Chromium. Older/malformed payloads fall back to the browser too.
        if capture.get("danger").and_then(Value::as_str) != Some("safe") {
            return Some(
                "El navegador debe gestionar esta descarga y sus comprobaciones de seguridad",
            );
        }
        None
    }

    pub(crate) fn source(capture: &Value) -> String {
        capture
            .get("finalUrl")
            .or_else(|| capture.get("url"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    pub(crate) fn duplicate_job(
        connection: &Connection,
        source: &str,
    ) -> Result<Option<i64>, String> {
        connection
            .query_row(
                "SELECT jobs.id FROM jobs INNER JOIN download_jobs ON download_jobs.job_id=jobs.id WHERE download_jobs.url=?1 AND jobs.status NOT IN ('cancelled','failed') LIMIT 1",
                params![source],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn respond(request_id: &str, response: Value) -> Result<Value, String> {
        extension_bridge::write_capture_response(request_id, &response)?;
        Ok(response)
    }

    pub(crate) fn accept(
        request_id: &str,
        capture: Value,
        app: &AppHandle,
        state: &LocalState,
    ) -> Result<Value, String> {
        if let Some(error) = Self::capture_refusal(&capture) {
            return Self::respond(
                request_id,
                json!({
                    "ok": false,
                    "status": "unsupported",
                    "requestId": request_id,
                    "error": error
                }),
            );
        }
        let source = Self::source(&capture);
        let parsed = match parse_public_http_url(&source, "La descarga capturada no es HTTP/HTTPS")
        {
            Ok(parsed) => parsed,
            Err(error) => {
                return Self::respond(
                    request_id,
                    json!({ "ok": false, "status": "unsupported", "requestId": request_id, "error": error }),
                )
            }
        };
        let normalized_source = parsed.to_string();
        let duplicate = {
            let connection = state
                .connection
                .lock()
                .map_err(|_| "No se pudo bloquear la base local".to_string())?;
            Self::duplicate_job(&connection, &normalized_source)?
        };
        if let Some(job_id) = duplicate {
            return Self::respond(
                request_id,
                json!({ "ok": false, "status": "duplicate", "requestId": request_id, "jobId": job_id }),
            );
        }
        let destination_root = match choose_job_download_root(app, state) {
            Ok(Some(path)) => path,
            Ok(None) => current_downloads_dir(state)?,
            Err(error) if error == DOWNLOAD_LOCATION_CANCELLED => {
                return Self::respond(
                    request_id,
                    json!({ "ok": false, "status": "cancelled", "requestId": request_id }),
                )
            }
            Err(error) => {
                return Self::respond(
                    request_id,
                    json!({ "ok": false, "status": "temporary_failure", "requestId": request_id, "error": error }),
                )
            }
        };
        let behavior = {
            let connection = state
                .connection
                .lock()
                .map_err(|_| "No se pudo bloquear la base local".to_string())?;
            read_download_behavior_settings(&connection)
        };
        let captured_filename = capture
            .get("filename")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let content_disposition = capture.get("contentDisposition").and_then(Value::as_str);
        let mime = capture.get("mime").and_then(Value::as_str);
        let referrer = capture
            .get("referrer")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let source_filename = resolve_download_filename(
            &parsed,
            &parsed,
            captured_filename,
            content_disposition,
            mime,
        );
        let filename = original_or_generated_filename(
            &source_filename,
            None,
            behavior.use_original_file_names,
        );
        let destination = categorized_download_dir(
            &destination_root,
            category_folder_for_filename(&filename),
            behavior.create_category_folders,
        );
        let receipt = match create_http_download_job(
            &state.db_path,
            state.active_downloads.clone(),
            &destination,
            &parsed,
            &filename,
            "Descarga capturada desde el navegador",
            referrer,
        ) {
            Ok(receipt) => receipt,
            Err(error) => {
                return Self::respond(
                    request_id,
                    json!({ "ok": false, "status": "temporary_failure", "requestId": request_id, "error": error }),
                )
            }
        };
        Self::respond(
            request_id,
            json!({
                "ok": true,
                "status": "accepted",
                "requestId": request_id,
                "jobId": receipt.job_id,
                "filename": receipt.filename,
                "destination": receipt.destination
            }),
        )
    }

    pub(crate) async fn prepare(
        request_id: &str,
        capture: Value,
        app: AppHandle,
        state: &LocalState,
    ) -> Result<Value, String> {
        if let Some(error) = Self::capture_refusal(&capture) {
            return Self::respond(
                request_id,
                json!({
                    "ok": false,
                    "status": "unsupported",
                    "requestId": request_id,
                    "error": error
                }),
            );
        }
        let source = Self::source(&capture);
        let parsed = match parse_public_http_url(&source, "La descarga capturada no es HTTP/HTTPS")
        {
            Ok(parsed) => parsed,
            Err(error) => {
                return Self::respond(
                    request_id,
                    json!({ "ok": false, "status": "unsupported", "requestId": request_id, "error": error }),
                )
            }
        };
        let normalized_source = parsed.to_string();
        let duplicate = {
            let connection = state
                .connection
                .lock()
                .map_err(|_| "No se pudo bloquear la base local".to_string())?;
            Self::duplicate_job(&connection, &normalized_source)?
        };
        if let Some(job_id) = duplicate {
            return Self::respond(
                request_id,
                json!({ "ok": false, "status": "duplicate", "requestId": request_id, "jobId": job_id }),
            );
        }
        let captured_filename = capture
            .get("filename")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let content_disposition = capture.get("contentDisposition").and_then(Value::as_str);
        let mime = capture
            .get("mime")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let filename = resolve_download_filename(
            &parsed,
            &parsed,
            captured_filename,
            content_disposition,
            Some(mime),
        );
        let options = json!({
            "filename": filename.clone(),
            "mime": mime,
            "windowMode": "foreground",
            "pageTitle": "Preparar descarga HTTP",
            "title": "Preparar descarga HTTP"
        });
        if let Err(error) = crate::subwindows::open_preparation_window(
            "direct".to_string(),
            normalized_source,
            Some(options),
            app,
        )
        .await
        {
            return Self::respond(
                request_id,
                json!({ "ok": false, "status": "preparation_failed", "requestId": request_id, "error": error }),
            );
        }
        Self::respond(
            request_id,
            json!({
                "ok": true,
                "status": "review_opened",
                "requestId": request_id,
                "filename": filename
            }),
        )
    }
}

#[cfg(test)]
mod browser_capture_security_tests {
    use super::*;

    #[test]
    fn browser_capture_requires_explicit_safe_classification() {
        assert!(BrowserDownloadCaptureService::capture_refusal(&json!({
            "danger": "safe", "incognito": false
        }))
        .is_none());
        for payload in [
            json!({}),
            json!({"danger": null}),
            json!({"danger": false}),
            json!({"danger": "url"}),
            json!({"danger": "uncommon"}),
            json!({"danger": "content"}),
            json!({"danger": "accepted"}),
            json!({"danger": "asyncScanning"}),
            json!({"danger": "future-value"}),
            json!({"danger": "SAFE"}),
            json!({"danger": "safe", "incognito": true}),
        ] {
            assert!(BrowserDownloadCaptureService::capture_refusal(&payload).is_some());
        }
    }
}

pub(crate) fn download_activity_snapshot(
    state: State<'_, LocalState>,
) -> Result<DownloadActivitySnapshot, String> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    read_download_activity(&connection, true)
}
pub(crate) fn desktop_snapshot(state: State<'_, LocalState>) -> Result<DesktopSnapshot, String> {
    let downloads_dir = current_downloads_dir(&state)?;
    let free_bytes = fs2::available_space(&downloads_dir).unwrap_or(0);
    let total_bytes = fs2::total_space(&downloads_dir).unwrap_or(0);
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;

    let currency = read_currency_snapshot(&connection);

    let activity = read_download_activity(&connection, false)?;

    let mut recent_statement = connection
        .prepare(
            "SELECT id,name,path,category,opened_at,kind
             FROM recent_files
             ORDER BY opened_at DESC
             LIMIT 8",
        )
        .map_err(|error| error.to_string())?;
    let recent_files = recent_statement
        .query_map([], |row| {
            Ok(RecentFileSnapshot {
                id: row.get(0)?,
                name: row.get(1)?,
                path: row.get(2)?,
                category: row.get(3)?,
                opened_at: row.get(4)?,
                kind: row.get(5)?,
            })
        })
        .map_err(|error| error.to_string())?
        .filter_map(Result::ok)
        .collect();

    let recoverable_direct_jobs = {
        let mut statement = connection
            .prepare(
                "SELECT jobs.id
                 FROM jobs
                 INNER JOIN download_jobs ON download_jobs.job_id=jobs.id
                 WHERE jobs.status IN ('queued','running')
                 ORDER BY jobs.updated_at ASC
                 LIMIT 12",
            )
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], |row| row.get::<_, i64>(0))
            .map_err(|error| error.to_string())?;
        rows.flatten().collect::<Vec<_>>()
    };

    let snapshot = DesktopSnapshot {
        storage: StorageSnapshot {
            free_bytes,
            total_bytes,
        },
        currency,
        queue: activity.queue,
        jobs: activity.jobs,
        playlist_batches: activity.playlist_batches,
        recent_files,
    };

    drop(recent_statement);
    drop(connection);

    for job_id in recoverable_direct_jobs {
        run_download_worker(
            state.db_path.clone(),
            state.active_downloads.clone(),
            job_id,
        );
    }

    Ok(snapshot)
}
pub(crate) fn desktop_settings(
    state: State<'_, LocalState>,
) -> Result<DesktopSettingsSnapshot, String> {
    let downloads_dir = current_downloads_dir(&state)?;
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let download_behavior = read_download_behavior_settings(&connection);
    let media_path = |mode: &str| {
        super::read_media_directory(&connection, super::media_directory_setting(mode))
            .unwrap_or_else(|| {
                categorized_download_dir(
                    &downloads_dir,
                    category_folder_for_media_mode(mode),
                    download_behavior.create_category_folders,
                )
            })
            .to_string_lossy()
            .into_owned()
    };
    Ok(DesktopSettingsSnapshot {
        downloads_dir: downloads_dir.to_string_lossy().to_string(),
        download_concurrency: read_download_concurrency_settings(&connection),
        download_behavior,
        media_video_directory: media_path("video_mp4"),
        media_audio_directory: media_path("audio_best"),
    })
}
pub(crate) async fn choose_download_directory(
    app: AppHandle,
    state: State<'_, LocalState>,
    scope: Option<&str>,
) -> Result<Option<String>, String> {
    let key = match scope {
        None => "downloads_dir",
        Some("video") => super::MEDIA_VIDEO_DIRECTORY_KEY,
        Some("audio") => super::MEDIA_AUDIO_DIRECTORY_KEY,
        Some(_) => return Err("Invalid download folder scope".into()),
    };
    let _picker_guard = DOWNLOAD_DIRECTORY_PICKER_LOCK
        .get_or_init(|| Mutex::new(()))
        .try_lock()
        .map_err(|_| "Ya hay un selector de destino abierto".to_string())?;
    let title = if crate::commands::settings::application_ui_locale(&app) == "es" {
        "Elegir carpeta de descargas de Clear Download Manager"
    } else {
        "Choose a Clear Download Manager download folder"
    };
    let selected = app.dialog().file().set_title(title).blocking_pick_folder();

    let Some(selected) = selected else {
        return Ok(None);
    };
    let selected = selected
        .into_path()
        .map_err(|error| format!("La carpeta seleccionada no es válida: {error}"))?;
    fs::create_dir_all(&selected)
        .map_err(|error| format!("No se pudo preparar la carpeta: {error}"))?;
    let selected = selected
        .canonicalize()
        .map_err(|error| format!("No se pudo validar la carpeta: {error}"))?;

    {
        let connection = state
            .connection
            .lock()
            .map_err(|_| "No se pudo bloquear la base local".to_string())?;
        connection
            .execute(
                "INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,CURRENT_TIMESTAMP)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=CURRENT_TIMESTAMP",
                params![key, selected.to_string_lossy().to_string()],
            )
            .map_err(|error| error.to_string())?;
    }
    if scope.is_none() {
        let mut downloads_dir = state
            .downloads_dir
            .lock()
            .map_err(|_| "No se pudo actualizar la carpeta de descargas".to_string())?;
        *downloads_dir = selected.clone();
    }
    Ok(Some(selected.to_string_lossy().to_string()))
}
pub(crate) fn open_download_directory(
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<(), String> {
    let downloads_dir = current_downloads_dir(&state)?;
    fs::create_dir_all(&downloads_dir).map_err(|error| error.to_string())?;
    app.opener()
        .open_path(downloads_dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|error| error.to_string())
}
pub(crate) fn reveal_local_file(path: String, app: AppHandle) -> Result<(), String> {
    let file_path = PathBuf::from(path)
        .canonicalize()
        .map_err(|_| "La ruta no existe".to_string())?;
    if file_path.is_dir() {
        return app
            .opener()
            .open_path(file_path.to_string_lossy().to_string(), None::<&str>)
            .map_err(|error| error.to_string());
    }
    if !file_path.is_file() {
        return Err("La ruta no corresponde a un archivo ni a una carpeta".into());
    }
    app.opener()
        .reveal_item_in_dir(file_path)
        .map_err(|error| error.to_string())
}
pub(crate) async fn queue_http_download(
    url: String,
    filename: Option<String>,
    extension_filename: Option<String>,
    extension_mime: Option<String>,
    extension_expected_extension: Option<String>,
    destination_root: Option<PathBuf>,
    state: State<'_, LocalState>,
) -> Result<DownloadQueueReceipt, String> {
    let default_downloads_dir = current_downloads_dir(&state)?;
    let destination_root = destination_root.unwrap_or(default_downloads_dir);
    let behavior = {
        let connection = state
            .connection
            .lock()
            .map_err(|_| "No se pudo bloquear la base local".to_string())?;
        read_download_behavior_settings(&connection)
    };
    let explicit_filename = filename.clone();
    let db_path = state.db_path.clone();
    let active_downloads = state.active_downloads.clone();
    let prepared = tauri::async_runtime::spawn_blocking(move || {
        let original_url = parse_public_http_url(&url, "El enlace no es válido")?;
        let request_url =
            canonical_google_docs_export_url(&original_url).unwrap_or_else(|| original_url.clone());
        let probe = match remote_download_probe(&request_url) {
            Ok(metadata) => Some(metadata),
            Err(error) if error.starts_with("http_probe_status:") => return Err(error),
            Err(_) => None,
        };
        let final_url = probe
            .as_ref()
            .map(|metadata| metadata.final_url.clone())
            .unwrap_or(request_url);
        let source_filename = resolve_extension_download_filename(
            &original_url,
            &final_url,
            extension_filename.as_deref(),
            None,
            probe
                .as_ref()
                .and_then(|metadata| metadata.content_disposition.as_deref()),
            probe
                .as_ref()
                .and_then(|metadata| metadata.content_type.as_deref())
                .or(extension_mime.as_deref()),
            extension_expected_extension.as_deref(),
        );
        let html = probe
            .as_ref()
            .and_then(|metadata| metadata.content_type.as_deref())
            .map(response_classification::is_html_content_type_for_queue)
            .unwrap_or(false);
        let resolved_filename = original_or_generated_filename(
            &source_filename,
            filename.as_deref(),
            behavior.use_original_file_names,
        );
        Ok::<_, String>((
            original_url,
            final_url,
            source_filename,
            resolved_filename,
            html,
        ))
    })
    .await
    .map_err(|error| format!("No se pudo preparar la descarga: {error}"))??;
    let (original_url, final_url, source_filename, resolved_filename, html) = prepared;
    if html {
        if response_classification::is_supported_media_host(&original_url)
            || response_classification::is_supported_media_host(&final_url)
        {
            let media_root = categorized_download_dir(
                &destination_root,
                category_folder_for_media_mode("video_mp4"),
                behavior.create_category_folders,
            );
            let media_filename = explicit_filename
                .as_deref()
                .map(crate::downloads::sanitize_filename)
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    (behavior.use_original_file_names
                        && !source_filename
                            .to_ascii_lowercase()
                            .starts_with("descarga."))
                    .then(|| source_filename.clone())
                });
            let media_receipt = crate::media::queue_media_download_named(
                original_url.to_string(),
                source_filename
                    .rsplit_once('.')
                    .map(|(stem, _)| stem)
                    .unwrap_or(&source_filename)
                    .to_string(),
                None,
                "bestvideo+bestaudio/best".into(),
                "video_mp4".into(),
                None,
                media_filename,
                Some(destination_root),
                state,
            )?;
            return Ok(DownloadQueueReceipt {
                job_id: media_receipt.job_id,
                filename: media_receipt.title,
                destination: media_root.to_string_lossy().to_string(),
                resumable: false,
            });
        }
        return Err("html_direct_unsupported: el enlace devolvió una página HTML y no pertenece a una plataforma multimedia soportada".into());
    }
    let downloads_dir = categorized_download_dir(
        &destination_root,
        category_folder_for_filename(
            if behavior.use_original_file_names && explicit_filename.is_none() {
                &source_filename
            } else {
                &resolved_filename
            },
        ),
        behavior.create_category_folders,
    );
    create_http_download_job(
        &db_path,
        active_downloads,
        &downloads_dir,
        &final_url,
        &resolved_filename,
        "En cola",
        None,
    )
}
pub(crate) async fn accept_browser_download_capture(
    request_id: String,
    capture: Value,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<Value, String> {
    let foreground = capture
        .get("windowMode")
        .or_else(|| capture.get("windowBehavior"))
        .and_then(Value::as_str)
        .is_some_and(|value| value.eq_ignore_ascii_case("foreground"));
    if foreground {
        return BrowserDownloadCaptureService::prepare(&request_id, capture, app, &state).await;
    }
    BrowserDownloadCaptureService::accept(&request_id, capture, &app, &state)
}
pub(crate) fn set_job_status(
    id: i64,
    status: String,
    state: State<'_, LocalState>,
) -> Result<(), String> {
    const ALLOWED: [&str; 6] = [
        "queued",
        "running",
        "paused",
        "cancelled",
        "completed",
        "failed",
    ];
    if !ALLOWED.contains(&status.as_str()) {
        return Err("Estado no permitido".into());
    }
    if status == "cancelled" {
        stop_job_internal(id, false, &state)?;
        return Ok(());
    }

    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let current_status: String = connection
        .query_row("SELECT status FROM jobs WHERE id=?1", params![id], |row| {
            row.get(0)
        })
        .map_err(|_| "La tarea ya no existe".to_string())?;
    if status == "running" && current_status == "running" {
        return Ok(());
    }
    let is_media = connection
        .query_row(
            "SELECT 1 FROM media_jobs WHERE job_id=?1",
            params![id],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .is_some();
    if matches!(status.as_str(), "queued" | "running")
        && job_uses_legacy_removed_provider(&connection, id)?
    {
        return Err(legacy_removed_provider_error());
    }
    let torrent_destination: Option<String> = connection
        .query_row(
            "SELECT destination_dir FROM torrent_jobs WHERE job_id=?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let is_torrent = torrent_destination.is_some();
    if is_torrent
        && status == "paused"
        && !matches!(current_status.as_str(), "queued" | "running" | "paused")
    {
        return Err("El torrent ya no está activo.".into());
    }
    if status == "running" {
        if matches!(current_status.as_str(), "completed" | "cancelled") {
            return Err("Una tarea completada o cancelada no puede reanudarse".into());
        }
        connection
            .execute(
                "UPDATE jobs SET status='queued',detail='Esperando que termine el proceso anterior…',updated_at=CURRENT_TIMESTAMP WHERE id=?1 AND status NOT IN ('completed','cancelled')",
                params![id],
            )
            .map_err(|error| error.to_string())?;
        drop(connection);
        if is_media {
            let runtime = state
                .media_runtime()
                .ok_or_else(crate::components::media_tools_required_error)?;
            resume_media_worker_when_idle(
                state.db_path.clone(),
                runtime,
                state.active_media_pids.clone(),
                state.external_processes.clone(),
                id,
            );
        } else if is_torrent {
            let aria2_path = state
                .aria2_path()
                .ok_or_else(crate::components::torrent_engine_required_error)?;
            resume_torrent_worker_when_idle(
                state.db_path.clone(),
                aria2_path,
                state.active_media_pids.clone(),
                id,
            );
        } else {
            resume_download_worker_when_idle(
                state.db_path.clone(),
                state.active_downloads.clone(),
                id,
            );
        }
        return Ok(());
    }

    connection
        .execute(
            "UPDATE jobs SET status=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![status, id],
        )
        .map_err(|error| error.to_string())?;
    if is_media {
        connection
            .execute(
                "UPDATE playlist_items SET status=?1 WHERE job_id=?2 AND status NOT IN ('completed')",
                params![status, id],
            )
            .map_err(|error| error.to_string())?;
    }
    if status == "paused" {
        connection
            .execute(
                "UPDATE download_jobs SET speed_bps=0,eta_seconds=0,updated_at=CURRENT_TIMESTAMP WHERE job_id=?1",
                params![id],
            )
            .map_err(|error| error.to_string())?;
        connection
            .execute(
                "UPDATE media_jobs SET speed_bps=0,eta_seconds=0,updated_at=CURRENT_TIMESTAMP WHERE job_id=?1",
                params![id],
            )
            .map_err(|error| error.to_string())?;
        connection
            .execute(
                "UPDATE torrent_jobs SET speed_bps=0,eta_seconds=0,updated_at=CURRENT_TIMESTAMP WHERE job_id=?1",
                params![id],
            )
            .map_err(|error| error.to_string())?;
    }
    drop(connection);

    if status == "paused" && (is_media || is_torrent) {
        if let Ok(active) = state.active_media_pids.lock() {
            if let Some(pid) = active.get(&id).copied().filter(|pid| *pid > 0) {
                kill_process_tree(pid);
            }
        }
        terminate_external_processes(&state.external_processes, id);
    }
    Ok(())
}
pub(crate) fn job_storage_preview(
    id: i64,
    state: State<'_, LocalState>,
) -> Result<JobStoragePreview, String> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let record = load_job_storage_record(&connection, id)?;
    drop(connection);
    let managed_root = current_downloads_dir(&state)?;
    let final_paths = deduplicate_storage_paths(job_final_storage_paths(&record));
    let partial_paths = deduplicate_storage_paths(job_partial_storage_paths(&record));
    let all_paths = deduplicate_storage_paths(
        final_paths
            .iter()
            .chain(partial_paths.iter())
            .cloned()
            .collect(),
    );
    let mut safety_warning = None;
    for (path, _) in &all_paths {
        if let Err(error) = validate_managed_candidate(&managed_root, path) {
            safety_warning = Some(error);
            break;
        }
    }
    let storage_exists = all_paths.iter().any(|(path, _)| path.exists());
    let active = job_is_active(&state, id)
        || matches!(record.status.as_str(), "running" | "queued" | "paused");
    Ok(JobStoragePreview {
        job_id: id,
        title: record.title,
        status: record.status.clone(),
        active,
        can_emergency_stop: record.status != "completed",
        managed_root: managed_root.to_string_lossy().to_string(),
        final_paths: final_paths
            .into_iter()
            .map(|(path, _)| path.to_string_lossy().to_string())
            .collect(),
        partial_paths: partial_paths
            .into_iter()
            .map(|(path, _)| path.to_string_lossy().to_string())
            .collect(),
        storage_exists,
        safe_for_storage_deletion: safety_warning.is_none(),
        safety_warning,
    })
}

pub(crate) fn rename_completed_download(
    id: i64,
    new_name: String,
    state: State<'_, LocalState>,
) -> Result<String, String> {
    let mut connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let record = load_job_storage_record(&connection, id)?;
    if record.status != "completed" {
        return Err("Solo se pueden renombrar descargas completadas.".into());
    }
    if record.torrent_destination_dir.is_some() {
        return Err("No se pueden renombrar carpetas torrent desde esta acción.".into());
    }
    let is_direct = record.direct_destination.is_some();
    if new_name.trim().is_empty() {
        return Err("Escribe un nombre de archivo válido.".into());
    }
    let old_path = match (record.direct_destination, record.media_output) {
        (Some(_), Some(_)) => {
            return Err("La descarga tiene más de una ruta final; no se modificó.".into())
        }
        (Some(path), None) | (None, Some(path)) => path,
        (None, None) => return Err("No se encontró el archivo descargado.".into()),
    };
    if !old_path.is_absolute() {
        return Err("La ruta del archivo descargado no es absoluta.".into());
    }
    let metadata = old_path
        .symlink_metadata()
        .map_err(|error| format!("No se pudo inspeccionar el archivo: {error}"))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err("La ruta final no es un archivo normal.".into());
    }
    // Destination folders can be chosen by the user outside CDM's default
    // Downloads directory. Canonicalize the exact database-owned file path
    // rather than restricting rename to that default directory.
    let old_path = old_path
        .canonicalize()
        .map_err(|error| format!("No se pudo resolver el archivo descargado: {error}"))?;

    let requested = sanitize_filename(new_name.trim());
    let requested_path = std::path::Path::new(&requested);
    let original_extension = old_path.extension().and_then(|value| value.to_str());
    let requested_stem = if original_extension.is_some() {
        requested_path.file_stem().and_then(|value| value.to_str())
    } else {
        requested_path.file_name().and_then(|value| value.to_str())
    }
    .filter(|value| !value.trim().is_empty())
    .ok_or_else(|| "Escribe un nombre de archivo válido.".to_string())?;
    let final_name = match original_extension {
        Some(extension) => format!("{requested_stem}.{extension}"),
        None => requested.clone(),
    };
    let parent = old_path
        .parent()
        .ok_or_else(|| "No se encontró la carpeta del archivo.".to_string())?;
    let new_path = parent.join(final_name);
    if new_path.parent() != Some(parent) {
        return Err("El nuevo nombre no puede mover el archivo a otra carpeta.".into());
    }
    if old_path == new_path
        || old_path
            .to_string_lossy()
            .eq_ignore_ascii_case(&new_path.to_string_lossy())
    {
        return Ok(old_path.to_string_lossy().to_string());
    }
    if new_path.exists() {
        return Err("Ya existe un archivo con ese nombre en la carpeta.".into());
    }
    let new_value = new_path.to_string_lossy().to_string();
    let new_title = new_path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    let transaction = connection
        .transaction()
        .map_err(|error| format!("No se pudo preparar el cambio: {error}"))?;
    fs::rename(&old_path, &new_path)
        .map_err(|error| format!("No se pudo renombrar el archivo: {error}"))?;

    let updates = (|| -> Result<(), String> {
        let updated = transaction
            .execute(
                "UPDATE jobs SET title=?1,updated_at=CURRENT_TIMESTAMP WHERE id=?2 AND status='completed'",
                params![new_title, id],
            )
            .map_err(|error| error.to_string())?;
        if updated != 1 {
            return Err("La descarga ya no está disponible para renombrarla.".into());
        }
        let path_rows = if is_direct {
            transaction
                .execute(
                    "UPDATE download_jobs SET destination=?1 WHERE job_id=?2",
                    params![new_value, id],
                )
                .map_err(|error| error.to_string())?
        } else {
            let path_rows = transaction
                .execute(
                    "UPDATE media_jobs SET output_path=?1,updated_at=CURRENT_TIMESTAMP WHERE job_id=?2",
                    params![new_value, id],
                )
                .map_err(|error| error.to_string())?;
            transaction
                .execute(
                    "UPDATE playlist_items SET output_path=?1 WHERE job_id=?2",
                    params![new_value, id],
                )
                .map_err(|error| error.to_string())?;
            path_rows
        };
        if path_rows != 1 {
            return Err("No se pudo actualizar la ruta registrada de la descarga.".into());
        }
        transaction.commit().map_err(|error| error.to_string())
    })();
    if let Err(error) = updates {
        let _ = fs::rename(&new_path, &old_path);
        return Err(format!("No se pudo guardar el nuevo nombre: {error}"));
    }
    Ok(new_value)
}

pub(crate) fn emergency_stop_job(
    id: i64,
    delete_partial: bool,
    state: State<'_, LocalState>,
) -> Result<CancelJobReceipt, String> {
    stop_job_internal(id, delete_partial, &state)
}
pub(crate) fn cancel_download_job(
    id: i64,
    delete_partial: bool,
    state: State<'_, LocalState>,
) -> Result<CancelJobReceipt, String> {
    stop_job_internal(id, delete_partial, &state)
}
pub(crate) fn delete_download_job(
    id: i64,
    delete_storage: bool,
    state: State<'_, LocalState>,
) -> Result<DeleteJobReceipt, String> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let record = load_job_storage_record(&connection, id)?;
    drop(connection);

    let was_active = job_is_active(&state, id)
        || matches!(record.status.as_str(), "running" | "queued" | "paused");

    let managed_root = current_downloads_dir(&state)?;
    let final_paths = deduplicate_storage_paths(job_final_storage_paths(&record));
    let storage_paths = deduplicate_storage_paths(
        final_paths
            .iter()
            .cloned()
            .chain(job_partial_storage_paths(&record))
            .collect(),
    );
    if delete_storage {
        for (path, _) in &storage_paths {
            validate_managed_candidate(&managed_root, path)?;
        }
    }

    // Stop and mark the row before any asynchronous cleanup can run. Workers
    // only claim queued/running rows, and their finalizers require running
    // status, so this tombstone prevents a late worker from resurrecting the
    // deleted task.
    if was_active && record.status != "completed" {
        stop_job_for_deletion(id, &state)?;
        schedule_job_deletion_after_idle(
            id,
            delete_storage,
            state.db_path.clone(),
            state.active_downloads.clone(),
            state.active_media_pids.clone(),
            state.external_processes.clone(),
            managed_root.to_path_buf(),
            final_paths,
            storage_paths,
        );
        return Ok(DeleteJobReceipt {
            job_id: id,
            delete_storage,
            record_deleted: false,
            stopped_active_job: true,
            cleanup_pending: true,
            removed_paths: Vec::new(),
        });
    }

    let mut removed_paths = Vec::new();
    if delete_storage {
        for (path, is_directory) in &storage_paths {
            if remove_managed_storage_path(&managed_root, path, *is_directory)? {
                removed_paths.push(path.to_string_lossy().to_string());
            }
        }
    }

    let mut connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    if delete_storage {
        for (path, _) in job_final_storage_paths(&record) {
            transaction
                .execute(
                    "DELETE FROM recent_files WHERE path=?1",
                    params![path.to_string_lossy().to_string()],
                )
                .map_err(|error| error.to_string())?;
        }
    }
    let affected = transaction
        .execute("DELETE FROM jobs WHERE id=?1", params![id])
        .map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    if affected == 0 {
        return Err("La tarea ya no existe".into());
    }

    Ok(DeleteJobReceipt {
        job_id: id,
        delete_storage,
        record_deleted: true,
        stopped_active_job: was_active,
        cleanup_pending: false,
        removed_paths,
    })
}
pub(crate) fn delete_playlist_batch(
    batch_id: i64,
    delete_storage: bool,
    state: State<'_, LocalState>,
) -> Result<DeletePlaylistReceipt, String> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let exists = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM playlist_batches WHERE id=?1)",
            params![batch_id],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|error| error.to_string())?
        != 0;
    if !exists {
        return Err("La playlist ya no existe".into());
    }
    let job_ids;
    {
        let mut statement = connection
            .prepare(
                "SELECT job_id FROM playlist_items WHERE batch_id=?1 AND job_id IS NOT NULL ORDER BY position",
            )
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map(params![batch_id], |row| row.get::<_, i64>(0))
            .map_err(|error| error.to_string())?;
        job_ids = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
    }
    let mut records = job_ids
        .iter()
        .filter_map(|job_id| load_job_storage_record(&connection, *job_id).ok())
        .collect::<Vec<_>>();
    drop(connection);

    let mut stopped_active_jobs = 0usize;
    for record in &records {
        let active = job_is_active(&state, record.job_id)
            || matches!(record.status.as_str(), "running" | "queued" | "paused");
        if active {
            stop_job_internal(record.job_id, false, &state)?;
            if !wait_for_job_idle(&state, record.job_id) {
                return Err(format!(
                    "El elemento {} todavía está cerrando sus procesos. Intenta eliminar la playlist nuevamente.",
                    record.title
                ));
            }
            stopped_active_jobs += 1;
        }
    }

    if stopped_active_jobs > 0 {
        let connection = state
            .connection
            .lock()
            .map_err(|_| "No se pudo bloquear la base local".to_string())?;
        records = job_ids
            .iter()
            .filter_map(|job_id| load_job_storage_record(&connection, *job_id).ok())
            .collect();
    }

    let managed_root = current_downloads_dir(&state)?;
    let mut storage_paths = records
        .iter()
        .flat_map(|record| {
            job_final_storage_paths(record)
                .into_iter()
                .chain(job_partial_storage_paths(record))
        })
        .collect::<Vec<_>>();
    storage_paths.extend(
        records
            .iter()
            .filter_map(|record| record.media_destination_dir.clone())
            .map(|path| (path, true)),
    );
    let mut storage_paths = deduplicate_storage_paths(storage_paths);
    storage_paths.sort_by(|left, right| {
        left.1.cmp(&right.1).then_with(|| {
            right
                .0
                .components()
                .count()
                .cmp(&left.0.components().count())
        })
    });
    if delete_storage {
        for (path, _) in &storage_paths {
            validate_managed_candidate(&managed_root, path)?;
        }
    }

    let mut removed_paths = Vec::new();
    if delete_storage {
        for (path, is_directory) in &storage_paths {
            if remove_managed_storage_path(&managed_root, path, *is_directory)? {
                removed_paths.push(path.to_string_lossy().to_string());
            }
        }
    }

    let mut connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    if delete_storage {
        for record in &records {
            for (path, _) in job_final_storage_paths(record) {
                transaction
                    .execute(
                        "DELETE FROM recent_files WHERE path=?1",
                        params![path.to_string_lossy().to_string()],
                    )
                    .map_err(|error| error.to_string())?;
            }
        }
    }
    let affected = transaction
        .execute(
            "DELETE FROM playlist_batches WHERE id=?1",
            params![batch_id],
        )
        .map_err(|error| error.to_string())?;
    for job_id in &job_ids {
        transaction
            .execute("DELETE FROM jobs WHERE id=?1", params![job_id])
            .map_err(|error| error.to_string())?;
    }
    transaction.commit().map_err(|error| error.to_string())?;
    if affected == 0 {
        return Err("La playlist ya no existe".into());
    }

    Ok(DeletePlaylistReceipt {
        batch_id,
        delete_storage,
        record_deleted: true,
        stopped_active_jobs,
        removed_paths,
    })
}
pub(crate) fn choose_local_file(
    kind: String,
    category: String,
    app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<Option<String>, String> {
    let selected = app
        .dialog()
        .file()
        .set_title("Elegir archivo local")
        .blocking_pick_file();
    let Some(selected) = selected else {
        return Ok(None);
    };
    let path = selected
        .into_path()
        .map_err(|error| format!("El archivo seleccionado no es válido: {error}"))?
        .canonicalize()
        .map_err(|error| format!("No se pudo validar el archivo: {error}"))?;
    if !path.is_file() {
        return Err("La ruta seleccionada no corresponde a un archivo".into());
    }
    let path_text = path.to_string_lossy().to_string();
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("Archivo local")
        .to_string();
    let safe_category = category.chars().take(48).collect::<String>();
    let safe_kind = kind.chars().take(24).collect::<String>();
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    connection
        .execute(
            "INSERT INTO recent_files(name,path,category,kind,opened_at) VALUES(?1,?2,?3,?4,CURRENT_TIMESTAMP)
             ON CONFLICT(path) DO UPDATE SET name=excluded.name,category=excluded.category,kind=excluded.kind,opened_at=CURRENT_TIMESTAMP",
            params![name, path_text, safe_category, safe_kind],
        )
        .map_err(|error| error.to_string())?;
    Ok(Some(path.to_string_lossy().to_string()))
}
pub(crate) fn open_local_file(path: String, app: AppHandle) -> Result<(), String> {
    let file_path = PathBuf::from(path)
        .canonicalize()
        .map_err(|_| "El archivo no existe".to_string())?;
    if !file_path.is_file() {
        return Err("La ruta no corresponde a un archivo".into());
    }
    let file_path = file_path.to_string_lossy().into_owned();
    app.opener()
        .open_path(file_path, None::<&str>)
        .map_err(|error| error.to_string())?;
    Ok(())
}
pub(crate) fn open_local_video_with_windows(path: String, app: AppHandle) -> Result<(), String> {
    let file_path = PathBuf::from(path)
        .canonicalize()
        .map_err(|_| "WINDOWS_VIDEO_FILE_MISSING".to_string())?;
    if !file_path.is_file() {
        return Err("WINDOWS_VIDEO_FILE_MISSING".into());
    }
    let extension = file_path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|value| {
            matches!(
                value.as_str(),
                "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v"
            )
        })
        .ok_or_else(|| "WINDOWS_VIDEO_OPEN_FAILED".to_string())?;

    #[cfg(windows)]
    let shell_path = {
        if windows_video_handler_is_cdm(&extension) {
            return Err("WINDOWS_VIDEO_HANDLER_IS_CDM".into());
        }
        // The opener uses ShellExecuteExW with the default verb. Supply the
        // equivalent Explorer path when canonicalize() added a verbatim prefix.
        dunce::simplified(&file_path)
    };
    #[cfg(not(windows))]
    let shell_path = {
        let _ = extension;
        &file_path
    };
    app.opener()
        .open_path(shell_path.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|_| "WINDOWS_VIDEO_OPEN_FAILED".to_string())
}

#[cfg(windows)]
fn windows_video_handler_is_cdm(extension: &str) -> bool {
    let current_exe = std::env::current_exe().ok();
    windows_default_handler(extension)
        .is_some_and(|handler| is_cdm_handler_path(&handler, current_exe.as_deref()))
}

#[cfg(windows)]
fn windows_default_handler(extension: &str) -> Option<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr};
    const ASSOCSTR_EXECUTABLE: i32 = 2;
    const S_FALSE: i32 = 1;
    const S_OK: i32 = 0;
    #[link(name = "shlwapi")]
    unsafe extern "system" {
        fn AssocQueryStringW(
            flags: u32,
            value: i32,
            association: *const u16,
            verb: *const u16,
            buffer: *mut u16,
            buffer_length: *mut u32,
        ) -> i32;
    }

    let association = format!(".{extension}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let mut size = 0;
    // Request the user's default verb and handler (no NOUSERSETTINGS flag).
    // Safety: association is NUL-terminated; the first call only writes size.
    let result = unsafe {
        AssocQueryStringW(
            0,
            ASSOCSTR_EXECUTABLE,
            association.as_ptr(),
            ptr::null(),
            ptr::null_mut(),
            &mut size,
        )
    };
    if result != S_FALSE || !(2..=32_768).contains(&size) {
        // Some packaged apps do not advertise a regular executable. Let the
        // Windows shell resolve them rather than trying to launch a guessed app.
        return None;
    }
    let mut buffer = vec![0u16; size as usize];
    // Safety: the UTF-16 output buffer has exactly the advertised capacity.
    let result = unsafe {
        AssocQueryStringW(
            0,
            ASSOCSTR_EXECUTABLE,
            association.as_ptr(),
            ptr::null(),
            buffer.as_mut_ptr(),
            &mut size,
        )
    };
    if result != S_OK {
        return None;
    }
    let length = buffer.iter().position(|&unit| unit == 0)?;
    Some(PathBuf::from(OsString::from_wide(&buffer[..length])))
}

#[cfg(any(windows, test))]
fn is_cdm_handler_path(handler: &std::path::Path, current_exe: Option<&std::path::Path>) -> bool {
    let Some(name) = handler.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    // Test and stable installations can be in different folders. The stock
    // executable is owned by CDM in either case.
    if name.eq_ignore_ascii_case(concat!(env!("CARGO_PKG_NAME"), ".exe")) {
        return true;
    }
    let Some((handler, current)) = handler
        .canonicalize()
        .ok()
        .zip(current_exe.and_then(|path| path.canonicalize().ok()))
    else {
        return false;
    };
    handler
        .to_string_lossy()
        .eq_ignore_ascii_case(&current.to_string_lossy())
}

pub(crate) fn record_recent_file(
    path: String,
    category: String,
    kind: String,
    state: State<'_, LocalState>,
) -> Result<(), String> {
    let file_path = PathBuf::from(&path);
    if !file_path.exists() {
        return Err("El archivo no existe".into());
    }
    let name = file_path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "Nombre de archivo inválido".to_string())?;
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    connection
        .execute(
            "INSERT INTO recent_files(name,path,category,kind,opened_at) VALUES(?1,?2,?3,?4,CURRENT_TIMESTAMP)
             ON CONFLICT(path) DO UPDATE SET name=excluded.name, category=excluded.category, kind=excluded.kind, opened_at=CURRENT_TIMESTAMP",
            params![name, path, category, kind],
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}
pub(crate) fn open_external_url(url: String, app: AppHandle) -> Result<(), String> {
    let parsed = Url::parse(url.trim()).map_err(|_| "El enlace no es válido".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Solo se permiten enlaces HTTP o HTTPS".into());
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|error| error.to_string())
}
pub(crate) fn choose_file_metadata(app: AppHandle) -> Result<Option<FileMetadataSnapshot>, String> {
    let selected = app
        .dialog()
        .file()
        .set_title("Inspeccionar archivo local")
        .blocking_pick_file();
    let Some(selected) = selected else {
        return Ok(None);
    };
    let path = selected
        .into_path()
        .map_err(|error| format!("El archivo no es válido: {error}"))?;
    let path = path
        .canonicalize()
        .map_err(|error| format!("No se pudo validar el archivo: {error}"))?;
    let metadata = fs::metadata(&path)
        .map_err(|error| format!("No se pudieron leer los metadatos: {error}"))?;
    if !metadata.is_file() {
        return Err("La selección no corresponde a un archivo".into());
    }
    let modified_unix = metadata
        .modified()
        .ok()
        .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs());
    Ok(Some(FileMetadataSnapshot {
        name: path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("Archivo")
            .to_string(),
        path: path.to_string_lossy().to_string(),
        extension: path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase(),
        size_bytes: metadata.len(),
        modified_unix,
        readonly: metadata.permissions().readonly(),
    }))
}
pub(crate) fn clear_recent_files(
    state: State<'_, LocalState>,
) -> Result<QueueActionReceipt, String> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let affected = connection
        .execute("DELETE FROM recent_files", [])
        .map_err(|error| error.to_string())?;
    Ok(QueueActionReceipt {
        affected,
        action: "recent_files_cleared".into(),
    })
}
const CLEAR_COMPLETED_HISTORY: &str = "DELETE FROM jobs WHERE status='completed'";

pub(crate) fn clear_finished_jobs(
    state: State<'_, LocalState>,
) -> Result<QueueActionReceipt, String> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let affected = connection
        .execute(CLEAR_COMPLETED_HISTORY, [])
        .map_err(|error| error.to_string())?;
    Ok(QueueActionReceipt {
        affected,
        action: "finished_jobs_cleared".into(),
    })
}
pub(crate) fn discover_page_downloads(
    url: String,
    limit: Option<usize>,
) -> Result<PageDownloadDiscovery, String> {
    let requested = parse_public_http_url(&url, "La página no es válida")?;
    ensure_public_network_resolution(&requested)?;
    let client = Client::builder()
        .dns_resolver(crate::public_dns_resolver())
        .user_agent(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/151.0.0.0 Safari/537.36",
        )
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(35))
        .referer(false)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 8 {
                return attempt.error("La página superó el límite de redirecciones");
            }
            if url_has_public_network_target(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("La redirección apunta a una dirección local o privada")
            }
        }))
        .build()
        .map_err(|error| format!("No se pudo preparar el explorador: {error}"))?;
    let response = client
        .get(requested)
        .send()
        .map_err(|error| format!("No se pudo abrir la página: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("La página respondió {}", response.status()));
    }
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !content_type.contains("text/html") && !content_type.contains("application/xhtml") {
        return Err(
            "El enlace no devolvió una página HTML. Puedes añadirlo como descarga directa".into(),
        );
    }
    let final_url = response.url().clone();
    if !url_has_public_http_target(&final_url) {
        return Err("La página terminó en una dirección local o privada no permitida".into());
    }
    const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
    let mut body = Vec::with_capacity(256 * 1024);
    response
        .take((MAX_PAGE_BYTES + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|error| format!("No se pudo leer la página: {error}"))?;
    let page_truncated = body.len() > MAX_PAGE_BYTES;
    body.truncate(MAX_PAGE_BYTES);
    let inspected_bytes = body.len();
    let html = String::from_utf8_lossy(&body);
    let page_title = html_page_title(&html);
    let requested_limit = limit.unwrap_or(120).clamp(1, 250);
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for attribute in ["href", "src", "data-src", "data-href"] {
        for raw in html_attribute_values(&html, attribute) {
            if raw.is_empty()
                || raw.starts_with('#')
                || raw.starts_with("javascript:")
                || raw.starts_with("data:")
                || raw.starts_with("blob:")
                || raw.starts_with("mailto:")
            {
                continue;
            }
            let Ok(mut parsed) = final_url.join(&raw) else {
                continue;
            };
            parsed.set_fragment(None);
            if !url_has_public_http_target(&parsed) {
                continue;
            }
            let normalized = parsed.to_string();
            if !seen.insert(normalized.clone()) {
                continue;
            }
            let Some((extension, kind, confidence)) = page_candidate_score(&parsed, attribute)
            else {
                continue;
            };
            let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
            let same_origin = final_url.host_str().is_some_and(|page_host| {
                page_host.eq_ignore_ascii_case(parsed.host_str().unwrap_or_default())
            });
            candidates.push(PageDownloadCandidate {
                filename: filename_from_url(&parsed, None),
                url: normalized,
                extension,
                kind,
                host,
                source_attribute: attribute.to_string(),
                embedded: attribute != "href" && attribute != "data-href",
                same_origin,
                confidence: confidence.saturating_sub(if same_origin { 0 } else { 4 }),
            });
        }
    }
    candidates.sort_by(|left, right| {
        right
            .confidence
            .cmp(&left.confidence)
            .then_with(|| right.same_origin.cmp(&left.same_origin))
            .then_with(|| {
                left.filename
                    .to_ascii_lowercase()
                    .cmp(&right.filename.to_ascii_lowercase())
            })
    });
    let candidates_truncated = candidates.len() > requested_limit;
    candidates.truncate(requested_limit);
    Ok(PageDownloadDiscovery {
        page_url: final_url.to_string(),
        page_title,
        candidates,
        truncated: page_truncated || candidates_truncated,
        inspected_bytes,
    })
}
pub(crate) fn inspect_download_url(url: String) -> Result<DownloadUrlInspection, String> {
    let parsed = parse_public_http_url(&url, "El enlace no es válido")?;

    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    let query = parsed.query().unwrap_or_default().to_ascii_lowercase();
    let playlist = query.contains("list=") || path.contains("playlist") || path.contains("album");
    let media_host = [
        "youtube.com",
        "youtu.be",
        "vimeo.com",
        "tiktok.com",
        "instagram.com",
        "pinterest.com",
        "pin.it",
        "x.com",
        "twitter.com",
        "facebook.com",
        "reddit.com",
        "v.redd.it",
        "soundcloud.com",
        "twitch.tv",
        "dailymotion.com",
    ]
    .iter()
    .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")));
    #[cfg(feature = "qa-media-exact-desktop-test")]
    let media_host = media_host || crate::qa_exact_desktop::fixture_scenario(&parsed).is_some();
    let direct_extensions = [
        ".zip",
        ".7z",
        ".rar",
        ".exe",
        ".msi",
        ".iso",
        ".pdf",
        ".doc",
        ".docx",
        ".xls",
        ".xlsx",
        ".ppt",
        ".pptx",
        ".txt",
        ".csv",
        ".tsv",
        ".json",
        ".xml",
        ".html",
        ".htm",
        ".md",
        ".rtf",
        ".odt",
        ".ods",
        ".odp",
        ".epub",
        ".mobi",
        ".srt",
        ".vtt",
        ".ass",
        ".jpg",
        ".jpeg",
        ".png",
        ".webp",
        ".mp3",
        ".m4a",
        ".wav",
        ".flac",
        ".mp4",
        ".mkv",
        ".webm",
        ".mov",
        ".avi",
        ".apk",
        ".msix",
        ".appx",
        ".appxbundle",
        ".cab",
        ".jar",
        ".torrent",
        ".tar",
        ".gz",
        ".bz2",
        ".xz",
        ".zst",
        ".img",
        ".vhd",
        ".vhdx",
        ".dmg",
        ".deb",
        ".rpm",
    ];
    let direct_by_extension = direct_extensions
        .iter()
        .any(|extension| path.ends_with(extension));
    let direct_request_hint = direct_by_extension
        || [
            "format=pdf",
            "format=doc",
            "format=docx",
            "format=xls",
            "format=xlsx",
            "format=ppt",
            "format=pptx",
            "download=1",
            "attachment=1",
        ]
        .iter()
        .any(|marker| query.contains(marker));
    let request_url = canonical_google_docs_export_url(&parsed).unwrap_or_else(|| parsed.clone());
    let mut http_status = None;
    let probe = if !media_host && !playlist {
        match remote_download_probe(&request_url) {
            Ok(value) => Some(value),
            Err(error) => {
                // Route known HTTP errors to the preparation window rather
                // than throwing in the first (main-window) classification.
                http_status = error
                    .strip_prefix("http_probe_status:")
                    .and_then(|value| value.parse().ok());
                // A rejected/failed speculative probe otherwise stays
                // queueable. The transfer validates the actual response.
                None
            }
        }
    } else {
        None
    };
    let normalized_url = probe
        .as_ref()
        .map(|value| value.final_url.clone())
        .unwrap_or_else(|| request_url.clone());
    let content_type = probe.as_ref().and_then(|value| value.content_type.clone());
    let content_length = probe.as_ref().and_then(|value| value.content_length);
    let content_type_is_html = content_type
        .as_deref()
        .map(response_classification::is_html_content_type_for_queue)
        .unwrap_or(false);
    let suggested_filename = probe
        .as_ref()
        .map(|value| {
            resolve_download_filename(
                &parsed,
                &value.final_url,
                None,
                value.content_disposition.as_deref(),
                value.content_type.as_deref(),
            )
        })
        .unwrap_or_else(|| filename_from_url(&parsed, None));
    let direct_by_probe = probe.is_some()
        && !content_type_is_html
        && (filename_extension(&suggested_filename).is_some() || content_type.is_some());
    let direct = !content_type_is_html && (direct_request_hint || direct_by_probe);
    let kind = if playlist {
        "playlist"
    } else if media_host {
        "media"
    } else if http_status.is_some() {
        "http_error"
    } else if content_type_is_html {
        "html_page"
    } else if direct {
        "direct_file"
    } else {
        "generic_url"
    };

    Ok(DownloadUrlInspection {
        normalized_url: normalized_url.to_string(),
        kind: kind.into(),
        host: normalized_url.host_str().unwrap_or(&host).to_string(),
        suggested_filename,
        content_type,
        content_length,
        http_status,
        requires_media_resolver: media_host || playlist,
    })
}
pub(crate) fn create_download_schedule(
    job_id: Option<i64>,
    action: String,
    run_at: String,
    repeat_daily: bool,
    state: State<'_, LocalState>,
) -> Result<DownloadScheduleSnapshot, String> {
    let action = validate_schedule_action(action.trim())?;
    let run_at = normalize_schedule_time(&run_at)?;
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    if let Some(job_id) = job_id {
        let exists = connection
            .query_row("SELECT 1 FROM jobs WHERE id=?1", params![job_id], |row| {
                row.get::<_, i64>(0)
            })
            .optional()
            .map_err(|error| error.to_string())?
            .is_some();
        if !exists {
            return Err("La descarga seleccionada ya no existe".into());
        }
        if action == "resume" && job_uses_legacy_removed_provider(&connection, job_id)? {
            return Err(legacy_removed_provider_error());
        }
    }
    connection
        .execute(
            "INSERT INTO download_schedules(job_id,action,run_at,repeat_daily,enabled,updated_at) VALUES(?1,?2,?3,?4,1,CURRENT_TIMESTAMP)",
            params![job_id, action, run_at, if repeat_daily { 1 } else { 0 }],
        )
        .map_err(|error| error.to_string())?;
    read_schedule(&connection, connection.last_insert_rowid())
}
pub(crate) fn list_download_schedules(
    state: State<'_, LocalState>,
) -> Result<Vec<DownloadScheduleSnapshot>, String> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let mut statement = connection
        .prepare(
            "SELECT id,job_id,action,run_at,repeat_daily,enabled,last_run_at FROM download_schedules WHERE enabled=1 ORDER BY datetime(run_at) ASC LIMIT 100",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok(DownloadScheduleSnapshot {
                id: row.get(0)?,
                job_id: row.get(1)?,
                action: row.get(2)?,
                run_at: row.get(3)?,
                repeat_daily: row.get::<_, i64>(4)? != 0,
                enabled: row.get::<_, i64>(5)? != 0,
                last_run_at: row.get(6)?,
            })
        })
        .map_err(|error| error.to_string())?;
    Ok(rows.flatten().collect())
}
pub(crate) fn delete_download_schedule(
    schedule_id: i64,
    state: State<'_, LocalState>,
) -> Result<(), String> {
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let affected = connection
        .execute(
            "DELETE FROM download_schedules WHERE id=?1",
            params![schedule_id],
        )
        .map_err(|error| error.to_string())?;
    if affected == 0 {
        return Err("La tarea programada ya no existe".into());
    }
    Ok(())
}

#[cfg(test)]
mod windows_video_handler_tests {
    use super::is_cdm_handler_path;
    use std::path::Path;

    #[test]
    fn cdm_association_does_not_launch_another_edition() {
        assert!(is_cdm_handler_path(
            Path::new("stable/CLEAR-DOWNLOAD-MANAGER.EXE"),
            Some(Path::new("test/clear-download-manager.exe")),
        ));
        assert!(!is_cdm_handler_path(Path::new("apps/vlc.exe"), None));
        assert!(!is_cdm_handler_path(
            Path::new("not-clear-download-manager.exe"),
            None
        ));
    }

    /// Real Shlwapi association lookup on a disposable Windows runner only.
    /// Creates no UserChoice entry and never edits real media extensions.
    #[cfg(windows)]
    #[test]
    #[ignore = "opt-in: creates and removes unique synthetic associations under HKCU"]
    fn synthetic_windows_default_associations() {
        use std::{path::PathBuf, process::Command};

        struct TestAssociation {
            reg: PathBuf,
            keys: [String; 2],
        }
        impl Drop for TestAssociation {
            fn drop(&mut self) {
                for key in &self.keys {
                    let _ = Command::new(&self.reg).args(["delete", key, "/f"]).output();
                }
            }
        }

        let system = PathBuf::from(std::env::var_os("SystemRoot").expect("Windows SystemRoot"))
            .join("System32");
        let other_exe = system.join("notepad.exe");
        let cdm_exe = std::env::current_exe().expect("current test executable");
        for (handler, is_cdm) in [(other_exe, false), (cdm_exe, true)] {
            assert!(handler.is_file(), "handler fixture missing: {handler:?}");
            let unique = tempfile::Builder::new()
                .prefix("CdmAssociationTest")
                .tempdir()
                .expect("unique fixture");
            let token = unique.path().file_name().unwrap().to_str().unwrap();
            let extension = token.to_ascii_lowercase();
            let prog_id = format!("{token}.File");
            let registry = TestAssociation {
                reg: system.join("reg.exe"),
                keys: [
                    format!(r"HKCU\Software\Classes\.{extension}"),
                    format!(r"HKCU\Software\Classes\{prog_id}"),
                ],
            };
            for (key, value) in [
                (
                    format!(r"{}\shell\open\command", registry.keys[1]),
                    format!(r#""{}" "%1""#, handler.display()),
                ),
                (registry.keys[0].clone(), prog_id),
            ] {
                let result = Command::new(&registry.reg)
                    .args(["add", &key, "/ve", "/d", &value, "/f"])
                    .output()
                    .expect("register unique synthetic association");
                assert!(
                    result.status.success(),
                    "{}",
                    String::from_utf8_lossy(&result.stderr)
                );
            }
            let actual = super::windows_default_handler(&extension)
                .expect("Shlwapi resolves synthetic association");
            assert_eq!(
                actual.canonicalize().unwrap(),
                handler.canonicalize().unwrap()
            );
            assert_eq!(super::windows_video_handler_is_cdm(&extension), is_cdm);
        }
    }

    #[test]
    fn cdm_association_recognizes_the_running_executable_at_a_renamed_path() {
        let file = tempfile::NamedTempFile::new().expect("test executable path");
        assert!(is_cdm_handler_path(file.path(), Some(file.path())));
    }
}
