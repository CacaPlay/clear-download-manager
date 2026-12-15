use super::engine_protocol::{decode_line, read_line, EngineEvent, RunRequest};
use super::{
    background_command, complete_torrent_job, configure_connection, file_priority, files, manifest,
    swarm, update_torrent_progress, Aria2ProgressUpdate, ProgressPersistenceGate,
    TransferRateSampler, EXIT_REQUESTED,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::fs;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{atomic::Ordering, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(180);
const PIPE_GRACE: Duration = Duration::from_secs(5);
const HEARTBEAT_GRACE: Duration = Duration::from_secs(30);
const ENGINE_ERROR: &str = "El motor de torrents no pudo completar la operación";
const ENGINE_PROTOCOL_ERROR: &str = "torrent_engine_protocol_error";
const STOPPED_MESSAGE: &str = "En pausa · lista para volver a comprobar y reanudar";

fn executable_name(path: &Path) -> Option<&str> {
    path.file_name().and_then(|name| name.to_str())
}

pub(super) fn is_aria2(path: &Path) -> bool {
    executable_name(path)
        .is_some_and(|name| name.eq_ignore_ascii_case("aria2c.exe") || name == "aria2c")
}

pub(super) fn is_libtorrent(path: &Path) -> bool {
    executable_name(path).is_some_and(|name| {
        name.eq_ignore_ascii_case("cdm-torrent-engine.exe") || name == "cdm-torrent-engine"
    })
}

// The sidecar cannot have its PID in the registry used to immediately kill
// paused jobs: closing its only command pipe lets it checkpoint first.
struct EngineChild(Child);
impl Drop for EngineChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn resume_path(data_dir: &Path, id: i64) -> Result<PathBuf, String> {
    if id <= 0 {
        return Err("torrent_storage_unavailable".into());
    }
    let folder = data_dir.join("torrent-engine-state-v1");
    match fs::create_dir(&folder) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(_) => return Err("torrent_storage_unavailable".into()),
    }
    if !manifest::is_plain_directory(&folder) {
        return Err("torrent_storage_unavailable".into());
    }
    let path = folder.join(format!("{id}.resume"));
    let path_present = match fs::symlink_metadata(&path) {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return Err("torrent_storage_unavailable".into()),
    };
    if path_present && !manifest::is_plain_file(&path) {
        return Err("torrent_storage_unavailable".into());
    }
    Ok(path)
}

fn checked_destination(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("torrent_storage_unavailable".into());
    }
    fs::create_dir_all(path).map_err(|_| "torrent_storage_unavailable".to_string())?;
    if manifest::is_plain_directory(path) {
        Ok(())
    } else {
        Err("torrent_storage_unavailable".into())
    }
}

