use super::*;

pub(crate) const SQLITE_BUSY_TIMEOUT_MS: u64 = 750;
pub(crate) fn migrate_legacy_database(
    data_dir: &std::path::Path,
) -> std::io::Result<std::path::PathBuf> {
    let legacy_path = data_dir.join("cacatools.sqlite3");
    let current_path = data_dir.join("clear-download-manager.sqlite3");
    let legacy_exists = legacy_path.is_file();
    let current_exists = current_path.is_file();

    if legacy_exists && current_exists {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "both legacy and canonical databases exist; refusing to choose or overwrite either",
        ));
    }
    if current_exists || !legacy_exists {
        return Ok(current_path);
    }

    // The application instance lock is acquired before this migration. Open
    // without CREATE so an invalid or inaccessible legacy path cannot become
    // an empty database and then be mistaken for migrated user data.
    let connection =
        Connection::open_with_flags(&legacy_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(std::io::Error::other)?;
    let (busy, log_pages, checkpointed_pages): (i64, i64, i64) = connection
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .map_err(std::io::Error::other)?;
    if busy != 0 || (log_pages >= 0 && checkpointed_pages < log_pages) {
        return Err(std::io::Error::other(
            "could not checkpoint the legacy database safely",
        ));
    }
    let journal_mode: String = connection
        .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
        .map_err(std::io::Error::other)?;
    if !journal_mode.eq_ignore_ascii_case("delete") {
        return Err(std::io::Error::other(
            "could not close the legacy database journal safely",
        ));
    }
    drop(connection);

    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar_name = legacy_path.as_os_str().to_os_string();
        sidecar_name.push(suffix);
        if std::path::PathBuf::from(sidecar_name).exists() {
            return Err(std::io::Error::other(
                "legacy database sidecar remains after checkpoint; refusing migration",
            ));
        }
    }

    std::fs::rename(&legacy_path, &current_path)?;
    Ok(current_path)
}

pub(crate) fn configure_connection(connection: &Connection) -> rusqlite::Result<()> {
    connection.busy_timeout(Duration::from_millis(SQLITE_BUSY_TIMEOUT_MS))?;
    Ok(())
}

