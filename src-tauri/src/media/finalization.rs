use crate::{move_file_no_replace, recent_kind_from_path, unique_destination};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

/// The intent is committed independently BEFORE the atomic filesystem move.
/// A crash can leave a staged source or a published destination, but never a
/// completed database record without its media path. The digest binds
/// recovery to the actual validated bytes, not just the filename or size.
pub(crate) fn initialize_media_finalizations(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS media_finalizations (
            job_id INTEGER PRIMARY KEY,
            source_path TEXT NOT NULL,
            destination_path TEXT NOT NULL,
            size_bytes INTEGER NOT NULL CHECK(size_bytes > 0),
            sha256 TEXT NOT NULL CHECK(length(sha256) = 64),
            FOREIGN KEY(job_id) REFERENCES media_jobs(job_id) ON DELETE CASCADE
        );",
    )
}

#[derive(Debug)]
struct Finalization {
    source: PathBuf,
    destination: PathBuf,
    size: i64,
    digest: String,
}

fn path_text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| "La ruta de finalización no es representable".into())
}

fn media_root(connection: &Connection, id: i64) -> Result<PathBuf, String> {
    connection
        .query_row(
            "SELECT destination_dir FROM media_jobs WHERE job_id=?1",
            params![id],
            |row| Ok(PathBuf::from(row.get::<_, String>(0)?)),
        )
        .map_err(|error| error.to_string())
}

pub(crate) fn media_staging_directory(root: &Path, id: i64) -> PathBuf {
    root.join(".cdm-work").join(id.to_string())
}

fn validate_paths(root: &Path, id: i64, intent: &Finalization) -> Result<(), String> {
    let work = media_staging_directory(root, id);
    let source_parent = intent.source.parent();
    if !root.is_absolute()
        || intent.destination.parent() != Some(root)
        || !source_parent.is_some_and(|parent| parent.starts_with(&work))
        || intent
            .source
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
        || intent
            .destination
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err("Ruta de finalización multimedia fuera del directorio de la tarea".into());
    }
    // A symlink inside the staging tree must not cause a move from elsewhere.
    if path_exists(&intent.source)? {
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        let work = work.canonicalize().map_err(|error| error.to_string())?;
        let source = intent
            .source
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if work != media_staging_directory(&root, id) || !source.starts_with(&work) {
            return Err("La salida multimedia contiene una ruta temporal insegura".into());
        }
    }
    Ok(())
}

fn path_exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

fn fingerprint(path: &Path, sync: bool) -> Result<(i64, String), String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err("La salida multimedia no es un archivo regular no vacío".into());
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(sync)
        .open(path)
        .map_err(|error| error.to_string())?;
    if sync {
        file.sync_all().map_err(|error| error.to_string())?;
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    let mut size = 0_i64;
    loop {
        let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        size = size
            .checked_add(read as i64)
            .ok_or("Archivo demasiado grande")?;
        hasher.update(&buffer[..read]);
    }
    if size != i64::try_from(metadata.len()).map_err(|_| "Archivo demasiado grande")? {
        return Err("El archivo multimedia cambió durante su validación".into());
    }
    Ok((size, format!("{:x}", hasher.finalize())))
}

#[cfg(unix)]
fn sync_parent(path: &Path) -> Result<(), String> {
    fs::File::open(path.parent().ok_or("Ruta sin directorio")?)
        .and_then(|file| file.sync_all())
        .map_err(|error| error.to_string())
}