pub(super) fn run(db_path: &Path, executable: &Path, id: i64) -> Result<(), String> {
    let connection = Connection::open(db_path).map_err(|error| error.to_string())?;
    configure_connection(&connection).map_err(|error| error.to_string())?;
    let claimed = connection.execute(
        "UPDATE jobs SET status='running',detail='Torrent · obteniendo metadatos y pares…',updated_at=CURRENT_TIMESTAMP WHERE id=?1 AND status IN ('queued','running')",
        [id],
    ).map_err(|error| error.to_string())?;
    if claimed == 0 {
        return Ok(());
    }

    let (source, kind, destination): (String, String, String) = connection
        .query_row(
            "SELECT source,source_kind,destination_dir FROM torrent_jobs WHERE job_id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(|error| error.to_string())?;
    let data_dir = db_path.parent().ok_or("torrent_storage_unavailable")?;
    let resume_path = resume_path(data_dir, id)?;
    let selected = files::StoredTorrentSelection::load_libtorrent(&connection, id, executable)?;
    let destination_dir = Path::new(&destination);
    checked_destination(destination_dir)?;

    let mut pinned = None;
    let mut indices = None;
    let selected_bytes = selected.as_ref().map(files::StoredTorrentSelection::bytes);
    let source = match (kind.as_str(), selected.as_ref()) {
        ("file", Some(selection)) => {
            let (metadata, indexes) = selection.manifest_data();
            let mut snapshot = tempfile::Builder::new()
                .prefix("cdm-engine-")
                .suffix(".torrent")
                .tempfile_in(data_dir)
                .map_err(|_| "torrent_storage_unavailable")?;
            snapshot
                .write_all(metadata)
                .map_err(|_| "torrent_storage_unavailable")?;
            snapshot
                .flush()
                .map_err(|_| "torrent_storage_unavailable")?;
            let snapshot = snapshot.into_temp_path();
            let filename = snapshot
                .to_str()
                .ok_or("torrent_storage_unavailable")?
                .to_string();
            indices = Some(
                indexes
                    .iter()
                    .map(|index| index.checked_sub(1).ok_or(ENGINE_PROTOCOL_ERROR))
                    .collect::<Result<_, _>>()?,
            );
            pinned = Some(snapshot);
            filename
        }
        ("magnet", None) => super::normalize_torrent_source(&source)?.0,
        // Never re-open mutable original local metadata once the job has been queued.
        _ => return Err("torrent_selection_source_changed".into()),
    };
    let limits = swarm::read_transfer_limits(&connection, id)?;
    let policy = crate::downloads::read_job_bandwidth_policy(&connection, id);
    let seed_seconds = swarm::seed_remaining_seconds(&connection, id)
        .map_err(|error| error.to_string())?
        .max(0) as u64;
    let selected_ordinals = selected.as_ref().map(|value| value.manifest_data().1);
    let mut priorities = selected_ordinals
        .map(|indexes| {
            file_priority::read(&connection, id)
                .map(|configured| file_priority::wire(configured, indexes))
        })
        .transpose()?;
    let mut next_revision = 1_u64;
    let mut pending_ack = priorities
        .as_ref()
        .map(|_| (0_u64, Instant::now() + PIPE_GRACE));
    let request = RunRequest {
        protocol: 1,
        source: &source,
        source_kind: &kind,
        destination: &destination,
        resume_path: resume_path.to_str().ok_or("torrent_storage_unavailable")?,
        file_indices: indices,
        file_priorities: priorities.as_ref(),
        download_limit: limits.effective_download_limit(policy.bytes_per_second()),
        upload_limit: limits.upload_limit(),
        max_peers: limits.max_peers(),
        seed_seconds,
    };
    let mut request = serde_json::to_vec(&request).map_err(|_| ENGINE_PROTOCOL_ERROR)?;
    request.push(b'\n');

    // Keep the reviewed metadata alive until the worker has closed all handles.
    let _pinned = pinned;
    let mut child = EngineChild(
        background_command(executable)
            .arg("run")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "No se pudo iniciar el motor de torrents")?,
    );
    let mut stdin = child.0.stdin.take().ok_or(ENGINE_PROTOCOL_ERROR)?;
    let stdout = child.0.stdout.take().ok_or(ENGINE_PROTOCOL_ERROR)?;
    let (stop_tx, stop_rx) = mpsc::sync_channel::<Vec<u8>>(1);
    let mut stop = Some(stop_tx);
    thread::spawn(move || {
        if stdin
            .write_all(&request)
            .and_then(|()| stdin.flush())
            .is_ok()
        {
            // Dropping the caller's channel closes the sidecar input.
            for command in stop_rx {
                if stdin
                    .write_all(&command)
                    .and_then(|()| stdin.flush())
                    .is_err()
                {
                    break;
                }
            }
        }
    });

    let (tx, rx) = mpsc::sync_channel(16);
    let reader = thread::spawn(move || {
        let mut stdout = BufReader::new(stdout);
        loop {
            let event = match read_line(&mut stdout) {
                Ok(Some(line)) => decode_line(&line),
                Ok(None) => break,
                Err(error) => Err(error),
            };
            let invalid = event.is_err();
            if tx.send(event).is_err() || invalid {
                break;
            }
        }
    });

    let swarm = swarm::ActiveSwarm::begin(id);
    let mut speed = TransferRateSampler::new(0);
    let mut gate = ProgressPersistenceGate::new();
    let mut status: Option<String> = None;
    let mut deadline = None;
    let mut terminal = None;
    let mut expected_completion = None;
    let mut sharing = false;
    let mut last_event = Instant::now();

    loop {
        let exiting = EXIT_REQUESTED.load(Ordering::SeqCst);
        let current = connection
            .query_row("SELECT status FROM jobs WHERE id=?1", [id], |row| {
                row.get::<_, String>(0)
            })
            .optional()
            .map_err(|error| error.to_string())?;
        if status.is_none() && (exiting || current.as_deref() != Some("running")) {
            status = Some(current.unwrap_or_default());
            stop.take();
            deadline.get_or_insert_with(|| Instant::now() + PIPE_GRACE);
        }
        if status.is_none() && terminal.is_none() {
            if pending_ack.is_some_and(|(_, limit)| Instant::now() >= limit) {
                return Err(ENGINE_PROTOCOL_ERROR.into());
            }
            if pending_ack.is_none() {
                if let (Some(tx), Some(indexes)) = (stop.as_ref(), selected_ordinals) {
                    let updated =
                        file_priority::wire(file_priority::read(&connection, id)?, indexes);
                    if priorities.as_ref() != Some(&updated) {
                        let mut command = serde_json::to_vec(&serde_json::json!({
                            "command": "set_priorities", "revision": next_revision,
                            "file_priorities": updated,
                        }))
                        .map_err(|_| ENGINE_PROTOCOL_ERROR)?;
                        command.push(b'\n');
                        tx.try_send(command).map_err(|_| ENGINE_PROTOCOL_ERROR)?;
                        priorities = Some(updated);
                        pending_ack = Some((next_revision, Instant::now() + PIPE_GRACE));
                        next_revision =
                            next_revision.checked_add(1).ok_or(ENGINE_PROTOCOL_ERROR)?;
                    }
                }
            }
        }
        if deadline.is_none() && last_event.elapsed() > HEARTBEAT_GRACE {
            return Err(ENGINE_PROTOCOL_ERROR.into());
        }
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            // EngineChild stops a sidecar that failed to exchange a complete
            // terminal event or handle EOF within the grace window.
            if let Some(status) = status {
                record_stop(&connection, id, &status, false)?;
                return Ok(());
            }
            return Err(ENGINE_PROTOCOL_ERROR.into());
        }
        match rx.recv_timeout(POLL) {
            Ok(Ok(event)) => {
                last_event = Instant::now();
                if terminal.is_some() {
                    return Err(ENGINE_PROTOCOL_ERROR.into());
                }
                match event {
                    EngineEvent::Progress {
                        downloaded_bytes,
                        total_bytes,
                        download_bps,
                        upload_bps,
                        peers,
                        seeders,
                        uploaded_bytes,
                        seeding,
                        piece_map,
                        phase,
                    } => {
                        if status.is_some() {
                            continue;
                        }
                        if selected_bytes.is_some_and(|expected| {
                            total_bytes.is_some_and(|reported| expected != reported)
                        }) || (seeding && seed_seconds == 0)
                        {
                            return Err(ENGINE_PROTOCOL_ERROR.into());
                        }
                        expected_completion =
                            total_bytes.filter(|&total| total == downloaded_bytes);
                        swarm.observe_libtorrent(
                            peers,
                            seeders,
                            upload_bps,
                            uploaded_bytes,
                            swarm::EngineTelemetry::from_report(piece_map, phase),
                        );
                        if !sharing {
                            let update = total_bytes.filter(|&total| total > 0).map(|total| {
                                Aria2ProgressUpdate {
                                    downloaded_bytes,
                                    total_bytes: total,
                                    speed_bps: download_bps as f64,
                                    eta_seconds: None,
                                }
                            });
                            update_torrent_progress(
                                &connection,
                                id,
                                update,
                                downloaded_bytes,
                                &mut speed,
                                &mut gate,
                                "Torrent",
                            )?;
                        }
                        if seeding && !sharing {
                            swarm::record_seeding_started(&connection, id)
                                .map_err(|error| error.to_string())?;
                            sharing = true;
                        }
                    }
                    EngineEvent::PriorityApplied { revision } => {
                        if pending_ack.map(|(wanted, _)| wanted) != Some(revision) {
                            return Err(ENGINE_PROTOCOL_ERROR.into());
                        }
                        pending_ack = None;
                    }
                    end => {
                        terminal = Some(end);
                        stop.take();
                        deadline.get_or_insert_with(|| Instant::now() + PIPE_GRACE);
                    }
                }
            }
            Ok(Err(error)) => return Err(error.into()),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(exit) = child.0.try_wait().map_err(|_| ENGINE_PROTOCOL_ERROR)? {
                    let _ = reader.join();
                    if let Some(status) = status {
                        record_stop(
                            &connection,
                            id,
                            &status,
                            exit.success() && matches!(terminal, Some(EngineEvent::Stopped)),
                        )?;
                        return Ok(());
                    }
                    return match (exit.success(), terminal, expected_completion) {
                        (true, Some(EngineEvent::Done), Some(bytes))
                            if pending_ack.is_none_or(|(revision, _)| revision != 0) =>
                        {
                            complete_torrent_job(&connection, id, destination_dir, bytes)?;
                            Ok(())
                        }
                        (_, Some(EngineEvent::Error), _) => Err(ENGINE_ERROR.into()),
                        _ => Err(ENGINE_PROTOCOL_ERROR.into()),
                    };
                }
                stop.take();
                deadline.get_or_insert_with(|| Instant::now() + PIPE_GRACE);
                thread::sleep(POLL);
            }
        }
    }
}

