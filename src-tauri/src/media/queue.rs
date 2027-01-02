use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct MediaQueueReceipt {
    pub(crate) job_id: i64,
    pub(crate) title: String,
    pub(crate) sequential: bool,
}
use rusqlite::params;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use super::{
    normalize_tiktok_source_value, run_media_worker_with_options, safe_format_selector,
    safe_remote_thumbnail_url, saved_media_session_for_db, validate_media_session_options,
    validate_media_url, validate_netscape_cookie_file, MediaSessionOptions,
};
use crate::LocalState;

#[allow(clippy::too_many_arguments)]
pub(crate) fn queue_media_download(
    url: String,
    title: String,
    thumbnail: Option<String>,
    format_selector: String,
    output_mode: String,
    expected_duration_seconds: Option<f64>,
    destination_root: Option<PathBuf>,
    state: State<'_, LocalState>,
) -> Result<MediaQueueReceipt, String> {
    queue_media_download_with_filename(
        url,
        title,
        thumbnail,
        format_selector,
        output_mode,
        expected_duration_seconds,
        None,
        destination_root,
        saved_media_session_for_db(&state.db_path),
        None,
        state,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn queue_media_download_named(
    url: String,
    title: String,
    thumbnail: Option<String>,
    format_selector: String,
    output_mode: String,
    expected_duration_seconds: Option<f64>,
    filename: Option<String>,
    destination_root: Option<PathBuf>,
    state: State<'_, LocalState>,
) -> Result<MediaQueueReceipt, String> {
    queue_media_download_with_filename(
        url,
        title,
        thumbnail,
        format_selector,
        output_mode,
        expected_duration_seconds,
        filename,
        destination_root,
        saved_media_session_for_db(&state.db_path),
        None,
        state,
    )
}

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
    destination_root: Option<PathBuf>,
    state: State<'_, LocalState>,
) -> Result<MediaQueueReceipt, String> {
    let session = validate_media_session_options(use_brave_cookies, cookies_path)?;
    queue_media_download_with_filename(
        url,
        title,
        thumbnail,
        format_selector,
        output_mode,
        expected_duration_seconds,
        filename,
        destination_root,
        session,
        None,
        state,
    )
}

#[cfg(feature = "qa-media-performance")]
#[allow(clippy::too_many_arguments)]
pub(super) fn queue_verified_exact_download(
    url: String,
    title: String,
    thumbnail: Option<String>,
    expected_duration_seconds: Option<f64>,
    filename: Option<String>,
    destination_root: Option<PathBuf>,
    proof: super::exact_choice::DurableChoice,
    state: State<'_, LocalState>,
) -> Result<MediaQueueReceipt, String> {
    if !super::qa_exact_choices_active() || !state.component_manager.has_folder_session() {
        return Err(
            "La confirmación anticipada sólo está disponible en la edición de prueba".into(),
        );
    }
    let selector = proof
        .choice
        .selector()
        .ok_or_else(|| "Selección exacta inválida".to_string())?;
    let output_mode = proof.choice.mode.clone();
    queue_media_download_with_filename(
        url,
        title,
        thumbnail,
        selector,
        output_mode,
        expected_duration_seconds,
        filename,
        destination_root,
        MediaSessionOptions::default(),
        Some(proof),
        state,
    )
}

pub(crate) fn choose_media_cookies_file(app: AppHandle) -> Result<Option<String>, String> {
    let selected = app
        .dialog()
        .file()
        .set_title("Elegir archivo Netscape de cookies")
        .add_filter("Cookies Netscape", &["txt"])
        .blocking_pick_file();
    let Some(selected) = selected else {
        return Ok(None);
    };
    let path = selected
        .into_path()
        .map_err(|error| format!("El archivo seleccionado no es válido: {error}"))?;
    Ok(Some(
        validate_netscape_cookie_file(&path)?
            .to_string_lossy()
            .to_string(),
    ))
}

#[allow(clippy::too_many_arguments)]
fn queue_media_download_with_filename(
    url: String,
    title: String,
    thumbnail: Option<String>,
    format_selector: String,
    output_mode: String,
    expected_duration_seconds: Option<f64>,
    filename: Option<String>,
    destination_root: Option<PathBuf>,
    session: MediaSessionOptions,
    exact_choice: Option<super::exact_choice::DurableChoice>,
    state: State<'_, LocalState>,
) -> Result<MediaQueueReceipt, String> {
    let runtime = state
        .media_runtime()
        .ok_or_else(crate::components::media_tools_required_error)?;
    let source_url = normalize_tiktok_source_value(&validate_media_url(&url)?);
    let selector = safe_format_selector(&format_selector)?;
    #[cfg(feature = "qa-media-exact-desktop-test")]
    if exact_choice.is_some() {
        crate::qa_exact_desktop::record_submit_stage(
            &url,
            crate::qa_exact_desktop::SubmitStage::QueueValidated,
        );
    }
    let allowed_modes = [
        "video_mp4",
        "video_webm",
        "video_mkv",
        "audio_opus",
        "audio_mp3",
        "audio_m4a",
        "audio_flac",
        "audio_flac_hires",
        "audio_flac_max",
        "audio_best",
        "source",
    ];
    if !allowed_modes.contains(&output_mode.as_str()) {
        return Err("El modo de salida no es válido".into());
    }
    let title: String = if title.trim().is_empty() {
        "Descarga multimedia".into()
    } else {
        title.trim().chars().take(200).collect()
    };
    let thumbnail = thumbnail
        .as_deref()
        .map(safe_remote_thumbnail_url)
        .unwrap_or_default();
    let requested_filename = filename
        .as_deref()
        .map(crate::downloads::sanitize_filename)
        .filter(|value| !value.is_empty())
        .unwrap_or_default();
    let custom_filename_supplied = !requested_filename.is_empty();
    let display_title = if !custom_filename_supplied {
        title.clone()
    } else {
        Path::new(&requested_filename)
            .file_stem()
            .and_then(|value| value.to_str())
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(requested_filename.as_str())
            .trim()
            .chars()
            .take(200)
            .collect()
    };
    let connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let behavior = crate::downloads::read_download_behavior_settings(&connection);
    let has_explicit_job_root = destination_root.is_some();
    let downloads_root = match destination_root {
        Some(path) => path,
        None => super::current_downloads_dir(&state)?,
    };
    let destination_dir = (!has_explicit_job_root)
        .then(|| {
            crate::downloads::read_media_directory(
                &connection,
                crate::downloads::media_directory_setting(&output_mode),
            )
        })
        .flatten()
        .unwrap_or_else(|| {
            crate::downloads::categorized_download_dir(
                &downloads_root,
                crate::downloads::category_folder_for_media_mode(&output_mode),
                behavior.create_category_folders,
            )
        });
    let exact_record = exact_choice
        .as_ref()
        .map(super::exact_choice_durable::encode_exact_job)
        .transpose()?;
    #[cfg(feature = "qa-media-exact-desktop-test")]
    if exact_choice.is_some() {
        crate::qa_exact_desktop::record_submit_stage(
            &url,
            crate::qa_exact_desktop::SubmitStage::DurableProofEncoded,
        );
    }
    let job_id = insert_media_job_rows(
        &connection,
        &display_title,
        &source_url,
        &thumbnail,
        &selector,
        &output_mode,
        &destination_dir,
        requested_filename,
        custom_filename_supplied || behavior.use_original_file_names,
        expected_duration_seconds,
        exact_record.as_deref(),
    )?;
    drop(connection);
    #[cfg(feature = "qa-media-exact-desktop-test")]
    if exact_choice.is_some() {
        crate::qa_exact_desktop::record_submit_stage(
            &url,
            crate::qa_exact_desktop::SubmitStage::RowsInserted,
        );
    }
    run_media_worker_with_options(
        state.db_path.clone(),
        runtime,
        state.active_media_pids.clone(),
        state.external_processes.clone(),
        job_id,
        session,
    );
    Ok(MediaQueueReceipt {
        job_id,
        title,
        sequential: false,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn insert_media_job_rows(
    connection: &rusqlite::Connection,
    display_title: &str,
    source_url: &str,
    thumbnail: &str,
    selector: &str,
    output_mode: &str,
    destination_dir: &Path,
    requested_filename: String,
    preserve_filename: bool,
    expected_duration_seconds: Option<f64>,
    exact_record: Option<&str>,
) -> Result<i64, String> {
    let transaction = connection
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    transaction.execute(
        "INSERT INTO jobs(title,detail,progress,status,updated_at) VALUES(?1,'En cola multimedia',0,'queued',CURRENT_TIMESTAMP)",
        params![display_title]).map_err(|error|error.to_string())?;
    let job_id = transaction.last_insert_rowid();
    let requested_filename = if preserve_filename {
        requested_filename
    } else {
        format!("descarga-{job_id}")
    };
    transaction.execute(
        "INSERT INTO media_jobs(job_id,source_url,download_url,thumbnail,format_selector,output_mode,destination_dir,requested_filename,expected_duration_seconds,resolution_state,exact_choice) VALUES(?1,?2,?2,?3,?4,?5,?6,?7,?8,'download_queued',?9)",
        params![job_id,source_url,thumbnail,selector,output_mode,destination_dir.to_string_lossy().to_string(),
            requested_filename,expected_duration_seconds,exact_record]).map_err(|error|error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(job_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_media_metadata_insert_rolls_back_entire_job() {
        let connection = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&connection).unwrap();
        connection.execute_batch("CREATE TRIGGER fail_media_fixture BEFORE INSERT ON media_jobs BEGIN SELECT RAISE(ABORT,'fixture failure'); END;").unwrap();
        let result = insert_media_job_rows(
            &connection,
            "fixture",
            "https://example.com/media",
            "",
            "best",
            "video_mp4",
            Path::new("fixture"),
            String::new(),
            true,
            None,
            Some("fixture-record"),
        );
        assert!(result.is_err());
        let jobs: i64 = connection
            .query_row("SELECT COUNT(*) FROM jobs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(jobs, 0);
        connection
            .execute_batch("DROP TRIGGER fail_media_fixture;")
            .unwrap();
        let job = insert_media_job_rows(
            &connection,
            "fixture",
            "https://example.com/media",
            "",
            "best",
            "video_mp4",
            Path::new("fixture"),
            String::new(),
            true,
            None,
            Some("fixture-record"),
        )
        .unwrap();
        let stored: Option<String> = connection
            .query_row(
                "SELECT exact_choice FROM media_jobs WHERE job_id=?1",
                [job],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored.as_deref(), Some("fixture-record"));
    }
}
