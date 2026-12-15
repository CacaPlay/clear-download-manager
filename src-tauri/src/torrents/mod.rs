#![allow(clippy::invisible_characters)]

mod adoption;
mod engine;
mod engine_protocol;
mod file_priority;
mod files;
mod manifest;
mod swarm;
pub(crate) use swarm::torrent_wait_stage;

pub(crate) use file_priority::{save as save_file_priority, FilePriority};
pub(crate) use files::{
    change_paused_selection_for_engine, inspect_torrent_files_with_engine, RequestedTorrentFiles,
    TorrentFilesPreview, MAX_METADATA_BYTES,
};
pub(crate) use manifest::{manifest_input_for_engine, TorrentManifestDetails};

use super::*;
use crate::progress::adapter::{
    shadow_begin_aria2, shadow_mark_aria2_cancelled, shadow_mark_aria2_cancelling,
    shadow_mark_aria2_completed, shadow_mark_aria2_failed, shadow_mark_aria2_finalizing,
    shadow_mark_aria2_paused, shadow_observe_aria2,
};
use crate::progress::aria2::{Aria2ProgressInput, Aria2V1Observation};
pub(crate) use swarm::{
    save_transfer_limits, transfer_details, TorrentTransferDetails, TorrentTransferLimits,
    SEEDING_DETAIL,
};

pub(crate) fn supports_file_priorities(engine: Option<&Path>) -> bool {
    engine.is_some_and(engine::is_libtorrent)
}

pub(crate) fn valid_btih_hash(value: &str) -> bool {
    (value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        || (value.len() == 32
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'2'..=b'7')))
}

pub(crate) fn valid_btmh_hash(value: &str) -> bool {
    value.len() == 68
        && value[..4].eq_ignore_ascii_case("1220")
        && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) fn valid_magnet_exact_topic(value: &str) -> bool {
    let lowercase = value.to_ascii_lowercase();
    if let Some(hash) = lowercase.strip_prefix("urn:btih:") {
        return valid_btih_hash(hash);
    }
    if let Some(hash) = lowercase.strip_prefix("urn:btmh:") {
        return valid_btmh_hash(hash);
    }
    false
}

pub(crate) fn magnet_auxiliary_url_is_safe(value: &str, allow_udp: bool) -> bool {
    let Ok(parsed) = Url::parse(value) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    match parsed.scheme() {
        "http" | "https" => url_has_public_http_target(&parsed),
        "udp" if allow_udp => parsed.host_str().is_some_and(host_is_public),
        _ => false,
    }
}

pub(crate) fn normalize_torrent_source(source: &str) -> Result<(String, String, String), String> {
    let source = source.trim();
    if source.is_empty() || source.len() > 8_192 || source.chars().any(char::is_control) {
        return Err("El origen torrent no es válido".into());
    }
    if source.to_ascii_lowercase().starts_with("magnet:") {
        let parsed = Url::parse(source).map_err(|_| "El enlace magnet no es válido".to_string())?;
        if !parsed.scheme().eq_ignore_ascii_case("magnet") {
            return Err("El enlace magnet no es válido".into());
        }
        let mut has_hash = false;
        let mut display_name = String::new();
        for (key, value) in parsed.query_pairs() {
            if key.eq_ignore_ascii_case("xt") && valid_magnet_exact_topic(&value) {
                has_hash = true;
            }
            if key.eq_ignore_ascii_case("dn") && display_name.is_empty() {
                display_name = value.chars().take(160).collect();
            }
            if matches!(key.to_ascii_lowercase().as_str(), "ws" | "as" | "xs")
                && !magnet_auxiliary_url_is_safe(&value, false)
            {
                return Err("El magnet contiene una fuente web local o no segura".into());
            }
            if key.eq_ignore_ascii_case("tr") && !magnet_auxiliary_url_is_safe(&value, true) {
                return Err("El magnet contiene un tracker local o no seguro".into());
            }
        }
        if !has_hash {
            return Err("El magnet no contiene un hash BTIH o BTMH válido".into());
        }
        let display_name = if display_name.trim().is_empty() {
            "Torrent magnet".to_string()
        } else {
            sanitize_filename(&display_name)
        };
        return Ok((parsed.to_string(), "magnet".into(), display_name));
    }

    let path = PathBuf::from(source);
    if !path.is_absolute() {
        return Err("El archivo .torrent debe usar una ruta absoluta".into());
    }
    let canonical = path
        .canonicalize()
        .map_err(|_| "No se pudo abrir el archivo .torrent".to_string())?;
    let has_torrent_extension = canonical
        .extension()
        .and_then(|value| value.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("torrent"))
        .unwrap_or(false);
    if !has_torrent_extension {
        return Err("Selecciona un archivo con extensión .torrent".into());
    }
    let metadata = canonical
        .metadata()
        .map_err(|error| format!("No se pudo leer el archivo .torrent: {error}"))?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > 32 * 1024 * 1024 {
        return Err("El archivo .torrent está vacío o excede 32 MB".into());
    }
    let label = canonical
        .file_stem()
        .and_then(|value| value.to_str())
        .map(sanitize_filename)
        .unwrap_or_else(|| "Torrent".into());
    Ok((
        canonical.to_string_lossy().to_string(),
        "file".into(),
        label,
    ))
}

