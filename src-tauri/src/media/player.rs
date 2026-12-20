use rusqlite::{params, OptionalExtension};
use serde_json::Value;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "linux"))]
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl};
use url::Url;

#[cfg(target_os = "linux")]
use super::linux_local_playback::{self, PlayerScope};
#[cfg(not(target_os = "linux"))]
use crate::{
    background_command, command_output_with_timeout, first_string, MediaRuntimePaths,
    PlayerStreamTechnicalSnapshot, PlayerTechnicalSnapshot,
};
use crate::{
    begin_window_operation, build_media_player_window, ensure_public_network_resolution,
    invalidate_window_operation, validate_media_url, LocalState, PlayerMediaSnapshot,
    PlayerPlaylistQueueItem, PlayerPlaylistQueueSnapshot,
};

pub(crate) fn output_mode_conversion_state(output_mode: &str) -> Option<bool> {
    match output_mode {
        "audio_mp3" | "audio_m4a" | "audio_opus" | "audio_flac" => Some(true),
        "audio_best" | "source" => Some(false),
        _ => None,
    }
}

fn player_media_kind(output_mode: &str, path: &Path) -> String {
    if output_mode.starts_with("audio_") {
        return "audio".into();
    }
    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        extension.as_str(),
        "mp3" | "m4a" | "aac" | "opus" | "ogg" | "oga" | "flac" | "wav" | "wma"
    ) {
        "audio".into()
    } else {
        "video".into()
    }
}

pub(crate) fn player_number(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(|entry| {
            entry
                .as_f64()
                .or_else(|| entry.as_str()?.parse::<f64>().ok())
        })
        .filter(|entry| entry.is_finite() && *entry > 0.0)
}

pub(crate) fn player_u32(value: Option<&Value>) -> Option<u32> {
    let entry = player_number(value)?;
    (entry <= u32::MAX as f64).then_some(entry.round() as u32)
}

#[cfg(not(target_os = "linux"))]
fn player_stream_technical(value: &Value) -> PlayerStreamTechnicalSnapshot {
    PlayerStreamTechnicalSnapshot {
        codec: first_string(value, &["codec_name", "codec_long_name"]),
        bitrate_kbps: player_number(value.get("bit_rate")).map(|value| value / 1000.0),
        sample_rate_hz: player_u32(value.get("sample_rate")),
        channels: player_u32(value.get("channels")),
    }
}