pub(crate) fn migrate(connection: &Connection) -> rusqlite::Result<()> {
    configure_connection(connection)?;
    connection.execute_batch(
        "
        PRAGMA journal_mode=WAL;
        PRAGMA foreign_keys=ON;
        CREATE TABLE IF NOT EXISTS jobs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            detail TEXT NOT NULL DEFAULT '',
            progress REAL NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'queued',
            cancel_cleanup INTEGER NOT NULL DEFAULT 1,
            priority TEXT NOT NULL DEFAULT 'normal' CHECK(priority IN ('high','normal','low')),
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS download_jobs (
            job_id INTEGER PRIMARY KEY,
            url TEXT NOT NULL,
            destination TEXT NOT NULL,
            temp_path TEXT NOT NULL,
            total_bytes INTEGER,
            downloaded_bytes INTEGER NOT NULL DEFAULT 0,
            resumable INTEGER NOT NULL DEFAULT 0,
            error TEXT,
            http_engine_attempts INTEGER NOT NULL DEFAULT 0,
            remote_size INTEGER,
            strong_etag TEXT,
            last_modified TEXT,
            representation_fingerprint TEXT NOT NULL DEFAULT '',
            ownership_generation INTEGER NOT NULL DEFAULT 0,
            ownership_token TEXT NOT NULL DEFAULT '',
            finalization_state TEXT NOT NULL DEFAULT 'none',
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS torrent_jobs (
            job_id INTEGER PRIMARY KEY,
            engine_id TEXT NOT NULL DEFAULT 'aria2' CHECK(engine_id IN ('aria2','libtorrent')),
            source TEXT NOT NULL,
            source_kind TEXT NOT NULL,
            destination_dir TEXT NOT NULL,
            total_bytes INTEGER,
            downloaded_bytes INTEGER NOT NULL DEFAULT 0,
            speed_bps REAL NOT NULL DEFAULT 0,
            eta_seconds INTEGER,
            error TEXT,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS torrent_file_selections (
            job_id INTEGER PRIMARY KEY,
            metadata BLOB NOT NULL CHECK(length(metadata) BETWEEN 1 AND 4194304),
            fingerprint TEXT NOT NULL CHECK(length(fingerprint) = 64),
            selected_indexes TEXT NOT NULL CHECK(length(selected_indexes) BETWEEN 3 AND 5001),
            FOREIGN KEY(job_id) REFERENCES torrent_jobs(job_id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS torrent_file_priorities (
            job_id INTEGER NOT NULL,
            file_index INTEGER NOT NULL CHECK(file_index > 0),
            priority INTEGER NOT NULL CHECK(priority IN (1, 7)),
            PRIMARY KEY(job_id, file_index),
            FOREIGN KEY(job_id) REFERENCES torrent_file_selections(job_id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS torrent_transfer_limits (
            job_id INTEGER PRIMARY KEY,
            max_peers INTEGER CHECK(max_peers BETWEEN 1 AND 256),
            upload_bytes_per_second INTEGER CHECK(upload_bytes_per_second BETWEEN 1024 AND 1073741824 AND upload_bytes_per_second % 1024 = 0),
            download_bytes_per_second INTEGER CHECK(download_bytes_per_second BETWEEN 1024 AND 1073741824 AND download_bytes_per_second % 1024 = 0),
            seed_minutes INTEGER CHECK(seed_minutes BETWEEN 1 AND 1440),
            seed_started_at INTEGER CHECK(seed_started_at >= 0),
            FOREIGN KEY(job_id) REFERENCES torrent_jobs(job_id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS recent_files (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            path TEXT NOT NULL UNIQUE,
            category TEXT NOT NULL DEFAULT 'Archivos',
            kind TEXT NOT NULL DEFAULT 'doc',
            opened_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS download_speed_limits (
            job_id INTEGER PRIMARY KEY,
            bytes_per_second INTEGER NOT NULL DEFAULT 0 CHECK(bytes_per_second >= 0),
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS playlist_batches (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            format TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'queued',
            current_position INTEGER NOT NULL DEFAULT 0,
            priority TEXT NOT NULL DEFAULT 'normal' CHECK(priority IN ('high','normal','low')),
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS playlist_items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            batch_id INTEGER NOT NULL,
            source_id TEXT NOT NULL,
            source_url TEXT NOT NULL DEFAULT '',
            title TEXT NOT NULL DEFAULT '',
            creator TEXT NOT NULL DEFAULT '',
            thumbnail TEXT NOT NULL DEFAULT '',
            duration_label TEXT NOT NULL DEFAULT '',
            position INTEGER NOT NULL,
            status TEXT NOT NULL DEFAULT 'queued',
            progress REAL NOT NULL DEFAULT 0,
            job_id INTEGER,
            output_path TEXT,
            FOREIGN KEY(batch_id) REFERENCES playlist_batches(id) ON DELETE CASCADE,
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE SET NULL
        );
        CREATE TABLE IF NOT EXISTS media_jobs (
            job_id INTEGER PRIMARY KEY,
            source_url TEXT NOT NULL,
            format_selector TEXT NOT NULL,
            output_mode TEXT NOT NULL,
            destination_dir TEXT NOT NULL,
            output_path TEXT,
            thumbnail TEXT NOT NULL DEFAULT '',
            expected_duration_seconds REAL,
            playlist_batch_id INTEGER,
            playlist_item_id INTEGER,
            error TEXT,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE,
            FOREIGN KEY(playlist_batch_id) REFERENCES playlist_batches(id) ON DELETE CASCADE,
            FOREIGN KEY(playlist_item_id) REFERENCES playlist_items(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS saved_links (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            url TEXT NOT NULL UNIQUE,
            tags TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS download_schedules (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            job_id INTEGER,
            action TEXT NOT NULL,
            run_at TEXT NOT NULL,
            repeat_daily INTEGER NOT NULL DEFAULT 0,
            enabled INTEGER NOT NULL DEFAULT 1,
            last_run_at TEXT,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS progress_v2_jobs (
            job_id INTEGER PRIMARY KEY,
            schema_version INTEGER NOT NULL DEFAULT 1,
            attempt INTEGER NOT NULL DEFAULT 0,
            phase TEXT NOT NULL,
            stage TEXT,
            downloaded_bytes INTEGER NOT NULL DEFAULT 0,
            transfer_total INTEGER,
            total_kind TEXT NOT NULL DEFAULT 'unknown',
            progress_kind TEXT NOT NULL DEFAULT 'unavailable',
            final_size INTEGER,
            updated_at_ms INTEGER NOT NULL DEFAULT 0,
            resume_reused_bytes INTEGER NOT NULL DEFAULT 0,
            session_transferred_bytes INTEGER NOT NULL DEFAULT 0,
            snapshot_json TEXT NOT NULL,
            FOREIGN KEY(job_id) REFERENCES jobs(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS progress_v2_batches (
            batch_id INTEGER PRIMARY KEY,
            schema_version INTEGER NOT NULL DEFAULT 1,
            updated_at_ms INTEGER NOT NULL DEFAULT 0,
            snapshot_json TEXT NOT NULL,
            FOREIGN KEY(batch_id) REFERENCES playlist_batches(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_download_schedules_due ON download_schedules(enabled,run_at);
        CREATE INDEX IF NOT EXISTS idx_jobs_status_updated ON jobs(status,updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_download_jobs_url ON download_jobs(url);
        CREATE INDEX IF NOT EXISTS idx_download_speed_limits_updated ON download_speed_limits(updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_recent_files_opened ON recent_files(opened_at DESC);
        CREATE INDEX IF NOT EXISTS idx_playlist_batches_status_updated ON playlist_batches(status,updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_playlist_items_batch_status_position ON playlist_items(batch_id,status,position);
        CREATE INDEX IF NOT EXISTS idx_media_jobs_playlist_batch ON media_jobs(playlist_batch_id,job_id);
        CREATE INDEX IF NOT EXISTS idx_progress_v2_jobs_updated ON progress_v2_jobs(updated_at_ms DESC);
        "
    )?;
    apply_additive_migrations(connection, &[
        "ALTER TABLE playlist_items ADD COLUMN source_url TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE playlist_items ADD COLUMN title TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE playlist_items ADD COLUMN creator TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE playlist_items ADD COLUMN thumbnail TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE playlist_items ADD COLUMN duration_label TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE playlist_items ADD COLUMN job_id INTEGER",
        "ALTER TABLE playlist_items ADD COLUMN output_path TEXT",
        "ALTER TABLE playlist_items ADD COLUMN metadata_url TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE playlist_items ADD COLUMN spotify_url TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE playlist_items ADD COLUMN selected_source_url TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE playlist_items ADD COLUMN resolution_state TEXT NOT NULL DEFAULT 'metadata_imported'",
        "ALTER TABLE playlist_items ADD COLUMN match_score REAL NOT NULL DEFAULT 0",
        "ALTER TABLE playlist_items ADD COLUMN provider_id TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE playlist_items ADD COLUMN last_error TEXT",
        "ALTER TABLE playlist_items ADD COLUMN automatic_retries INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE media_jobs ADD COLUMN exact_choice TEXT",
        "ALTER TABLE media_jobs ADD COLUMN thumbnail TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE media_jobs ADD COLUMN requested_filename TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE media_jobs ADD COLUMN expected_duration_seconds REAL",
        "ALTER TABLE media_jobs ADD COLUMN metadata_url TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE media_jobs ADD COLUMN download_url TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE media_jobs ADD COLUMN provider_id TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE media_jobs ADD COLUMN resolution_state TEXT NOT NULL DEFAULT 'download_queued'",
        "ALTER TABLE media_jobs ADD COLUMN match_score REAL NOT NULL DEFAULT 0",
        "ALTER TABLE download_jobs ADD COLUMN speed_bps REAL NOT NULL DEFAULT 0",
        "ALTER TABLE download_jobs ADD COLUMN eta_seconds INTEGER",
        "ALTER TABLE download_jobs ADD COLUMN http_engine_attempts INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE download_jobs ADD COLUMN referrer TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE download_jobs ADD COLUMN remote_size INTEGER",
        "ALTER TABLE download_jobs ADD COLUMN strong_etag TEXT",
        "ALTER TABLE download_jobs ADD COLUMN last_modified TEXT",
        "ALTER TABLE download_jobs ADD COLUMN representation_fingerprint TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE download_jobs ADD COLUMN ownership_generation INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE download_jobs ADD COLUMN ownership_token TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE download_jobs ADD COLUMN finalization_state TEXT NOT NULL DEFAULT 'none'",
        "ALTER TABLE media_jobs ADD COLUMN downloaded_bytes INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE media_jobs ADD COLUMN total_bytes INTEGER",
        "ALTER TABLE media_jobs ADD COLUMN total_bytes_estimated INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE media_jobs ADD COLUMN speed_bps REAL NOT NULL DEFAULT 0",
        "ALTER TABLE media_jobs ADD COLUMN eta_seconds INTEGER",
        "ALTER TABLE media_jobs ADD COLUMN isrc TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE media_jobs ADD COLUMN album TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE media_jobs ADD COLUMN album_artist TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE media_jobs ADD COLUMN release_date TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE media_jobs ADD COLUMN track_number INTEGER",
        "ALTER TABLE media_jobs ADD COLUMN disc_number INTEGER",
        "ALTER TABLE media_jobs ADD COLUMN explicit INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE media_jobs ADD COLUMN artist TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE torrent_jobs ADD COLUMN engine_id TEXT NOT NULL DEFAULT 'aria2' CHECK(engine_id IN ('aria2','libtorrent'))",
        "ALTER TABLE torrent_transfer_limits ADD COLUMN download_bytes_per_second INTEGER CHECK(download_bytes_per_second BETWEEN 1024 AND 1073741824 AND download_bytes_per_second % 1024 = 0)",
        "ALTER TABLE torrent_transfer_limits ADD COLUMN seed_minutes INTEGER CHECK(seed_minutes BETWEEN 1 AND 1440)",
        "ALTER TABLE torrent_transfer_limits ADD COLUMN seed_started_at INTEGER CHECK(seed_started_at >= 0)",
        "ALTER TABLE jobs ADD COLUMN cancel_cleanup INTEGER NOT NULL DEFAULT 1",
        "ALTER TABLE jobs ADD COLUMN priority TEXT NOT NULL DEFAULT 'normal' CHECK(priority IN ('high','normal','low'))",
        "ALTER TABLE playlist_batches ADD COLUMN priority TEXT NOT NULL DEFAULT 'normal' CHECK(priority IN ('high','normal','low'))",
        "ALTER TABLE jobs ADD COLUMN completed_at_ms INTEGER",
        "ALTER TABLE playlist_batches ADD COLUMN completed_at_ms INTEGER",
    ])?;
    connection.execute_batch(
        "UPDATE jobs
            SET completed_at_ms=CAST(strftime('%s',updated_at) AS INTEGER)*1000
          WHERE status='completed' AND completed_at_ms IS NULL;
         UPDATE playlist_batches
            SET completed_at_ms=CAST(strftime('%s',updated_at) AS INTEGER)*1000
          WHERE status='completed' AND completed_at_ms IS NULL;
         UPDATE playlist_batches
            SET completed_at_ms=COALESCE(
                (SELECT MAX(jobs.completed_at_ms)
                   FROM playlist_items pi
                   LEFT JOIN jobs ON jobs.id=pi.job_id
                  WHERE pi.batch_id=playlist_batches.id),
                CAST(strftime('%s',updated_at) AS INTEGER)*1000)
          WHERE completed_at_ms IS NULL
            AND EXISTS (SELECT 1 FROM playlist_items WHERE batch_id=playlist_batches.id)
            AND NOT EXISTS (SELECT 1 FROM playlist_items WHERE batch_id=playlist_batches.id AND status<>'completed');
         CREATE TRIGGER IF NOT EXISTS jobs_capture_completion_time
         AFTER UPDATE OF status ON jobs
         WHEN NEW.status='completed' AND OLD.status<>'completed'
         BEGIN
            UPDATE jobs
               SET completed_at_ms=CAST((julianday('now')-2440587.5)*86400000 AS INTEGER)
             WHERE id=NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS jobs_clear_completion_time
         AFTER UPDATE OF status ON jobs
         WHEN NEW.status<>'completed' AND OLD.status='completed'
         BEGIN
            UPDATE jobs SET completed_at_ms=NULL WHERE id=NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS jobs_capture_inserted_completion_time
         AFTER INSERT ON jobs
         WHEN NEW.status='completed' AND NEW.completed_at_ms IS NULL
         BEGIN
            UPDATE jobs
               SET completed_at_ms=CAST((julianday('now')-2440587.5)*86400000 AS INTEGER)
             WHERE id=NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS playlist_batches_capture_completion_time
         AFTER UPDATE OF status ON playlist_batches
         WHEN NEW.status='completed' AND OLD.status<>'completed'
         BEGIN
            UPDATE playlist_batches
               SET completed_at_ms=CAST((julianday('now')-2440587.5)*86400000 AS INTEGER)
             WHERE id=NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS playlist_batches_clear_completion_time
         AFTER UPDATE OF status ON playlist_batches
         WHEN NEW.status<>'completed' AND OLD.status='completed'
         BEGIN
            UPDATE playlist_batches SET completed_at_ms=NULL WHERE id=NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS playlist_batches_capture_inserted_completion_time
         AFTER INSERT ON playlist_batches
         WHEN NEW.status='completed' AND NEW.completed_at_ms IS NULL
         BEGIN
            UPDATE playlist_batches
               SET completed_at_ms=CAST((julianday('now')-2440587.5)*86400000 AS INTEGER)
             WHERE id=NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS playlist_items_capture_batch_completion_time
         AFTER UPDATE OF status ON playlist_items
         WHEN NEW.status='completed' AND OLD.status<>'completed'
           AND NOT EXISTS (SELECT 1 FROM playlist_items WHERE batch_id=NEW.batch_id AND status<>'completed')
         BEGIN
            UPDATE playlist_batches
               SET completed_at_ms=CAST((julianday('now')-2440587.5)*86400000 AS INTEGER)
             WHERE id=NEW.batch_id;
         END;
         CREATE TRIGGER IF NOT EXISTS playlist_items_clear_batch_completion_time
         AFTER UPDATE OF status ON playlist_items
         WHEN NEW.status<>'completed' AND OLD.status='completed'
         BEGIN
            UPDATE playlist_batches SET completed_at_ms=NULL WHERE id=NEW.batch_id;
         END;
         CREATE TRIGGER IF NOT EXISTS playlist_items_capture_inserted_batch_completion_time
         AFTER INSERT ON playlist_items
         WHEN NEW.status='completed'
           AND NOT EXISTS (SELECT 1 FROM playlist_items WHERE batch_id=NEW.batch_id AND status<>'completed')
         BEGIN
            UPDATE playlist_batches
               SET completed_at_ms=COALESCE(completed_at_ms,CAST((julianday('now')-2440587.5)*86400000 AS INTEGER))
             WHERE id=NEW.batch_id;
         END;
         CREATE TRIGGER IF NOT EXISTS playlist_items_clear_inserted_batch_completion_time
         AFTER INSERT ON playlist_items
         WHEN NEW.status<>'completed'
         BEGIN
            UPDATE playlist_batches SET completed_at_ms=NULL WHERE id=NEW.batch_id;
         END;
         CREATE INDEX IF NOT EXISTS idx_playlist_items_job ON playlist_items(job_id);",
    )?;
    crate::initialize_media_finalizations(connection)?;
    crate::recover_moved_media_outputs(connection)?;
    let resume_interrupted =
        crate::downloads::read_download_behavior_settings(connection).resume_interrupted_downloads;
    let (recovered_status, recovered_detail) = if resume_interrupted {
        ("queued", "Recuperada tras reiniciar la aplicación")
    } else {
        (
            "paused",
            "Interrumpida · reanudación automática desactivada",
        )
    };
    let recovery = connection.unchecked_transaction()?;
    recovery.execute(
        "UPDATE torrent_jobs SET speed_bps=0,eta_seconds=NULL
         WHERE job_id IN (SELECT id FROM jobs WHERE status='running')",
        [],
    )?;
    recovery.execute(
        "UPDATE jobs SET status=?1,detail=?2 WHERE status='running'",
        rusqlite::params![recovered_status, recovered_detail],
    )?;
    recovery.execute(
        "UPDATE playlist_items SET status=?1 WHERE status='running'",
        rusqlite::params![recovered_status],
    )?;
    recovery.execute(
        "UPDATE playlist_batches SET status=?1,updated_at=CURRENT_TIMESTAMP WHERE status='running'",
        rusqlite::params![recovered_status],
    )?;
    recovery.commit()?;
    Ok(())
}

fn apply_additive_migrations(connection: &Connection, statements: &[&str]) -> rusqlite::Result<()> {
    let transaction = connection.unchecked_transaction()?;
    for statement in statements {
        match transaction.execute(statement, []) {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(error, Some(message)))
                if error.code == rusqlite::ErrorCode::Unknown
                    && message.starts_with("duplicate column name:") => {}
            Err(error) => return Err(error),
        }
    }
    transaction.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::OpenOptions,
        time::{SystemTime, UNIX_EPOCH},
    };

    struct DisposableDatabase(std::path::PathBuf);

    impl DisposableDatabase {
        fn create(label: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "cdm-sqlite-{label}-{}-{nonce}.sqlite",
                std::process::id()
            ));
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .expect("create unique disposable database file");
            Self(path)
        }
    }

    impl Drop for DisposableDatabase {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn migrates_legacy_database_without_losing_rows() {
        let directory = tempfile::tempdir().expect("temporary data directory");
        let legacy_path = directory.path().join("cacatools.sqlite3");
        {
            let connection = Connection::open(&legacy_path).expect("legacy database");
            connection
                .execute_batch(
                    "PRAGMA journal_mode=WAL;
                     CREATE TABLE preserved(id INTEGER PRIMARY KEY, value TEXT NOT NULL);
                     INSERT INTO preserved(id, value) VALUES(7, 'existing download history');",
                )
                .expect("populate v1.0.0 database");
        }

        let migrated_path =
            migrate_legacy_database(directory.path()).expect("migrate the v1.0.0 database");
        assert_eq!(
            migrated_path.file_name().and_then(|name| name.to_str()),
            Some("clear-download-manager.sqlite3")
        );
        assert!(
            !legacy_path.exists(),
            "old database name is removed after atomic rename"
        );
        let connection = Connection::open(&migrated_path).expect("open migrated database");
        let value: String = connection
            .query_row("SELECT value FROM preserved WHERE id=7", [], |row| {
                row.get(0)
            })
            .expect("existing row remains readable");
        assert_eq!(value, "existing download history");
        drop(connection);
        assert_eq!(
            migrate_legacy_database(directory.path()).expect("second startup uses canonical file"),
            migrated_path
        );
    }

    #[test]
    fn migration_refuses_conflicting_database_files() {
        let directory = tempfile::tempdir().expect("temporary data directory");
        let legacy_path = directory.path().join("cacatools.sqlite3");
        let current_path = directory.path().join("clear-download-manager.sqlite3");
        for (path, value) in [(&legacy_path, "legacy"), (&current_path, "canonical")] {
            let connection = Connection::open(path).expect("database file");
            connection
                .execute_batch("CREATE TABLE preserved(value TEXT NOT NULL);")
                .expect("table schema");
            connection
                .execute("INSERT INTO preserved(value) VALUES(?1)", [value])
                .expect("database contents");
        }

        assert!(
            migrate_legacy_database(directory.path()).is_err(),
            "ambiguous profiles must not choose a database silently"
        );
        assert!(legacy_path.exists());
        assert!(current_path.exists());
        let legacy = Connection::open(&legacy_path).expect("legacy database remains openable");
        let old_value: String = legacy
            .query_row("SELECT value FROM preserved", [], |row| row.get(0))
            .expect("legacy row remains readable");
        assert_eq!(old_value, "legacy");
        let current = Connection::open(&current_path).expect("current database remains openable");
        let current_value: String = current
            .query_row("SELECT value FROM preserved", [], |row| row.get(0))
            .expect("current row remains readable");
        assert_eq!(current_value, "canonical");
    }
    #[test]
    fn additive_migrations_ignore_only_duplicate_columns() {
        let connection = Connection::open_in_memory().expect("in-memory SQLite connection");
        connection
            .execute_batch("CREATE TABLE jobs(id INTEGER PRIMARY KEY, status TEXT NOT NULL);")
            .expect("legacy jobs table");

        apply_additive_migrations(
            &connection,
            &[
                "ALTER TABLE jobs ADD COLUMN status TEXT NOT NULL DEFAULT ''",
                "ALTER TABLE jobs ADD COLUMN detail TEXT NOT NULL DEFAULT ''",
            ],
        )
        .expect("duplicate columns should be tolerated");

        let invalid = apply_additive_migrations(
            &connection,
            &[
                "ALTER TABLE jobs ADD COLUMN transient TEXT",
                "ALTER TABLE missing_table ADD COLUMN detail TEXT",
            ],
        );
        assert!(
            invalid.is_err(),
            "unexpected migration failures must propagate"
        );

        let transient_column_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('jobs') WHERE name='transient'",
                [],
                |row| row.get(0),
            )
            .expect("transient column query");
        assert_eq!(transient_column_count, 0, "failed migration must roll back");

        let detail_column_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('jobs') WHERE name='detail'",
                [],
                |row| row.get(0),
            )
            .expect("detail column query");
        assert_eq!(detail_column_count, 1);
    }

    #[test]
    fn exact_media_choice_is_nullable_for_existing_jobs_and_persists_across_migration() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection).unwrap();
        connection
            .execute(
                "INSERT INTO jobs(title,detail,status) VALUES('fixture','','queued')",
                [],
            )
            .unwrap();
        let id = connection.last_insert_rowid();
        connection.execute("INSERT INTO media_jobs(job_id,source_url,format_selector,output_mode,destination_dir) VALUES(?1,'https://example.com/video','best','video_mp4','fixture')",[id]).unwrap();
        let initial: Option<String> = connection
            .query_row(
                "SELECT exact_choice FROM media_jobs WHERE job_id=?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(initial.is_none());
        connection
            .execute(
                "UPDATE media_jobs SET exact_choice='test-fixture' WHERE job_id=?1",
                [id],
            )
            .unwrap();
        migrate(&connection).unwrap();
        let persisted: Option<String> = connection
            .query_row(
                "SELECT exact_choice FROM media_jobs WHERE job_id=?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(persisted.as_deref(), Some("test-fixture"));
    }

    #[test]
    fn schema_migration_is_idempotent_and_foreign_keys_are_clean() {
        let connection = Connection::open_in_memory().expect("in-memory SQLite connection");

        migrate(&connection).expect("initial schema migration");
        migrate(&connection).expect("repeated schema migration");

        let foreign_keys_enabled: i64 = connection
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .expect("foreign key pragma");
        assert_eq!(foreign_keys_enabled, 1);

        let violations: i64 = connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .expect("foreign key check");
        assert_eq!(violations, 0);
    }

    #[test]
    fn completion_timestamps_follow_job_and_playlist_status_transitions() {
        let connection = Connection::open_in_memory().expect("in-memory SQLite connection");
        migrate(&connection).expect("schema migration");

        connection
            .execute(
                "INSERT INTO jobs(title,detail,status) VALUES ('fixture','','queued')",
                [],
            )
            .expect("queued fixture job");
        let job_id = connection.last_insert_rowid();
        connection
            .execute("UPDATE jobs SET status='completed' WHERE id=?1", [job_id])
            .expect("complete fixture job");
        let job_completed_at: i64 = connection
            .query_row(
                "SELECT completed_at_ms FROM jobs WHERE id=?1",
                [job_id],
                |row| row.get(0),
            )
            .expect("job completion timestamp");
        assert!(job_completed_at > 0);

        connection
            .execute("UPDATE jobs SET status='queued' WHERE id=?1", [job_id])
            .expect("requeue fixture job");
        let cleared_job_timestamp: Option<i64> = connection
            .query_row(
                "SELECT completed_at_ms FROM jobs WHERE id=?1",
                [job_id],
                |row| row.get(0),
            )
            .expect("cleared job completion timestamp");
        assert_eq!(cleared_job_timestamp, None);

        connection
            .execute(
                "INSERT INTO playlist_batches(title,format,status) VALUES ('fixture','video','queued')",
                [],
            )
            .expect("queued fixture playlist");
        let batch_id = connection.last_insert_rowid();
        connection
            .execute(
                "UPDATE playlist_batches SET status='completed' WHERE id=?1",
                [batch_id],
            )
            .expect("complete fixture playlist");
        let batch_completed_at: i64 = connection
            .query_row(
                "SELECT completed_at_ms FROM playlist_batches WHERE id=?1",
                [batch_id],
                |row| row.get(0),
            )
            .expect("playlist completion timestamp");
        assert!(batch_completed_at > 0);

        connection
            .execute(
                "UPDATE playlist_batches SET status='running' WHERE id=?1",
                [batch_id],
            )
            .expect("resume fixture playlist");
        let cleared_batch_timestamp: Option<i64> = connection
            .query_row(
                "SELECT completed_at_ms FROM playlist_batches WHERE id=?1",
                [batch_id],
                |row| row.get(0),
            )
            .expect("cleared playlist completion timestamp");
        assert_eq!(cleared_batch_timestamp, None);

        connection
            .execute(
                "INSERT INTO playlist_batches(title,format,status) VALUES ('items fixture','video','running')",
                [],
            )
            .expect("playlist fixture with child items");
        let item_batch_id = connection.last_insert_rowid();
        connection
            .execute(
                "INSERT INTO playlist_items(batch_id,source_id,position,status) VALUES (?1,'first',1,'queued'),(?1,'second',2,'queued')",
                [item_batch_id],
            )
            .expect("queued child items");
        connection
            .execute(
                "UPDATE playlist_items SET status='completed' WHERE batch_id=?1 AND position=1",
                [item_batch_id],
            )
            .expect("complete first child item");
        let premature_batch_timestamp: Option<i64> = connection
            .query_row(
                "SELECT completed_at_ms FROM playlist_batches WHERE id=?1",
                [item_batch_id],
                |row| row.get(0),
            )
            .expect("batch remains incomplete");
        assert_eq!(premature_batch_timestamp, None);
        connection
            .execute(
                "UPDATE playlist_items SET status='completed' WHERE batch_id=?1 AND position=2",
                [item_batch_id],
            )
            .expect("complete final child item");
        let item_derived_batch_timestamp: i64 = connection
            .query_row(
                "SELECT completed_at_ms FROM playlist_batches WHERE id=?1",
                [item_batch_id],
                |row| row.get(0),
            )
            .expect("completion timestamp from child items");
        assert!(item_derived_batch_timestamp > 0);
    }

    #[test]
    fn migrates_populated_pre_additive_file_database_idempotently() {
        let fixture = DisposableDatabase::create("legacy");
        let connection = Connection::open(&fixture.0).expect("open disposable fixture");
        connection
            .execute_batch(include_str!("fixtures/legacy-pre-additive.sql"))
            .expect("create historical schema and synthetic records");

        migrate(&connection).expect("upgrade populated legacy database");
        migrate(&connection).expect("repeat upgrade without duplicate-column failure");

        let legacy_url: String = connection
            .query_row(
                "SELECT spotify_url FROM playlist_items WHERE id=1",
                [],
                |row| row.get(0),
            )
            .expect("legacy Spotify marker survives migration");
        assert_eq!(
            legacy_url,
            "https://open.spotify.com/track/synthetic-legacy"
        );

        let columns: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('playlist_items') WHERE name IN ('metadata_url','provider_id','resolution_state','spotify_url')",
                [],
                |row| row.get(0),
            )
            .expect("historical and additive columns");
        assert_eq!(columns, 4);

        let rows: i64 = connection
            .query_row("SELECT COUNT(*) FROM jobs WHERE id=7", [], |row| row.get(0))
            .expect("synthetic job remains");
        assert_eq!(rows, 1);

        let violations: i64 = connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .expect("foreign-key check after upgrade");
        assert_eq!(violations, 0);
    }
}
