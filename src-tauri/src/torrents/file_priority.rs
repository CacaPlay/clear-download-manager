use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FilePriority {
    Low,
    #[default]
    Normal,
    High,
}

impl FilePriority {
    fn value(self) -> u8 {
        match self {
            Self::Low => 1,
            Self::Normal => 4,
            Self::High => 7,
        }
    }
}

pub(super) fn read(
    connection: &Connection,
    id: i64,
) -> Result<BTreeMap<u32, FilePriority>, String> {
    let mut query = connection.prepare(
        "SELECT file_index,priority FROM torrent_file_priorities WHERE job_id=?1 ORDER BY file_index"
    ).map_err(|error| error.to_string())?;
    let entries = query
        .query_map([id], |row| {
            let index: u32 = row.get(0)?;
            let priority = match row.get::<_, u8>(1)? {
                1 => FilePriority::Low,
                7 => FilePriority::High,
                _ => return Err(rusqlite::Error::InvalidQuery),
            };
            Ok((index, priority))
        })
        .map_err(|error| error.to_string())?;
    entries
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())
}

// Map UI indices to the ordinal libtorrent uses. Retain only existing
// selected files; an old priority on an unselected file does not select it.
pub(super) fn wire(configured: BTreeMap<u32, FilePriority>, selected: &[u32]) -> BTreeMap<u32, u8> {
    configured
        .into_iter()
        .filter_map(|(index, priority)| {
            if selected.binary_search(&index).is_ok() {
                Some((index.checked_sub(1)?, priority.value()))
            } else {
                None
            }
        })
        .collect()
}

pub(crate) fn save(
    connection: &mut Connection,
    id: i64,
    fingerprint: &str,
    index: u32,
    priority: FilePriority,
) -> Result<(), String> {
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| "torrent_storage_unavailable")?;
    let (stored_fingerprint, selected): (String, String) = tx
        .query_row(
            "SELECT selection.fingerprint,selection.selected_indexes
         FROM torrent_file_selections AS selection
         JOIN torrent_jobs ON torrent_jobs.job_id=selection.job_id
         JOIN jobs ON jobs.id=selection.job_id
         WHERE selection.job_id=?1 AND torrent_jobs.engine_id='libtorrent'
           AND torrent_jobs.source_kind='file' AND (jobs.status IN ('queued','paused','failed')
             OR (jobs.status='running' AND jobs.progress < 100))",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| "torrent_storage_unavailable")?
        .ok_or("torrent_file_priority_unavailable")?;
    if fingerprint != stored_fingerprint {
        return Err("torrent_selection_source_changed".into());
    }
    let selected: Vec<u32> =
        serde_json::from_str(&selected).map_err(|_| "torrent_selection_invalid")?;
    if index == 0 || selected.binary_search(&index).is_err() {
        return Err("torrent_selection_invalid".into());
    }
    if priority == FilePriority::Normal {
        tx.execute(
            "DELETE FROM torrent_file_priorities WHERE job_id=?1 AND file_index=?2",
            params![id, index],
        )
        .map_err(|_| "torrent_storage_unavailable")?;
    } else {
        tx.execute(
            "INSERT INTO torrent_file_priorities(job_id,file_index,priority) VALUES(?1,?2,?3)
             ON CONFLICT(job_id,file_index) DO UPDATE SET priority=excluded.priority",
            params![id, index, priority.value()],
        )
        .map_err(|_| "torrent_storage_unavailable")?;
    }
    tx.commit()
        .map_err(|_| "torrent_storage_unavailable".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priorities_cannot_reenable_an_unselected_file() {
        let configured = BTreeMap::from([(1, FilePriority::Low), (3, FilePriority::High)]);
        assert_eq!(wire(configured, &[2, 3]), BTreeMap::from([(2, 7)]));
    }

    #[test]
    fn crash_recovery_discards_stale_rate_not_partial_progress() {
        let temp = tempfile::NamedTempFile::new().unwrap();
        let connection = Connection::open(temp.path()).unwrap();
        crate::db::migrate(&connection).unwrap();
        connection
            .execute(
                "INSERT INTO jobs(id,title,status,progress) VALUES(5,'fixture','running',26)",
                [],
            )
            .unwrap();
        connection.execute("INSERT INTO torrent_jobs(job_id,engine_id,source,source_kind,destination_dir,downloaded_bytes,speed_bps,eta_seconds) VALUES(5,'libtorrent','fixture','file','fixture',26,777,33)", []).unwrap();
        let resume = crate::downloads::read_download_behavior_settings(&connection)
            .resume_interrupted_downloads;
        drop(connection);
        let restarted = Connection::open(temp.path()).unwrap();
        crate::db::migrate(&restarted).unwrap();
        let state = restarted.query_row(
            "SELECT jobs.status,jobs.progress,downloaded_bytes,speed_bps,eta_seconds FROM jobs JOIN torrent_jobs ON jobs.id=job_id WHERE id=5",
            [], |r| Ok((r.get::<_,String>(0)?,r.get::<_,f64>(1)?,r.get::<_,i64>(2)?,r.get::<_,f64>(3)?,r.get::<_,Option<i64>>(4)?))
        ).unwrap();
        assert_eq!(
            state,
            (
                if resume { "queued" } else { "paused" }.into(),
                26.,
                26,
                0.,
                None
            )
        );
    }

    #[test]
    fn live_priority_keeps_selection_and_download_counters() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&conn).unwrap();
        conn.execute(
            "INSERT INTO jobs(id,title,status,progress) VALUES(5,'fixture','running',26)",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO torrent_jobs(job_id,engine_id,source,source_kind,destination_dir,downloaded_bytes) VALUES(5,'libtorrent','fixture','file','fixture',26)", []).unwrap();
        conn.execute(
            "INSERT INTO torrent_file_selections VALUES(5,?1,?2,'[1,3]')",
            params![&b"abc"[..], "a".repeat(64)],
        )
        .unwrap();
        save(&mut conn, 5, &"a".repeat(64), 3, FilePriority::High).unwrap();
        assert_eq!(
            read(&conn, 5).unwrap(),
            BTreeMap::from([(3, FilePriority::High)])
        );
        assert!(save(&mut conn, 5, &"a".repeat(64), 2, FilePriority::Low).is_err());
        assert!(save(&mut conn, 5, &"b".repeat(64), 1, FilePriority::Low).is_err());
        assert_eq!(
            conn.query_row(
                "SELECT downloaded_bytes FROM torrent_jobs WHERE job_id=5",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            26
        );
        assert_eq!(
            conn.query_row(
                "SELECT selected_indexes FROM torrent_file_selections WHERE job_id=5",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "[1,3]"
        );
        save(&mut conn, 5, &"a".repeat(64), 3, FilePriority::Normal).unwrap();
        assert!(read(&conn, 5).unwrap().is_empty());
    }
}