#[cfg(not(target_os = "linux"))]
fn probe_player_technical(
    runtime: &MediaRuntimePaths,
    path: &Path,
) -> Option<PlayerTechnicalSnapshot> {
    let ffprobe = runtime.ffmpeg_dir.join(if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    });
    let mut command = background_command(ffprobe);
    command
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=format_name,bit_rate,duration:stream=codec_type,codec_name,codec_long_name,bit_rate,sample_rate,channels",
            "-of",
            "json",
        ])
        .arg(path);
    // Technical metadata is optional. Bound ffprobe so a damaged or
    // unusually large file can never hold the local player in loading.
    let output = command_output_with_timeout(
        &mut command,
        Duration::from_millis(750),
        "ffprobe del reproductor local",
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let value: Value = serde_json::from_slice(&output.stdout).ok()?;
    let format = value.get("format").and_then(Value::as_object);
    let mut snapshot = PlayerTechnicalSnapshot {
        container: format
            .and_then(|entry| entry.get("format_name"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .split(',')
            .next()
            .unwrap_or_default()
            .to_string(),
        bitrate_kbps: format
            .and_then(|entry| player_number(entry.get("bit_rate")))
            .map(|value| value / 1000.0),
        duration_seconds: format.and_then(|entry| player_number(entry.get("duration"))),
        audio: None,
        video: None,
    };
    if let Some(streams) = value.get("streams").and_then(Value::as_array) {
        for stream in streams {
            match stream.get("codec_type").and_then(Value::as_str) {
                Some("audio") if snapshot.audio.is_none() => {
                    snapshot.audio = Some(player_stream_technical(stream));
                }
                Some("video") if snapshot.video.is_none() => {
                    snapshot.video = Some(player_stream_technical(stream));
                }
                _ => {}
            }
        }
    }
    Some(snapshot)
}

pub(crate) fn online_player_query(validated: &str) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    serializer.append_pair("preview", validated);
    serializer.finish()
}

pub(crate) async fn player_media_snapshot(
    job_id: i64,
    _app: AppHandle,
    state: State<'_, LocalState>,
) -> Result<PlayerMediaSnapshot, String> {
    #[cfg(target_os = "linux")]
    let local_request = linux_local_playback::begin_request(job_id)?;
    #[cfg(target_os = "linux")]
    let batch_id = local_request.batch_id;
    #[cfg(not(target_os = "linux"))]
    let batch_id = Option::<i64>::None;
    let row = {
        let connection = state
            .connection
            .lock()
            .map_err(|_| "No se pudo bloquear la base local".to_string())?;
        connection
            .query_row(
                "SELECT j.title,j.status,j.detail,j.progress,
                    COALESCE(NULLIF(mj.output_path,''),NULLIF(pi.output_path,''),''),
                    COALESCE(NULLIF(pi.thumbnail,''),NULLIF(mj.thumbnail,''),''),
                    mj.output_mode,mj.destination_dir
             FROM jobs j
             JOIN media_jobs mj ON mj.job_id=j.id
             LEFT JOIN playlist_items pi ON pi.job_id=j.id
             WHERE j.id=?1 AND (?2 IS NULL OR (pi.batch_id=?2 AND pi.status='completed'))",
                params![job_id, batch_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, f64>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "La tarea seleccionada no es una descarga multimedia".to_string())?
    };

    let (title, status, detail, progress, stored_path, thumbnail, output_mode, destination_dir) =
        row;
    let candidate = PathBuf::from(&stored_path);
    #[cfg(target_os = "linux")]
    let (playable_path, local_url) = if status == "completed" {
        // The native lease owns the confined descriptor. Never resolve this
        // path again in the HTTP listener or expose it through the asset scope.
        match local_request.publish(&candidate, Path::new(&destination_dir)) {
            Ok(url) => (Some(candidate.clone()), Some(url)),
            Err(_) => (None, None),
        }
    } else {
        (None, None)
    };
    #[cfg(not(target_os = "linux"))]
    let playable_path = if status == "completed" && candidate.is_file() {
        let canonical_path = candidate.canonicalize().ok();
        let canonical_destination = PathBuf::from(destination_dir).canonicalize().ok();
        match (canonical_path, canonical_destination) {
            (Some(path), Some(destination)) => {
                path.starts_with(destination.as_path()).then_some(path)
            }
            _ => None,
        }
    } else {
        None
    };
    let playable = playable_path.is_some();
    let kind_path = playable_path.as_deref().unwrap_or(candidate.as_path());
    let kind = player_media_kind(&output_mode, kind_path);
    let state_title = match status.as_str() {
        "completed" if playable => "Listo para reproducir",
        "completed" => "Archivo local no disponible",
        "running" => "Descarga todavía en curso",
        "paused" => "Descarga en pausa",
        "failed" => "La descarga terminó con error",
        "cancelled" => "La descarga fue cancelada",
        _ => "Preparando descarga multimedia",
    }
    .to_string();
    let message = if playable {
        "Se reproducirá el archivo local final validado por Clear Download Manager.".to_string()
    } else if status == "completed" {
        "El registro está completado, pero el archivo final ya no existe dentro de su carpeta de descarga.".to_string()
    } else {
        "Clear Download Manager no reproduce archivos .part, fragmentos incompletos ni vídeo y audio separados. El reproductor se habilitará cuando exista un archivo final seguro.".to_string()
    };
    #[cfg(not(target_os = "linux"))]
    if let Some(path) = playable_path.as_deref() {
        _app.asset_protocol_scope()
            .allow_file(path)
            .map_err(|error| {
                format!("No se pudo autorizar el archivo local para el reproductor: {error}")
            })?;
    }
    // ffprobe can take noticeable time on a large, fragmented, or partially
    // indexed file. This command is async so the Tauri/WebView UI thread is
    // never blocked while collecting optional technical metadata.
    #[cfg(not(target_os = "linux"))]
    let technical = match (state.media_runtime(), playable_path.clone()) {
        (Some(runtime), Some(path)) => {
            tauri::async_runtime::spawn_blocking(move || probe_player_technical(&runtime, &path))
                .await
                .ok()
                .flatten()
        }
        _ => None,
    };
    // The local stream is opened by descriptor on Linux. Do not send its
    // mutable path to a separate ffprobe subprocess.
    #[cfg(target_os = "linux")]
    let technical = None;
    let converted = output_mode_conversion_state(&output_mode);

    Ok(PlayerMediaSnapshot {
        job_id,
        title,
        status,
        detail,
        progress,
        thumbnail,
        output_mode,
        kind,
        playable,
        local_path: playable_path
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_default(),
        #[cfg(target_os = "linux")]
        local_url,
        state_title,
        message,
        converted,
        technical,
    })
}
pub(crate) fn player_playlist_queue_snapshot(
    batch_id: i64,
    state: State<'_, LocalState>,
) -> Result<PlayerPlaylistQueueSnapshot, String> {
    if batch_id <= 0 {
        return Err("La playlist seleccionada no es válida".into());
    }
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let title = connection
        .query_row(
            "SELECT title FROM playlist_batches WHERE id=?1",
            params![batch_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "La playlist ya no existe".to_string())?;
    let mut statement = connection
        .prepare(
            "SELECT pi.job_id,pi.position,COALESCE(pi.title,''),COALESCE(pi.creator,''),COALESCE(pi.thumbnail,''), \
                    COALESCE(pi.status,''),COALESCE(pi.output_path,mj.output_path,'') \
             FROM playlist_items pi \
             LEFT JOIN media_jobs mj ON mj.job_id=pi.job_id \
             WHERE pi.batch_id=?1 \
             ORDER BY pi.position",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![batch_id], |row| {
            let status = row.get::<_, String>(5)?;
            let output_path = row.get::<_, String>(6)?;
            let playable = status == "completed"
                && !output_path.is_empty()
                && Path::new(&output_path).is_file();
            Ok(PlayerPlaylistQueueItem {
                job_id: row.get(0)?,
                position: row.get(1)?,
                title: row.get(2)?,
                creator: row.get(3)?,
                thumbnail: row.get(4)?,
                status,
                playable,
            })
        })
        .map_err(|error| error.to_string())?;
    let items = rows
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(PlayerPlaylistQueueSnapshot {
        batch_id,
        title,
        items,
    })
}
pub(crate) async fn open_online_media_player(url: String, app: AppHandle) -> Result<(), String> {
    let (validated, parsed) = tauri::async_runtime::spawn_blocking(move || {
        let validated = validate_media_url(&url)?;
        let parsed = Url::parse(&validated).map_err(|_| "El enlace multimedia no es válido")?;
        ensure_public_network_resolution(&parsed)?;
        Ok::<_, String>((validated, parsed))
    })
    .await
    .map_err(|error| format!("No se pudo preparar el reproductor: {error}"))??;
    if parsed
        .query_pairs()
        .any(|(key, value)| key == "cdm_preview" && value == "embedded")
    {
        // The preparation window owns the official YouTube IFrame preview.
        return Ok(());
    }

    // Every new player route owns a fresh generation. A close keeps a
    // cancelled tombstone, so a late snapshot from the previous route cannot
    // start work again; the next explicit open replaces it here.
    #[cfg(target_os = "linux")]
    linux_local_playback::set_scope(None);
    let operations = app.state::<LocalState>().preparation_operations.clone();
    begin_window_operation(&operations, "player");

    // Online playback always starts in the internal CDM player. The UI
    // may offer an explicit external action only after the provider explains
    // that embedding is unavailable.
    let query = online_player_query(&validated);

    if app.get_webview_window("player").is_some() {
        let route = serde_json::to_string(&format!("./index.html?{query}"))
            .map_err(|error| error.to_string())?;
        let app_for_ui = app.clone();
        return crate::subwindows::run_on_main_thread(app, move || {
            let window = app_for_ui
                .get_webview_window("player")
                .ok_or_else(|| "La ventana del reproductor ya no esta disponible".to_string())?;
            window.unminimize().map_err(|error| error.to_string())?;
            window.show().map_err(|error| error.to_string())?;
            window.set_focus().map_err(|error| error.to_string())?;
            window
                .eval(format!("window.location.replace({route});"))
                .map_err(|error| error.to_string())
        })
        .await;
    }

    let player_url = WebviewUrl::App(format!("app-ui/player/index.html?{query}").into());
    build_media_player_window(app, player_url).await
}
pub(crate) async fn player_resize_for_media(
    width: f64,
    height: f64,
    kind: String,
    details_open: bool,
    app: AppHandle,
) -> Result<(), String> {
    let (target_width, target_height) = if kind.trim() == "audio" {
        // Audio keeps the same visual footprint as the video player; the
        // artwork occupies the media stage while the transport stays below.
        (1360.0, if details_open { 860.0 } else { 765.0 })
    } else {
        let safe_width = if width.is_finite() && width > 0.0 {
            width
        } else {
            854.0
        };
        let safe_height = if height.is_finite() && height > 0.0 {
            height
        } else {
            480.0
        };
        // Preserve square/vertical media so the WebView can letterbox it
        // instead of sizing the native window as if every source were 16:9.
        let aspect = (safe_width / safe_height).clamp(0.35, 2.4);
        let mut media_width = safe_width.clamp(1360.0, 1600.0);
        let mut media_height = media_width / aspect;
        if media_height > 920.0 {
            media_height = 920.0;
            media_width = media_height * aspect;
        }
        (media_width, media_height)
    };

    crate::subwindows::run_on_main_thread(app.clone(), move || {
        let window = app
            .get_webview_window("player")
            .ok_or_else(|| "La ventana del reproductor no esta disponible".to_string())?;
        if window.is_maximized().map_err(|error| error.to_string())?
            || window.is_fullscreen().map_err(|error| error.to_string())?
        {
            return Ok(());
        }
        let monitor = window
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| window.primary_monitor().ok().flatten());
        let Some(monitor) = monitor else {
            // Keep the usable window that is already open if the compositor
            // cannot tell us how much room is available.
            return Ok(());
        };
        let scale = monitor.scale_factor().max(1.0);
        let work = monitor.work_area();
        let frame = window
            .outer_size()
            .ok()
            .zip(window.inner_size().ok())
            .map(|(outer, inner)| {
                (
                    f64::from(outer.width.saturating_sub(inner.width)),
                    f64::from(outer.height.saturating_sub(inner.height)),
                )
            })
            .unwrap_or((16.0 * scale, 16.0 * scale));
        let room = (
            ((f64::from(work.size.width) - frame.0) / scale)
                .floor()
                .max(1.0),
            ((f64::from(work.size.height) - frame.1) / scale)
                .floor()
                .max(1.0),
        );
        let (width, height) = crate::windows::work_area::fit_size(
            (target_width, target_height),
            room,
            (880.0, 520.0),
        );
        window
            .set_min_size(Some(tauri::LogicalSize::new(
                880.0_f64.min(room.0),
                520.0_f64.min(room.1),
            )))
            .map_err(|error| error.to_string())?;
        let size = tauri::LogicalSize::new(width.floor(), height.floor());
        let physical: tauri::PhysicalSize<u32> = size.to_physical(scale);
        let position = window.outer_position().ok();
        window.set_size(size).map_err(|error| error.to_string())?;
        if let Some(position) = position {
            let (x, y) = (
                crate::windows::work_area::clamp_axis(
                    f64::from(position.x),
                    f64::from(work.position.x),
                    f64::from(work.size.width),
                    f64::from(physical.width) + frame.0,
                ) as i32,
                crate::windows::work_area::clamp_axis(
                    f64::from(position.y),
                    f64::from(work.position.y),
                    f64::from(work.size.height),
                    f64::from(physical.height) + frame.1,
                ) as i32,
            );
            if x != position.x || y != position.y {
                // Some compositors (e.g. Wayland) own placement themselves.
                let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
            }
        }
        Ok(())
    })
    .await
}
pub(crate) async fn open_media_player(job_id: i64, app: AppHandle) -> Result<(), String> {
    if job_id <= 0 {
        return Err("La descarga multimedia seleccionada no es válida".into());
    }
    #[cfg(target_os = "linux")]
    linux_local_playback::set_scope(Some(PlayerScope::Job(job_id)));
    if app.get_webview_window("player").is_some() {
        return crate::subwindows::run_on_main_thread(app.clone(), move || {
            let window = app
                .get_webview_window("player")
                .ok_or_else(|| "La ventana del reproductor ya no esta disponible".to_string())?;
            window.unminimize().map_err(|error| error.to_string())?;
            window.show().map_err(|error| error.to_string())?;
            window.set_focus().map_err(|error| error.to_string())?;
            window
                .eval(format!("window.cdmPlayerLoadJob?.({job_id});"))
                .map_err(|error| error.to_string())
        })
        .await;
    }
    let url = WebviewUrl::App(format!("app-ui/player/index.html?job={job_id}").into());
    build_media_player_window(app, url).await
}
pub(crate) async fn open_playlist_media_player(
    batch_id: i64,
    app: AppHandle,
) -> Result<(), String> {
    if batch_id <= 0 {
        return Err("La playlist seleccionada no es válida".into());
    }
    #[cfg(target_os = "linux")]
    linux_local_playback::set_scope(Some(PlayerScope::Playlist(batch_id)));
    if app.get_webview_window("player").is_some() {
        return crate::subwindows::run_on_main_thread(app.clone(), move || {
            let window = app
                .get_webview_window("player")
                .ok_or_else(|| "La ventana del reproductor ya no esta disponible".to_string())?;
            window.unminimize().map_err(|error| error.to_string())?;
            window.show().map_err(|error| error.to_string())?;
            window.set_focus().map_err(|error| error.to_string())?;
            window
                .eval(format!("window.cdmPlayerLoadPlaylist?.({batch_id});"))
                .map_err(|error| error.to_string())
        })
        .await;
    }
    let url = WebviewUrl::App(format!("app-ui/player/index.html?playlist={batch_id}").into());
    build_media_player_window(app, url).await
}

pub(crate) async fn player_start_dragging(app: AppHandle) -> Result<(), String> {
    crate::subwindows::run_on_main_thread(app.clone(), move || {
        let window = app
            .get_webview_window("player")
            .ok_or_else(|| "La ventana del reproductor no está disponible".to_string())?;
        window.start_dragging().map_err(|error| error.to_string())
    })
    .await
}
pub(crate) async fn player_window_action(action: String, app: AppHandle) -> Result<(), String> {
    if action.trim() == "close" {
        #[cfg(target_os = "linux")]
        linux_local_playback::set_scope(None);
        invalidate_window_operation(&app.state::<LocalState>().preparation_operations, "player");
    }
    crate::subwindows::run_on_main_thread(app.clone(), move || {
        let window = app
            .get_webview_window("player")
            .ok_or_else(|| "La ventana del reproductor no está disponible".to_string())?;
        match action.trim() {
            "minimize" => window.minimize(),
            "maximize" => {
                if window.is_maximized().map_err(|error| error.to_string())? {
                    window.unmaximize()
                } else {
                    window.maximize()
                }
            }
            "fullscreen" => {
                let entering = !window.is_fullscreen().map_err(|error| error.to_string())?;
                window
                    .set_fullscreen(entering)
                    .map_err(|error| error.to_string())?;
                let _ = app.emit("player-fullscreen-changed", entering);
                if entering {
                    // set_fullscreen owns the monitor bounds on Windows.
                    // Reapplying the physical monitor size afterwards can
                    // restore a work-area-sized client rectangle, leaving a
                    // taskbar-height black strip and cropping non-16:9 media.
                    window.set_focus()
                } else {
                    window.set_focus()
                }
            }
            "close" => window.close(),
            _ => return Err("La acción de ventana no es válida".into()),
        }
        .map_err(|error| error.to_string())
    })
    .await
}