#[derive(Debug, PartialEq)]
pub(crate) struct Aria2ProgressUpdate {
    pub(crate) downloaded_bytes: u64,
    pub(crate) total_bytes: u64,
    pub(crate) speed_bps: f64,
    pub(crate) eta_seconds: Option<u64>,
}

pub(crate) fn parse_aria2_byte_value(value: &str) -> Option<u64> {
    let normalized = value.trim().trim_end_matches("/s");
    let units = [
        ("TiB", 1024_f64.powi(4)),
        ("GiB", 1024_f64.powi(3)),
        ("MiB", 1024_f64.powi(2)),
        ("KiB", 1024_f64),
        ("TB", 1000_f64.powi(4)),
        ("GB", 1000_f64.powi(3)),
        ("MB", 1000_f64.powi(2)),
        ("KB", 1000_f64),
        ("B", 1_f64),
    ];
    for (suffix, multiplier) in units {
        let Some(number) = normalized.strip_suffix(suffix) else {
            continue;
        };
        let parsed = number.trim().parse::<f64>().ok()?;
        if !parsed.is_finite() || parsed < 0.0 {
            return None;
        }
        return Some((parsed * multiplier).round().clamp(0.0, u64::MAX as f64) as u64);
    }
    None
}

pub(crate) fn parse_aria2_eta(value: &str) -> Option<u64> {
    let mut total = 0_u64;
    let mut current = String::new();
    for character in value.trim().chars() {
        if character.is_ascii_digit() {
            current.push(character);
            continue;
        }
        let amount = current.parse::<u64>().ok()?;
        current.clear();
        total = total.saturating_add(match character {
            'd' => amount.saturating_mul(86_400),
            'h' => amount.saturating_mul(3_600),
            'm' => amount.saturating_mul(60),
            's' => amount,
            _ => return None,
        });
    }
    if !current.is_empty() {
        total = total.saturating_add(current.parse::<u64>().ok()?);
    }
    Some(total)
}

pub(crate) fn parse_aria2_progress_line(line: &str) -> Option<Aria2ProgressUpdate> {
    let start = line.rfind("[#")?;
    let end = line[start..].find(']')? + start;
    let body = &line[start + 1..end];
    let mut downloaded_bytes = None;
    let mut total_bytes = None;
    let mut speed_bps = 0.0;
    let mut eta_seconds = None;

    for raw_token in body.split_whitespace() {
        let token = raw_token.trim_matches(|character: char| matches!(character, ',' | ';'));
        let size_token = token.strip_prefix("SIZE:").unwrap_or(token);
        if let (true, Some((downloaded, total_with_percent))) =
            (downloaded_bytes.is_none(), size_token.split_once('/'))
        {
            let total = total_with_percent
                .split('(')
                .next()
                .unwrap_or(total_with_percent);
            downloaded_bytes = parse_aria2_byte_value(downloaded);
            total_bytes = parse_aria2_byte_value(total).filter(|value| *value > 0);
        }
        if let Some(speed) = token.strip_prefix("DL:").and_then(parse_aria2_byte_value) {
            speed_bps = speed as f64;
        }
        if let Some(eta) = token.strip_prefix("ETA:").and_then(parse_aria2_eta) {
            eta_seconds = Some(eta);
        }
    }

    Some(Aria2ProgressUpdate {
        downloaded_bytes: downloaded_bytes?.min(total_bytes?),
        total_bytes: total_bytes?,
        speed_bps,
        eta_seconds,
    })
}