#[cfg(not(unix))]
fn sync_parent(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn load_intent(connection: &Connection, id: i64) -> Result<Option<Finalization>, String> {
    connection
        .query_row(
            "SELECT source_path,destination_path,size_bytes,sha256 FROM media_finalizations WHERE job_id=?1",
            params![id],
            |row| {
                Ok(Finalization {
                    source: PathBuf::from(row.get::<_, String>(0)?),
                    destination: PathBuf::from(row.get::<_, String>(1)?),
                    size: row.get(2)?,
                    digest: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(|error| error.to_string())
}

fn require_running(connection: &Connection, id: i64) -> Result<(), String> {
    let status = connection
        .query_row("SELECT status FROM jobs WHERE id=?1", params![id], |row| {
            row.get::<_, String>(0)
        })
        .map_err(|error| error.to_string())?;
    if status != "running" {
        return Err("media_job_stopped".into());
    }
    Ok(())
}

fn record_intent(
    connection: &Connection,
    id: i64,
    source: &Path,
    root: &Path,
) -> Result<Finalization, String> {
    // This journal is the recovery authority if the next filesystem
    // operation succeeds but the process loses power before its DB commit.
    connection
        .pragma_update(None, "synchronous", "FULL")
        .map_err(|error| error.to_string())?;
    // yt-dlp's reported output is canonicalized by the worker. On Windows
    // that may use a verbatim path while the configured destination uses a
    // normal drive path. Persist the source under the configured root, but
    // prove that the canonical source is really inside this job's stage.
    if !fs::symlink_metadata(source)
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("La salida validada no es un archivo regular".into());
    }
    let work = media_staging_directory(root, id);
    let canonical_work = work.canonicalize().map_err(|error| error.to_string())?;
    let canonical_source = source.canonicalize().map_err(|error| error.to_string())?;
    let relative = canonical_source
        .strip_prefix(&canonical_work)
        .map_err(|_| "La salida validada no pertenece a la tarea")?;
    let source = work.join(relative);
    let filename = source
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or("Nombre multimedia no válido")?;
    let mut intent = Finalization {
        source: source.clone(),
        destination: unique_destination(root, filename),
        size: 0,
        digest: String::new(),
    };
    validate_paths(root, id, &intent)?;
    (intent.size, intent.digest) = fingerprint(&source, true)?;
    sync_parent(&source)?;
    let changed = connection
        .execute(
            "INSERT INTO media_finalizations(job_id,source_path,destination_path,size_bytes,sha256)
         SELECT ?1,?2,?3,?4,?5 WHERE EXISTS (SELECT 1 FROM jobs WHERE id=?1 AND status='running')",
            params![
                id,
                path_text(&source)?,
                path_text(&intent.destination)?,
                intent.size,
                intent.digest
            ],
        )
        .map_err(|error| error.to_string())?;
    if changed != 1 {
        return Err("media_job_stopped".into());
    }
    Ok(intent)
}

fn verify_intent(path: &Path, intent: &Finalization) -> Result<(), String> {
    let (size, digest) = fingerprint(path, false)?;
    if size != intent.size || digest != intent.digest {
        return Err("La salida multimedia pendiente no coincide con los bytes validados; archivo conservado".into());
    }
    Ok(())
}

fn commit_completion(
    tx: &Transaction<'_>,
    id: i64,
    intent: &Finalization,
    origin_available: bool,
) -> Result<(), String> {
    let output = path_text(&intent.destination)?;
    let filename = intent
        .destination
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or("Nombre final no válido")?;
    let changed = tx.execute(
        "UPDATE jobs SET status='completed',progress=100,detail=?2,updated_at=CURRENT_TIMESTAMP WHERE id=?1 AND status IN ('running','queued','failed')",
        params![id, crate::downloads::origin::completion_detail("Completada", origin_available)],
    ).map_err(|error| error.to_string())?;
    if changed != 1 {
        return Err("media_job_stopped".into());
    }
    let changed = tx.execute(
        "UPDATE media_jobs SET output_path=?1,downloaded_bytes=?2,total_bytes=?2,total_bytes_estimated=0,speed_bps=0,eta_seconds=0,error=NULL,resolution_state='completed',updated_at=CURRENT_TIMESTAMP WHERE job_id=?3",
        params![output,intent.size,id],
    ).map_err(|error| error.to_string())?;
    if changed != 1 {
        return Err("La tarea no tiene un registro multimedia finalizable".into());
    }
    tx.execute(
        "UPDATE playlist_items SET status='completed',progress=100,output_path=?1,last_error=NULL,resolution_state='completed' WHERE job_id=?2",
        params![output,id],
    ).map_err(|error| error.to_string())?;
    tx.execute(
        "UPDATE playlist_batches SET status='completed',updated_at=CURRENT_TIMESTAMP
         WHERE id IN (SELECT batch_id FROM playlist_items WHERE job_id=?1)
         AND status NOT IN ('paused','cancelled') AND NOT EXISTS (
            SELECT 1 FROM playlist_items WHERE batch_id=playlist_batches.id AND status<>'completed'
         )",
        params![id],
    )
    .map_err(|error| error.to_string())?;
    tx.execute(
        "INSERT INTO recent_files(name,path,category,kind,opened_at) VALUES(?1,?2,'Multimedia',?3,CURRENT_TIMESTAMP)
         ON CONFLICT(path) DO UPDATE SET name=excluded.name,category=excluded.category,kind=excluded.kind,opened_at=CURRENT_TIMESTAMP",
        params![filename,output,recent_kind_from_path(&intent.destination)],
    ).map_err(|error| error.to_string())?;
    tx.execute(
        "DELETE FROM media_finalizations WHERE job_id=?1",
        params![id],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

/// Complete an already-published file after a crash. No filesystem writes or
/// content adoption are attempted unless the staging source is absent and the
/// destination has exactly the recorded validated bytes.
fn recover_moved(connection: &Connection, id: i64, intent: &Finalization) -> Result<bool, String> {
    if path_exists(&intent.source)? {
        return Ok(false);
    }
    verify_intent(&intent.destination, intent)?;
    sync_parent(&intent.destination)?;
    let tx = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    commit_completion(
        &tx,
        id,
        intent,
        crate::downloads::origin::check_recovered_download(&intent.destination),
    )?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(true)
}

/// Resume finalization before any new extractor/network work. If the file was
/// moved, recover its database state; otherwise attempt a no-clobber publish.
pub(crate) fn finish_pending_media_output(
    connection: &Connection,
    id: i64,
) -> Result<Option<u64>, String> {
    let Some(intent) = load_intent(connection, id)? else {
        return Ok(None);
    };
    finish_intent(connection, id, intent, true).map(Some)
}

fn finish_intent(
    connection: &Connection,
    id: i64,
    mut intent: Finalization,
    recovering: bool,
) -> Result<u64, String> {
    connection
        .pragma_update(None, "synchronous", "FULL")
        .map_err(|error| error.to_string())?;
    require_running(connection, id)?;
    let root = media_root(connection, id)?;
    validate_paths(&root, id, &intent)?;
    if recovering {
        if recover_moved(connection, id, &intent)? {
            return Ok(intent.size as u64);
        }
        verify_intent(&intent.source, &intent)?;
    }
    let origin_marked = crate::downloads::origin::mark_staged_download(&intent.source);
    for _ in 0..32 {
        let tx = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
            .map_err(|error| error.to_string())?;
        require_running(&tx, id)?;
        match move_file_no_replace(&intent.source, &intent.destination) {
            Ok(()) => {
                let metadata =
                    fs::symlink_metadata(&intent.destination).map_err(|error| error.to_string())?;
                if !metadata.is_file() || metadata.len() != intent.size as u64 {
                    return Err("La salida publicada no coincide con el tamaño validado; archivo conservado".into());
                }
                sync_parent(&intent.source)?;
                sync_parent(&intent.destination)?;
                let origin_available = origin_marked
                    && crate::downloads::origin::check_recovered_download(&intent.destination);
                commit_completion(&tx, id, &intent, origin_available)?;
                tx.commit().map_err(|error| error.to_string())?;
                return Ok(intent.size as u64);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                // Roll back the transaction, leave the source intact, and
                // persist the new candidate before another attempt.
                drop(tx);
                let name = intent
                    .source
                    .file_name()
                    .and_then(|value| value.to_str())
                    .ok_or("Nombre multimedia no válido")?;
                let next = unique_destination(&root, name);
                if next == intent.destination {
                    return Err(
                        "No se encontró un nombre final libre; archivo temporal conservado".into(),
                    );
                }
                intent.destination = next;
                connection
                    .execute(
                        "UPDATE media_finalizations SET destination_path=?1 WHERE job_id=?2",
                        params![path_text(&intent.destination)?, id],
                    )
                    .map_err(|error| error.to_string())?;
            }
            Err(error) => {
                return Err(format!(
                "No se pudo publicar el archivo multimedia sin reemplazar otros archivos: {error}"
            ))
            }
        }
    }
    Err("Demasiadas colisiones de nombres; archivo multimedia temporal conservado".into())
}

pub(crate) fn finalize_media_output(
    connection: &Connection,
    id: i64,
    source: &Path,
    root: &Path,
) -> Result<u64, String> {
    let intent = record_intent(connection, id, source, root)?;
    finish_intent(connection, id, intent, false)
}

/// Called at startup before interrupted 'running' jobs are reset. Respect
/// explicit paused/cancelled jobs. A damaged or missing artifact cannot
/// prevent startup: leave its intent intact for diagnosis/retry.
pub(crate) fn recover_moved_media_outputs(connection: &Connection) -> rusqlite::Result<()> {
    let ids = connection.prepare(
        "SELECT f.job_id FROM media_finalizations f JOIN jobs j ON j.id=f.job_id WHERE j.status IN ('running','queued','failed')"
    )?.query_map([], |row| row.get::<_,i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        let result = (|| -> Result<(), String> {
            if let Some(intent) = load_intent(connection, id)? {
                let root = media_root(connection, id)?;
                validate_paths(&root, id, &intent)?;
                recover_moved(connection, id, &intent)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            eprintln!("No se pudo recuperar la finalización multimedia {id}: {error}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};
    use std::thread;
    use std::time::Duration;

    fn open(path: &Path) -> Connection {
        let connection = Connection::open(path).unwrap();
        connection.busy_timeout(Duration::from_secs(10)).unwrap();
        connection
    }

    fn setup() -> (tempfile::TempDir, PathBuf, Connection) {
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join("test.sqlite");
        let connection = open(&db);
        crate::migrate(&connection).unwrap();
        (root, db, connection)
    }

    fn fixture(connection: &Connection, root: &Path, id: i64, bytes: &[u8]) -> PathBuf {
        connection.execute("INSERT INTO jobs(id,title,status,progress) VALUES(?1,'Synthetic video','running',99)", params![id]).unwrap();
        connection.execute("INSERT INTO playlist_batches(id,title,format,status) VALUES(?1,'Synthetic batch','mp4','running')",params![id]).unwrap();
        connection.execute("INSERT INTO playlist_items(id,job_id,batch_id,source_id,position,status) VALUES(?1,?1,?1,'fixture',1,'running')",params![id]).unwrap();
        connection.execute("INSERT INTO media_jobs(job_id,source_url,format_selector,output_mode,destination_dir,playlist_batch_id,playlist_item_id) VALUES(?1,'https://example.invalid/video','best','video_mp4',?2,?1,?1)", params![id,path_text(root).unwrap()]).unwrap();
        let staging = media_staging_directory(root, id);
        fs::create_dir_all(&staging).unwrap();
        let source = staging.join("video.mp4");
        fs::write(&source, bytes).unwrap();
        source
    }

    fn status(connection: &Connection, id: i64) -> String {
        connection
            .query_row("SELECT status FROM jobs WHERE id=?1", params![id], |row| {
                row.get(0)
            })
            .unwrap()
    }

    fn output(connection: &Connection, id: i64) -> Option<PathBuf> {
        connection
            .query_row(
                "SELECT output_path FROM media_jobs WHERE job_id=?1",
                params![id],
                |row| row.get::<_, Option<String>>(0),
            )
            .unwrap()
            .map(PathBuf::from)
    }

    fn assert_complete(connection: &Connection, id: i64, bytes: &[u8]) -> PathBuf {
        let path = output(connection, id).unwrap();
        #[cfg(windows)]
        assert!(crate::downloads::origin::check_recovered_download(&path));
        assert_eq!(status(connection, id), "completed");
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let media: (i64,i64,String) = connection.query_row(
            "SELECT downloaded_bytes,total_bytes,resolution_state FROM media_jobs WHERE job_id=?1",params![id],
            |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
        assert_eq!(
            media,
            (
                bytes.len() as i64,
                bytes.len() as i64,
                "completed".to_string()
            )
        );
        let playlist: (String, String) = connection
            .query_row(
                "SELECT status,output_path FROM playlist_items WHERE job_id=?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            playlist,
            (
                "completed".to_string(),
                path_text(&path).unwrap().to_string()
            )
        );
        assert_eq!(
            connection
                .query_row::<String, _, _>(
                    "SELECT status FROM playlist_batches WHERE id=?1",
                    params![id],
                    |row| row.get(0)
                )
                .unwrap(),
            "completed"
        );
        assert_eq!(
            connection
                .query_row::<i64, _, _>(
                    "SELECT COUNT(*) FROM recent_files WHERE path=?1",
                    params![path_text(&path).unwrap()],
                    |row| row.get(0)
                )
                .unwrap(),
            1
        );
        assert!(load_intent(connection, id).unwrap().is_none());
        path
    }

    #[test]
    fn concurrent_same_name_jobs_never_overwrite_each_other_or_existing_file() {
        let (temp, db, connection) = setup();
        let root = temp.path();
        fs::write(root.join("video.mp4"), b"existing").unwrap();
        let sources: Vec<_> = (1..=4)
            .map(|id| fixture(&connection, root, id, &[id as u8; 127]))
            .collect();
        let barrier = Arc::new(Barrier::new(4));
        let workers: Vec<_> = sources
            .into_iter()
            .enumerate()
            .map(|(index, source)| {
                let root = root.to_owned();
                let db = db.clone();
                let barrier = Arc::clone(&barrier);
                let id = index as i64 + 1;
                thread::spawn(move || {
                    let connection = open(&db);
                    let result = record_intent(&connection, id, &source, &root);
                    // Every writer must finish selecting the same candidate before
                    // any of them publishes it, reproducing the original race.
                    barrier.wait();
                    let intent = result.unwrap();
                    assert_eq!(intent.destination, root.join("video (2).mp4"));
                    assert_eq!(
                        finish_pending_media_output(&connection, id).unwrap(),
                        Some(127)
                    );
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        let mut published = std::collections::HashSet::new();
        for id in 1..=4 {
            assert!(published.insert(assert_complete(&connection, id, &[id as u8; 127])));
        }
        assert_eq!(fs::read(root.join("video.mp4")).unwrap(), b"existing");
        assert_eq!(published.len(), 4);
    }

    #[test]
    fn failure_after_move_rolls_back_database_then_recovers_idempotently() {
        for table in ["media_jobs", "playlist_items", "recent_files"] {
            let (temp, db, connection) = setup();
            let bytes = b"verified synthetic media";
            let source = fixture(&connection, temp.path(), 1, bytes);
            let operation = if table == "recent_files" {
                "INSERT"
            } else {
                "UPDATE"
            };
            connection.execute_batch(&format!(
                "CREATE TRIGGER injected_failure BEFORE {operation} ON {table} BEGIN SELECT RAISE(ABORT,'injected write failure'); END;"
            )).unwrap();
            assert!(finalize_media_output(&connection, 1, &source, temp.path()).is_err());
            assert_eq!(status(&connection, 1), "running");
            assert!(output(&connection, 1).is_none());
            assert!(load_intent(&connection, 1).unwrap().is_some());
            assert!(!source.exists());
            assert_eq!(fs::read(temp.path().join("video.mp4")).unwrap(), bytes);
            drop(connection);
            let reopened = open(&db);
            reopened
                .execute_batch("DROP TRIGGER injected_failure;")
                .unwrap();
            crate::migrate(&reopened).unwrap();
            crate::migrate(&reopened).unwrap();
            assert_complete(&reopened, 1, bytes);
        }
    }

    #[test]
    fn pre_move_intent_does_not_adopt_existing_file_even_with_identical_bytes() {
        let (temp, _, connection) = setup();
        let source = fixture(&connection, temp.path(), 1, b"same bytes");
        let intent = record_intent(&connection, 1, &source, temp.path()).unwrap();
        fs::write(&intent.destination, b"same bytes").unwrap();
        recover_moved_media_outputs(&connection).unwrap();
        assert_eq!(status(&connection, 1), "running");
        assert!(source.exists());
        finish_pending_media_output(&connection, 1).unwrap();
        assert_ne!(
            assert_complete(&connection, 1, b"same bytes"),
            intent.destination
        );
        assert_eq!(fs::read(intent.destination).unwrap(), b"same bytes");
    }

    #[test]
    fn corrupt_published_output_is_not_recovered_by_filename_or_size() {
        let (temp, _, connection) = setup();
        let source = fixture(&connection, temp.path(), 1, b"authentic");
        let intent = record_intent(&connection, 1, &source, temp.path()).unwrap();
        move_file_no_replace(&source, &intent.destination).unwrap();
        fs::write(&intent.destination, b"corrupted").unwrap();
        recover_moved_media_outputs(&connection).unwrap();
        assert_eq!(status(&connection, 1), "running");
        assert!(output(&connection, 1).is_none());
        assert!(load_intent(&connection, 1).unwrap().is_some());
        assert_eq!(fs::read(intent.destination).unwrap(), b"corrupted");
    }

    #[test]
    fn canonical_reported_source_is_rebased_to_configured_root() {
        let (temp, _, connection) = setup();
        let source = fixture(&connection, temp.path(), 1, b"verified");
        let canonical = source.canonicalize().unwrap();
        finalize_media_output(&connection, 1, &canonical, temp.path()).unwrap();
        assert_complete(&connection, 1, b"verified");
    }

    #[test]
    fn pause_or_cancel_wins_before_publish_and_staged_file_is_preserved() {
        for stopped in ["paused", "cancelled"] {
            let (temp, _, connection) = setup();
            let source = fixture(&connection, temp.path(), 1, b"stopped");
            let intent = record_intent(&connection, 1, &source, temp.path()).unwrap();
            connection
                .execute("UPDATE jobs SET status=?1 WHERE id=1", params![stopped])
                .unwrap();
            assert!(finish_pending_media_output(&connection, 1).is_err());
            recover_moved_media_outputs(&connection).unwrap();
            assert_eq!(status(&connection, 1), stopped);
            assert!(!intent.destination.exists());
            assert_eq!(fs::read(source).unwrap(), b"stopped");
        }
    }
}