fn record_stop(connection: &Connection, id: i64, status: &str, clean: bool) -> Result<(), String> {
    if !matches!(status, "paused" | "cancelled") {
        return Ok(());
    }
    let stopped = connection
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    let affected = stopped.execute(
        "UPDATE jobs SET detail=CASE WHEN status='cancelled' THEN
             CASE WHEN cancel_cleanup<>0 THEN 'Cancelada · limpieza segura solicitada' ELSE 'Cancelada · datos torrent conservados' END
             ELSE ?1 END,updated_at=CURRENT_TIMESTAMP WHERE id=?2 AND status=?3",
        params![
            if clean { STOPPED_MESSAGE } else { "En pausa · se comprobarán los archivos antes de reanudar" },
            id, status
        ],
    ).map_err(|error| error.to_string())?;
    if affected != 0 {
        stopped.execute("UPDATE torrent_jobs SET speed_bps=0,eta_seconds=NULL,updated_at=CURRENT_TIMESTAMP WHERE job_id=?1", [id])
            .map_err(|error| error.to_string())?;
    }
    stopped.commit().map_err(|error| error.to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn setup(contents: &str) -> (tempfile::TempDir, PathBuf, PathBuf, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("test.sqlite");
        let executable = dir.path().join("cdm-torrent-engine");
        let connection = Connection::open(&db).unwrap();
        configure_connection(&connection).unwrap();
        crate::db::migrate(&connection).unwrap();
        connection
            .execute(
                "INSERT INTO jobs(id,title,status) VALUES(1,'fixture','queued')",
                [],
            )
            .unwrap();
        connection.execute(
            "INSERT INTO torrent_jobs(job_id,source,source_kind,destination_dir) VALUES(1,?1,'magnet',?2)",
            params!["magnet:?xt=urn:btmh:1220".to_owned() + &"12".repeat(32), dir.path().join("payload").to_str().unwrap()],
        ).unwrap();
        fs::write(
            &executable,
            format!("#!/bin/sh\nset -eu\ntest \"$1\" = run\nIFS= read -r request\n{contents}\n"),
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        (dir, db, executable, connection)
    }

    fn fetch_status(connection: &Connection) -> (String, i64, f64) {
        connection.query_row(
            "SELECT status,downloaded_bytes,speed_bps FROM jobs JOIN torrent_jobs ON id=job_id WHERE id=1",
            [],
            |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
        ).unwrap()
    }

    #[test]
    fn pipe_eof_pauses_without_claiming_completion_then_reopens_and_finishes() {
        let (_dir, db, exe, connection) = setup(
            r#"
resume=$(printf '%s' "$request" | sed -n 's/.*"resume_path":"\([^"]*\)".*/\1/p')
test -n "$resume"
case "$request" in *'"protocol":1'*'"source_kind":"magnet"'*'"file_indices":null'*'"seed_seconds":0'*) ;; *) exit 2 ;; esac
if test -f "$resume"; then
  printf '%s\n' '{"event":"progress","downloaded_bytes":40,"total_bytes":40,"download_bps":0,"upload_bps":0,"seeding":false}' '{"event":"done"}'
else
  printf '%s\n' '{"event":"progress","downloaded_bytes":10,"total_bytes":40,"download_bps":20,"upload_bps":0,"peers":1,"seeding":false}'
  cat >/dev/null
  printf '%s' stopped > "$resume"
  printf '%s\n' '{"event":"stopped"}'
fi
"#,
        );
        let worker = thread::scope(|scope| {
            let worker = scope.spawn(|| run(&db, &exe, 1));
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline && fetch_status(&connection).1 != 10 {
                thread::sleep(Duration::from_millis(20));
            }
            let transferring = fetch_status(&connection).1;
            connection
                .execute("UPDATE jobs SET status='paused' WHERE id=1", [])
                .unwrap();
            let result = worker.join().unwrap();
            assert_eq!(transferring, 10);
            result
        });
        worker.unwrap();
        assert_eq!(fetch_status(&connection), ("paused".into(), 10, 0.0));
        assert_eq!(
            fs::read_to_string(resume_path(db.parent().unwrap(), 1).unwrap()).unwrap(),
            "stopped"
        );

        connection
            .execute("UPDATE jobs SET status='queued' WHERE id=1", [])
            .unwrap();
        run(&db, &exe, 1).unwrap();
        assert_eq!(fetch_status(&connection), ("completed".into(), 40, 0.0));
    }

    #[test]
    fn a_successful_exit_or_premature_done_is_not_completion() {
        for script in ["exit 0", r#"printf '%s\n' '{"event":"done"}'"#] {
            let (_dir, db, exe, connection) = setup(script);
            assert_eq!(run(&db, &exe, 1).unwrap_err(), ENGINE_PROTOCOL_ERROR);
            assert_eq!(fetch_status(&connection).0, "running");
        }
    }

    #[test]
    fn live_priority_reaches_worker_without_pausing_other_selected_files() {
        let (dir, db, exe, mut connection) = setup("exit 1");
        fs::write(&exe, r#"#!/bin/sh
set -eu
IFS= read -r request
if test "$1" = inspect; then
  printf '%s\n' '{"event":"metadata","format":"hybrid","files":[{"index":0,"path":"first.bin","bytes":15},{"index":2,"path":"other.bin","bytes":25}]}'
  exit 0
fi
test "$1" = run
case "$request" in *'"file_indices":[0,2]'*'"file_priorities":{}'*) ;; *) exit 2 ;; esac
printf '%s\n' '{"event":"priority_applied","revision":0}' '{"event":"progress","downloaded_bytes":10,"total_bytes":40,"download_bps":20,"upload_bps":0,"peers":1,"seeding":false}'
IFS= read -r update
case "$update" in *'"command":"set_priorities"'*'"file_priorities":{"2":7}'*'"revision":1'*) ;; *) exit 2 ;; esac
printf '%s\n' '{"event":"priority_applied","revision":1}' '{"event":"progress","downloaded_bytes":40,"total_bytes":40,"download_bps":0,"upload_bps":0,"seeding":false}' '{"event":"done"}'
"#).unwrap();
        let source = dir.path().join("fixture.torrent");
        fs::write(&source, b"fixture").unwrap();
        let source = source.to_str().unwrap();
        connection.execute("UPDATE torrent_jobs SET engine_id='libtorrent',source_kind='file',source=?1,total_bytes=40 WHERE job_id=1", [source]).unwrap();
        let selection =
            files::StoredTorrentSelection::prepare_libtorrent(source, &exe, None).unwrap();
        let fingerprint = selection.fingerprint();
        selection.persist(&connection, 1).unwrap();

        thread::scope(|scope| {
            let worker = scope.spawn(|| run(&db, &exe, 1));
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline && fetch_status(&connection).1 != 10 {
                thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(fetch_status(&connection).1, 10);
            file_priority::save(
                &mut connection,
                1,
                &fingerprint,
                3,
                file_priority::FilePriority::High,
            )
            .unwrap();
            worker.join().unwrap().unwrap();
        });
        assert_eq!(fetch_status(&connection), ("completed".into(), 40, 0.));
    }

    #[test]
    fn refuses_non_plain_resume_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = resume_path(dir.path(), 1).unwrap();
        let target = dir.path().join("outside");
        fs::write(&target, "untouched").unwrap();
        symlink(&target, &path).unwrap();
        assert!(resume_path(dir.path(), 1).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "untouched");
    }
}