pub(crate) fn update_torrent_progress(
    connection: &Connection,
    id: i64,
    update: Option<Aria2ProgressUpdate>,
    measured_bytes: u64,
    sampler: &mut TransferRateSampler,
    progress_gate: &mut ProgressPersistenceGate,
    engine_label: &str,
) -> Result<(), String> {
    let stored_total = connection
        .query_row(
            "SELECT total_bytes FROM torrent_jobs WHERE job_id=?1",
            params![id],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .flatten()
        .filter(|value| *value > 0)
        .map(|value| value as u64);
    let total_bytes = update
        .as_ref()
        .map(|value| value.total_bytes)
        .or(stored_total);
    let downloaded_bytes = update
        .as_ref()
        .map(|value| value.downloaded_bytes)
        .unwrap_or(measured_bytes);
    let bounded_downloaded = total_bytes
        .map(|total| downloaded_bytes.min(total))
        .unwrap_or(downloaded_bytes);
    let sampled_speed = sampler.sample(bounded_downloaded);
    let reported_speed = update.as_ref().map(|value| value.speed_bps).unwrap_or(0.0);
    let previous_speed = connection
        .query_row(
            "SELECT speed_bps FROM torrent_jobs WHERE job_id=?1",
            params![id],
            |row| row.get::<_, f64>(0),
        )
        .unwrap_or(0.0);
    let stable_speed = stabilize_reported_speed(
        previous_speed,
        if reported_speed > 0.0 {
            reported_speed
        } else {
            sampled_speed
        },
    );
    let eta_seconds = update
        .as_ref()
        .and_then(|value| value.eta_seconds)
        .or_else(|| {
            total_bytes
                .filter(|total| *total > bounded_downloaded)
                .and_then(|total| {
                    (stable_speed > 1.0).then_some(
                        ((total - bounded_downloaded) as f64 / stable_speed).ceil() as u64,
                    )
                })
        });

    let progress_for_gate = total_bytes
        .map(|total| (bounded_downloaded as f64 * 100.0 / total as f64).clamp(0.0, 99.4))
        .unwrap_or(0.0);
    if !progress_gate.should_persist(bounded_downloaded, progress_for_gate, Duration::ZERO) {
        return Ok(());
    }
    let transaction = connection
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    if let Some(total) = total_bytes {
        let progress = (bounded_downloaded as f64 * 100.0 / total as f64).clamp(0.0, 99.4);
        transaction
            .execute(
                "UPDATE jobs SET progress=?1,detail=?2,updated_at=CURRENT_TIMESTAMP WHERE id=?3 AND status='running'",
                params![
                    progress,
                    format!(
                        "{engine_label} · {} de {} · {}/s",
                        human_bytes(bounded_downloaded),
                        human_bytes(total),
                        human_bytes(stable_speed as u64)
                    ),
                    id
                ],
            )
            .map_err(|error| error.to_string())?;
    } else {
        transaction
            .execute(
                "UPDATE jobs SET progress=0,detail=?1,updated_at=CURRENT_TIMESTAMP WHERE id=?2 AND status='running'",
                params![
                    if bounded_downloaded > 0 {
                        format!(
                            "{engine_label} · {} descargados · {}/s · calculando total",
                            human_bytes(bounded_downloaded),
                            human_bytes(stable_speed as u64)
                        )
                    } else {
                        format!("{engine_label} · obteniendo metadatos y pares…")
                    },
                    id
                ],
            )
            .map_err(|error| error.to_string())?;
    }
    transaction
        .execute(
            "UPDATE torrent_jobs SET downloaded_bytes=?1,total_bytes=COALESCE(?2,total_bytes),speed_bps=?3,eta_seconds=?4,updated_at=CURRENT_TIMESTAMP WHERE job_id=?5",
            params![
                bounded_downloaded.min(i64::MAX as u64) as i64,
                total_bytes.map(|value| value.min(i64::MAX as u64) as i64),
                stable_speed,
                eta_seconds.map(|value| value.min(i64::MAX as u64) as i64),
                id
            ],
        )
        .map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    progress_gate.mark_persisted(bounded_downloaded, progress_for_gate);
    Ok(())
}

pub(crate) fn fail_torrent_job(db_path: &Path, id: i64, message: &str) {
    let Ok(connection) = Connection::open(db_path) else {
        return;
    };
    if connection.execute(
        "UPDATE jobs SET status='failed',detail=?1,updated_at=CURRENT_TIMESTAMP WHERE id=?2 AND status IN ('queued','running','failed')",
        params![message, id],
    ).is_ok_and(|count| count == 1) {
        let _ = connection.execute(
            "UPDATE torrent_jobs SET error=?1,speed_bps=0,updated_at=CURRENT_TIMESTAMP WHERE job_id=?2",
            params![message, id],
        );
    }
}

struct TorrentChild(std::process::Child);
impl std::ops::Deref for TorrentChild {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for TorrentChild {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl Drop for TorrentChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            kill_process_tree(self.0.id());
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(crate) fn run_torrent_worker_inner(
    db_path: &Path,
    aria2_path: &Path,
    active: Arc<Mutex<HashMap<i64, u32>>>,
    id: i64,
) -> Result<(), String> {
    let connection = Connection::open(db_path).map_err(|error| error.to_string())?;
    configure_connection(&connection).map_err(|error| error.to_string())?;
    let claimed = connection
        .execute(
            "UPDATE jobs SET status='running',detail='aria2c · obteniendo metadatos y pares…',updated_at=CURRENT_TIMESTAMP WHERE id=?1 AND status IN ('queued','running')",
            params![id],
        )
        .map_err(|error| error.to_string())?;
    if claimed == 0 {
        return Ok(());
    }
    let bandwidth_policy = crate::downloads::read_job_bandwidth_policy(&connection, id);
    let transfer_limits = swarm::read_transfer_limits(&connection, id)?;
    let seed_seconds =
        swarm::seed_remaining_seconds(&connection, id).map_err(|error| error.to_string())?;
    let selected_files = files::StoredTorrentSelection::load(&connection, id)?;
    let swarm = swarm::ActiveSwarm::begin(id);
    let (source, destination_dir): (String, String) = connection
        .query_row(
            "SELECT source,destination_dir FROM torrent_jobs WHERE job_id=?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|error| error.to_string())?;
    let destination_dir = PathBuf::from(destination_dir);
    fs::create_dir_all(&destination_dir).map_err(|error| error.to_string())?;
    shadow_begin_aria2(id);

    let mut command = background_command(aria2_path);
    command.args([
        "--no-conf=true",
        "--continue=true",
        "--check-integrity=true",
        "--file-allocation=none",
        "--auto-file-renaming=false",
        "--allow-overwrite=false",
        "--bt-save-metadata=true",
        "--enable-dht=true",
        "--bt-enable-lpd=false",
        "--summary-interval=1",
        "--console-log-level=notice",
        "--show-console-readout=true",
        "--download-result=hide",
        "--enable-color=false",
        "--max-connection-per-server=16",
        "--split=16",
        "--min-split-size=1M",
    ]);
    transfer_limits.apply(&mut command, bandwidth_policy.bytes_per_second());
    if seed_seconds > 0 {
        command
            .arg(format!("--seed-time={:.6}", seed_seconds as f64 / 60.0))
            .arg("--seed-ratio=0");
    } else {
        command.arg("--seed-time=0");
    }
    command.arg("--dir").arg(&destination_dir);
    let _source_snapshot = if let Some(selection) = &selected_files {
        // Keep the exact reviewed manifest available to aria2 until exit.
        let app_data_dir = db_path.parent().ok_or("torrent_storage_unavailable")?;
        Some(selection.apply(&mut command, app_data_dir)?)
    } else {
        command.arg(&source);
        None
    };
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = TorrentChild(
        command
            .spawn()
            .map_err(|error| format!("No se pudo iniciar aria2c: {error}"))?,
    );
    let pid = child.id();
    if let Ok(mut processes) = active.lock() {
        processes.insert(id, pid);
    }
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "No se pudo leer el progreso de aria2c".to_string())?;
    let (progress_sender, progress_receiver) = mpsc::channel::<String>();
    let stdout_reader = thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut chunk = [0_u8; 1024];
        let mut pending = Vec::new();
        loop {
            let read = match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => read,
                Err(_) => break,
            };
            for byte in &chunk[..read] {
                if matches!(*byte, b'\r' | b'\n') {
                    if pending.is_empty() {
                        continue;
                    }
                    let line = String::from_utf8_lossy(&pending).into_owned();
                    pending.clear();
                    if progress_sender.send(line).is_err() {
                        return;
                    }
                } else {
                    pending.push(*byte);
                }
            }
        }
        if !pending.is_empty() {
            let _ = progress_sender.send(String::from_utf8_lossy(&pending).into_owned());
        }
    });
    let stderr = child.stderr.take();
    let stderr_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(stderr) = stderr {
            let _ = BufReader::new(stderr).read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let initial_bytes = directory_size(&destination_dir);
    let mut speed_sampler = TransferRateSampler::new(initial_bytes);
    let mut progress_gate = ProgressPersistenceGate::new();
    let mut sharing = false;

    loop {
        let current_status = connection
            .query_row("SELECT status FROM jobs WHERE id=?1", params![id], |row| {
                row.get::<_, String>(0)
            })
            .optional();
        let status = match current_status {
            Ok(Some(status)) => status,
            other => {
                // Missing row or database failure must never orphan aria2.
                kill_process_tree(pid);
                let _ = child.wait();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return other.map(|_| ()).map_err(|error| error.to_string());
            }
        };
        if status != "running" {
            if status == "cancelled" {
                shadow_mark_aria2_cancelling(id);
            }
            kill_process_tree(pid);
            let _ = child.wait();
            let _ = stdout_reader.join();
            let _ = stderr_reader.join();
            if status == "cancelled" {
                shadow_mark_aria2_cancelled(id);
            } else if status == "paused" {
                shadow_mark_aria2_paused(id);
            } else {
                return Ok(());
            }
            let delete_partial = status == "cancelled"
                && connection
                    .query_row(
                        "SELECT cancel_cleanup FROM jobs WHERE id=?1",
                        params![id],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap_or(1)
                    != 0;
            let detail = match (status.as_str(), delete_partial) {
                ("cancelled", true) => "Cancelada · limpieza segura solicitada",
                ("cancelled", false) => "Cancelada · datos torrent conservados",
                _ => "En pausa · aria2 conservará el estado para reanudar",
            };
            connection
                .execute(
                    "UPDATE jobs SET detail=?1,updated_at=CURRENT_TIMESTAMP WHERE id=?2",
                    params![detail, id],
                )
                .map_err(|error| error.to_string())?;
            connection
                .execute(
                    "UPDATE torrent_jobs SET speed_bps=0,updated_at=CURRENT_TIMESTAMP WHERE job_id=?1",
                    params![id],
                )
                .map_err(|error| error.to_string())?;
            return Ok(());
        }

        if let Some(exit_status) = child.try_wait().map_err(|error| error.to_string())? {
            let _ = stdout_reader.join();
            let stderr = stderr_reader.join().unwrap_or_default();
            if !exit_status.success() {
                let message = stderr
                    .lines()
                    .rev()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or("aria2c terminó con un error")
                    .chars()
                    .take(420)
                    .collect::<String>();
                return Err(message);
            }
            let bytes = selected_files
                .as_ref()
                .map(files::StoredTorrentSelection::bytes)
                .unwrap_or_else(|| directory_size(&destination_dir));
            shadow_mark_aria2_finalizing(id);
            if complete_torrent_job(&connection, id, &destination_dir, bytes)? {
                shadow_mark_aria2_completed(id, bytes);
            }
            return Ok(());
        }

        let line = progress_receiver
            .recv_timeout(Duration::from_millis(500))
            .ok();
        let update = line.as_deref().and_then(parse_aria2_progress_line);
        if let Some(line) = line {
            swarm.observe(&line);
            if seed_seconds > 0 && !sharing && swarm::is_seed_sample(&line) {
                swarm::record_seeding_started(&connection, id)
                    .map_err(|error| error.to_string())?;
                sharing = true;
            }
            if let Some(input) = Aria2ProgressInput::from_console_line(&line) {
                let progress_percent = input.total_length.map(|total| {
                    if total == 0 {
                        0.0
                    } else {
                        (input.completed_length as f64 * 100.0 / total as f64).clamp(0.0, 100.0)
                    }
                });
                let v1 = Aria2V1Observation {
                    status: input.status,
                    downloaded_bytes: input.completed_length,
                    total_bytes: input.total_length,
                    progress_percent,
                    speed_bps: input.download_speed_bps,
                    eta_seconds: input.eta_seconds,
                };
                shadow_observe_aria2(id, input, v1);
            }
        }
        if sharing {
            continue;
        }
        let measured_bytes = if update.is_some() {
            0 // authoritative progress is in the sample
        } else if selected_files.is_some() {
            connection
                .query_row(
                    "SELECT downloaded_bytes FROM torrent_jobs WHERE job_id=?1",
                    [id],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|error| error.to_string())?
                .max(0) as u64
        } else {
            directory_size(&destination_dir)
        };
        update_torrent_progress(
            &connection,
            id,
            update,
            measured_bytes,
            &mut speed_sampler,
            &mut progress_gate,
            "aria2c",
        )?;
    }
}

fn complete_torrent_job(
    connection: &Connection,
    id: i64,
    destination_dir: &Path,
    bytes: u64,
) -> Result<bool, String> {
    let completion = connection
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    let won = completion.execute(
        "UPDATE jobs SET status='completed',progress=100,detail='Torrent completado y verificado',updated_at=CURRENT_TIMESTAMP WHERE id=?1 AND status='running'",
        params![id],
    ).map_err(|error| error.to_string())?;
    if won == 0 {
        return Ok(false);
    }
    completion
        .execute(
            "UPDATE torrent_jobs SET downloaded_bytes=?1,total_bytes=?1,speed_bps=0,eta_seconds=0,error=NULL,updated_at=CURRENT_TIMESTAMP WHERE job_id=?2",
            params![bytes.min(i64::MAX as u64) as i64, id],
        )
        .map_err(|error| error.to_string())?;
    completion
        .execute(
            "INSERT INTO recent_files(name,path,category,kind,opened_at) VALUES(?1,?2,'Torrents','torrent',CURRENT_TIMESTAMP)
             ON CONFLICT(path) DO UPDATE SET name=excluded.name,category=excluded.category,kind=excluded.kind,opened_at=CURRENT_TIMESTAMP",
            params![
                destination_dir
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("Torrent"),
                destination_dir.to_string_lossy().to_string()
            ],
        )
        .map_err(|error| error.to_string())?;
    completion.commit().map_err(|error| error.to_string())?;
    Ok(true)
}

fn torrent_worker_should_mark_failed(status: &str) -> bool {
    !matches!(status, "queued" | "paused" | "cancelled" | "completed")
}

pub(crate) fn run_torrent_worker(
    db_path: PathBuf,
    engine_path: PathBuf,
    active: Arc<Mutex<HashMap<i64, u32>>>,
    id: i64,
) {
    {
        let mut processes = match active.lock() {
            Ok(processes) => processes,
            Err(_) => {
                fail_torrent_job(&db_path, id, "No se pudo bloquear el motor de torrents");
                return;
            }
        };
        if processes.contains_key(&id) {
            return;
        }
        processes.insert(id, 0);
    }
    thread::spawn(move || {
        let _guard = ActiveMediaGuard {
            id,
            active: active.clone(),
        };
        let legacy = engine::is_aria2(&engine_path);
        let selected_engine = if legacy {
            "aria2"
        } else if engine::is_libtorrent(&engine_path) {
            "libtorrent"
        } else {
            fail_torrent_job(&db_path, id, "torrent_engine_protocol_error");
            return;
        };
        let matches_job = Connection::open(&db_path).and_then(|connection| {
            let persisted = connection.query_row("SELECT engine_id FROM torrent_jobs WHERE job_id=?1", [id], |row| row.get::<_, String>(0))?;
            if persisted != selected_engine {
                connection.execute(
                    "UPDATE jobs SET status='paused',detail='torrent_original_engine_required',updated_at=CURRENT_TIMESTAMP WHERE id=?1 AND status IN ('queued','running')",
                    [id],
                )?;
            }
            Ok(persisted == selected_engine)
        });
        match matches_job {
            Ok(false) => return,
            Err(_) => {
                fail_torrent_job(&db_path, id, "torrent_storage_unavailable");
                return;
            }
            Ok(true) => {}
        }
        let result = if legacy {
            run_torrent_worker_inner(&db_path, &engine_path, active, id)
        } else {
            engine::run(&db_path, &engine_path, id)
        };
        if let Err(error) = result {
            if EXIT_REQUESTED.load(Ordering::SeqCst) {
                return;
            }
            let status = Connection::open(&db_path)
                .ok()
                .and_then(|connection| {
                    connection
                        .query_row("SELECT status FROM jobs WHERE id=?1", params![id], |row| {
                            row.get::<_, String>(0)
                        })
                        .ok()
                })
                .unwrap_or_else(|| "failed".into());
            if torrent_worker_should_mark_failed(&status) {
                if legacy {
                    shadow_mark_aria2_failed(id);
                }
                fail_torrent_job(&db_path, id, &error);
            }
        }
    });
}

pub(crate) fn resume_torrent_worker_when_idle(
    db_path: PathBuf,
    engine_path: PathBuf,
    active: Arc<Mutex<HashMap<i64, u32>>>,
    id: i64,
) {
    thread::spawn(move || {
        for _ in 0..200 {
            let busy = active
                .lock()
                .map(|processes| processes.contains_key(&id))
                .unwrap_or(true);
            if !busy {
                if let Ok(connection) = Connection::open(&db_path) {
                    let _ = connection.execute(
                        "UPDATE jobs SET status='queued',detail='Reanudando torrent…',updated_at=CURRENT_TIMESTAMP WHERE id=?1 AND status NOT IN ('completed','cancelled')",
                        params![id],
                    );
                }
                run_torrent_worker(db_path, engine_path, active, id);
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        fail_torrent_job(
            &db_path,
            id,
            "No fue posible reanudar el torrent porque el proceso anterior no terminó",
        );
    });
}
pub(crate) fn choose_torrent_file(
    app: AppHandle,
    locale: Option<&str>,
) -> Result<Option<String>, String> {
    let title = if locale.is_some_and(|value| value.to_ascii_lowercase().starts_with("en")) {
        "Choose a BitTorrent file"
    } else {
        "Elegir archivo BitTorrent"
    };
    let selected = app
        .dialog()
        .file()
        .set_title(title)
        .add_filter("BitTorrent", &["torrent"])
        .blocking_pick_file();
    let Some(selected) = selected else {
        return Ok(None);
    };
    let path = selected
        .into_path()
        .map_err(|error| format!("El archivo seleccionado no es válido: {error}"))?;
    let source = path.to_string_lossy().to_string();
    let (normalized, source_kind, _) = normalize_torrent_source(&source)?;
    if source_kind != "file" {
        return Err("Selecciona un archivo local con extensión .torrent".into());
    }
    Ok(Some(normalized))
}
struct TorrentFolderReservation {
    path: PathBuf,
    committed: bool,
    staged_copy: bool,
}
impl TorrentFolderReservation {
    fn allocate(root: &Path, label: &str) -> Result<Self, String> {
        for _ in 0..25 {
            let path = unique_directory(root, label);
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        path,
                        committed: false,
                        staged_copy: false,
                    })
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.to_string()),
            }
        }
        Err("torrent_destination_unavailable".to_string())
    }
}
impl Drop for TorrentFolderReservation {
    fn drop(&mut self) {
        if !self.committed {
            if self.staged_copy {
                // Only our new, private copy is removed. The source is never a reservation.
                let _ = crate::downloads::remove_directory_tree_without_following_links(&self.path);
            } else {
                let _ = fs::remove_dir(&self.path);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TorrentAdoption {
    directory: PathBuf,
    seed_for_thirty_minutes: bool,
}

pub(crate) fn queue_torrent_download(
    source: String,
    selection: Option<RequestedTorrentFiles>,
    destination_root: Option<PathBuf>,
    adoption: Option<TorrentAdoption>,
    cancel_adoption: impl Fn() -> bool,
    state: &LocalState,
) -> Result<DownloadQueueReceipt, String> {
    let aria2_path = state
        .aria2_path()
        .ok_or_else(crate::components::torrent_engine_required_error)?;
    let (source, source_kind, label) = normalize_torrent_source(&source)?;
    let libtorrent = engine::is_libtorrent(&aria2_path);
    if adoption.is_some() && (!libtorrent || source_kind != "file" || selection.is_none()) {
        return Err("torrent_adopt_requires_review".into());
    }
    if libtorrent
        && source_kind == "magnet"
        && Url::parse(&source).is_ok_and(|url| {
            url.query_pairs()
                .any(|(key, _)| key.eq_ignore_ascii_case("x.pe"))
        })
    {
        return Err("torrent_magnet_explicit_peer_unsupported".into());
    }
    if !libtorrent
        && source_kind == "magnet"
        && !Url::parse(&source).is_ok_and(|url| {
            url.query_pairs().any(|(key, value)| {
                key == "xt" && value.strip_prefix("urn:btih:").is_some_and(valid_btih_hash)
            })
        })
    {
        return Err("torrent_engine_format_unsupported".into());
    }
    let selected_files = if libtorrent && source_kind == "file" {
        Some(files::StoredTorrentSelection::prepare_libtorrent(
            &source,
            &aria2_path,
            selection,
        )?)
    } else {
        match selection {
            Some(request) => Some(files::StoredTorrentSelection::prepare(
                &source,
                &source_kind,
                request,
            )?),
            None if source_kind == "file" => {
                Some(files::StoredTorrentSelection::prepare_all(&source)?)
            }
            None => None,
        }
    };
    let downloads_root = match destination_root {
        Some(path) => path,
        None => current_downloads_dir(state)?,
    };
    let downloads_dir = downloads_root.join("Torrents");
    fs::create_dir_all(&downloads_dir).map_err(|error| error.to_string())?;
    let mut reserved = TorrentFolderReservation::allocate(&downloads_dir, &label)?;
    let destination = reserved.path.clone();
    if let Some(adopt) = adoption.as_ref() {
        reserved.staged_copy = true;
        selected_files
            .as_ref()
            .ok_or("torrent_adopt_requires_review")?
            .stage_existing_files(
                &aria2_path,
                &adopt.directory,
                &destination,
                &cancel_adoption,
            )?;
        if cancel_adoption() {
            return Err("torrent_adopt_cancelled".into());
        }
    }

    let mut connection = state
        .connection
        .lock()
        .map_err(|_| "No se pudo bloquear la base local".to_string())?;
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    transaction
        .execute(
            "INSERT INTO jobs(title,detail,progress,status,updated_at) VALUES(?1,?2,0,'queued',CURRENT_TIMESTAMP)",
            params![label, if libtorrent { "Torrent en cola · libtorrent" } else { "Torrent en cola · aria2c" }],
        )
        .map_err(|error| error.to_string())?;
    let job_id = transaction.last_insert_rowid();
    transaction
        .execute(
            "INSERT INTO torrent_jobs(job_id,source,source_kind,destination_dir,total_bytes,engine_id) VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                job_id,
                source,
                source_kind,
                destination.to_string_lossy().to_string(),
                selected_files.as_ref().map(|selection| selection.bytes() as i64),
                if libtorrent { "libtorrent" } else { "aria2" },
            ],
        )
        .map_err(|error| error.to_string())?;
    if let Some(selection) = &selected_files {
        selection.persist(&transaction, job_id)?;
    }
    if adoption.is_some_and(|options| options.seed_for_thirty_minutes) {
        transaction
            .execute(
                "INSERT INTO torrent_transfer_limits(job_id,seed_minutes) VALUES(?1,30)",
                [job_id],
            )
            .map_err(|error| error.to_string())?;
    }
    transaction.commit().map_err(|error| error.to_string())?;
    reserved.committed = true;
    drop(connection);

    run_torrent_worker(
        state.db_path.clone(),
        aria2_path,
        state.active_media_pids.clone(),
        job_id,
    );
    Ok(DownloadQueueReceipt {
        job_id,
        filename: label,
        destination: destination.to_string_lossy().to_string(),
        resumable: true,
    })
}

pub(crate) fn queued_torrent_jobs_for_recovery(
    connection: &Connection,
) -> rusqlite::Result<Vec<i64>> {
    let mut statement = connection.prepare(
        "SELECT torrent_jobs.job_id
           FROM torrent_jobs
           JOIN jobs ON jobs.id=torrent_jobs.job_id
          WHERE jobs.status IN ('queued','running')
          ORDER BY CASE lower(COALESCE(jobs.priority,'normal'))
                       WHEN 'high' THEN 0
                       WHEN 'low' THEN 2
                       ELSE 1
                   END,
                   jobs.id",
    )?;
    let rows = statement.query_map([], |row| row.get(0))?;
    rows.collect()
}

#[cfg(test)]
mod priority_tests {
    use super::*;
    use crate::migrate;

    #[test]
    fn queued_torrent_handoff_is_not_marked_failed() {
        assert!(!torrent_worker_should_mark_failed("queued"));
        assert!(!torrent_worker_should_mark_failed("paused"));
        assert!(torrent_worker_should_mark_failed("running"));
    }

    #[test]
    fn priority_runtime_torrent_recovery_backlog_uses_priority_then_original_job_id() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection).unwrap();
        let mut ids = Vec::new();
        for priority in ["normal", "high", "normal", "high", "low"] {
            connection
                .execute(
                    "INSERT INTO jobs(title,status,priority) VALUES(?1,'queued',?2)",
                    params![priority, priority],
                )
                .unwrap();
            let id = connection.last_insert_rowid();
            connection
                .execute(
                    "INSERT INTO torrent_jobs(job_id,source,source_kind,destination_dir) VALUES(?1,?2,'magnet','downloads')",
                    params![id, format!("magnet:?xt=urn:btih:{id:040x}")],
                )
                .unwrap();
            ids.push(id);
        }
        assert_eq!(
            queued_torrent_jobs_for_recovery(&connection).unwrap(),
            vec![ids[1], ids[3], ids[0], ids[2], ids[4]]
        );
    }
}

#[cfg(all(test, windows))]
mod worker_smoke_tests {
    use super::*;
    use crate::migrate;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    const PAYLOAD: &[u8] = b"Clear Download Manager torrent smoke\n";

    fn bencode_string(output: &mut Vec<u8>, value: &[u8]) {
        output.extend_from_slice(format!("{}:", value.len()).as_bytes());
        output.extend_from_slice(value);
    }

    fn write_web_seed_torrent(path: &Path, web_seed: &str) {
        // SHA-1 of PAYLOAD, stored in the single-piece torrent's info dictionary.
        let piece_sha1 = [
            0x74, 0xb7, 0xa9, 0xdb, 0x9f, 0xd3, 0x71, 0x85, 0x96, 0x44, 0x09, 0xfb, 0x2e, 0x5f,
            0x96, 0x25, 0x78, 0x68, 0x03, 0xf9,
        ];
        let mut torrent = Vec::new();
        torrent.push(b'd');
        bencode_string(&mut torrent, b"info");
        torrent.push(b'd');
        bencode_string(&mut torrent, b"length");
        torrent.extend_from_slice(format!("i{}e", PAYLOAD.len()).as_bytes());
        bencode_string(&mut torrent, b"name");
        bencode_string(&mut torrent, b"smoke.bin");
        bencode_string(&mut torrent, b"piece length");
        torrent.extend_from_slice(b"i16384e");
        bencode_string(&mut torrent, b"pieces");
        bencode_string(&mut torrent, &piece_sha1);
        torrent.push(b'e');
        bencode_string(&mut torrent, b"url-list");
        bencode_string(&mut torrent, web_seed.as_bytes());
        torrent.push(b'e');
        fs::write(path, torrent).expect("write app-worker torrent fixture");
    }

    #[test]
    fn app_torrent_worker_downloads_web_seed_and_records_completion() {
        let aria2 = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("bin")
            .join("aria2c.exe");
        assert!(
            aria2.is_file(),
            "prepared aria2 runtime is missing: {}",
            aria2.display()
        );

        let temp = tempfile::tempdir().expect("isolated torrent test directory");
        let db_path = temp.path().join("torrent-worker.sqlite3");
        let torrent_path = temp.path().join("smoke.torrent");
        let destination = temp.path().join("downloads").join("smoke");
        fs::create_dir_all(&destination).expect("create destination");

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local web seed");
        listener.set_nonblocking(true).expect("set nonblocking");
        let address = listener.local_addr().expect("read local web seed address");
        let stopped = Arc::new(AtomicBool::new(false));
        let server_stopped = stopped.clone();
        let server = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(45);
            while !server_stopped.load(Ordering::Relaxed) && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut request = [0_u8; 4096];
                        let Ok(read) = stream.read(&mut request) else {
                            continue;
                        };
                        let headers = String::from_utf8_lossy(&request[..read]);
                        let range = headers.lines().find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if !name.eq_ignore_ascii_case("range") {
                                return None;
                            }
                            let value = value.trim().strip_prefix("bytes=")?;
                            let (start, end) = value.split_once('-')?;
                            Some((start.parse::<usize>().ok()?, end.parse::<usize>().ok()?))
                        });
                        let (status, body, content_range) = if let Some((start, end)) = range {
                            let start = start.min(PAYLOAD.len());
                            let end = end.min(PAYLOAD.len().saturating_sub(1));
                            if start <= end {
                                (
                                    "206 Partial Content",
                                    &PAYLOAD[start..=end],
                                    Some(format!(
                                        "Content-Range: bytes {start}-{end}/{}\r\n",
                                        PAYLOAD.len()
                                    )),
                                )
                            } else {
                                ("416 Range Not Satisfiable", &PAYLOAD[0..0], None)
                            }
                        } else {
                            ("200 OK", PAYLOAD, None)
                        };
                        let content_range = content_range.unwrap_or_default();
                        let _ = write!(
                            stream,
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{content_range}Connection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(body);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        write_web_seed_torrent(&torrent_path, &format!("http://{address}/smoke.bin"));
        let connection = Connection::open(&db_path).expect("open test database");
        migrate(&connection).expect("migrate test database");
        connection
            .execute(
                "INSERT INTO jobs(title,status,priority) VALUES('Torrent smoke','queued','normal')",
                [],
            )
            .expect("create torrent job");
        let job_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO torrent_jobs(job_id,source,source_kind,destination_dir) VALUES(?1,?2,'file',?3)",
                params![job_id, torrent_path.to_string_lossy(), destination.to_string_lossy()],
            )
            .expect("create torrent details");
        let limits = serde_json::from_value(json!({
            "maxPeers": 42,
            "uploadBytesPerSecond": 131072
        }))
        .expect("parse synthetic torrent limits");
        save_transfer_limits(&connection, job_id, limits).expect("persist torrent limits");
        drop(connection);

        let active = Arc::new(Mutex::new(HashMap::new()));
        run_torrent_worker(db_path.clone(), aria2, active.clone(), job_id);
        let deadline = Instant::now() + Duration::from_secs(45);
        let mut terminal_status = String::new();
        while Instant::now() < deadline {
            terminal_status = Connection::open(&db_path)
                .ok()
                .and_then(|connection| {
                    connection
                        .query_row(
                            "SELECT status FROM jobs WHERE id=?1",
                            params![job_id],
                            |row| row.get(0),
                        )
                        .ok()
                })
                .unwrap_or_default();
            if matches!(terminal_status.as_str(), "completed" | "failed") {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        if !matches!(terminal_status.as_str(), "completed" | "failed") {
            if let Some(pid) = active
                .lock()
                .ok()
                .and_then(|processes| processes.get(&job_id).copied())
            {
                kill_process_tree(pid);
            }
            let cleanup_deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < cleanup_deadline {
                terminal_status = Connection::open(&db_path)
                    .ok()
                    .and_then(|connection| {
                        connection
                            .query_row(
                                "SELECT status FROM jobs WHERE id=?1",
                                params![job_id],
                                |row| row.get(0),
                            )
                            .ok()
                    })
                    .unwrap_or_default();
                if matches!(terminal_status.as_str(), "completed" | "failed") {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        stopped.store(true, Ordering::Relaxed);
        server.join().expect("join local web seed");

        let connection = Connection::open(&db_path).expect("reopen test database");
        let (detail, error): (String, Option<String>) = connection
            .query_row(
                "SELECT jobs.detail,torrent_jobs.error FROM jobs JOIN torrent_jobs ON torrent_jobs.job_id=jobs.id WHERE jobs.id=?1",
                params![job_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("read torrent worker result");
        assert_eq!(
            terminal_status, "completed",
            "torrent worker failed: {detail}; {error:?}"
        );
        assert_eq!(
            fs::read(destination.join("smoke.bin")).expect("read downloaded torrent"),
            PAYLOAD
        );
        let (progress, downloaded_bytes, total_bytes): (f64, i64, Option<i64>) = connection
            .query_row(
                "SELECT jobs.progress,torrent_jobs.downloaded_bytes,torrent_jobs.total_bytes FROM jobs JOIN torrent_jobs ON torrent_jobs.job_id=jobs.id WHERE jobs.id=?1",
                params![job_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("read final torrent state");
        assert_eq!(progress, 100.0);
        assert_eq!(downloaded_bytes, PAYLOAD.len() as i64);
        assert_eq!(total_bytes, Some(PAYLOAD.len() as i64));
    }
}
