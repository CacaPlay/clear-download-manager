use super::parse_aria2_byte_value;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::process::Command;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const SWARM_SAMPLE_TTL: Duration = Duration::from_secs(6);
const MAX_PEERS: u32 = 256;
const MAX_LIMIT_BPS: u32 = 1024 * 1024 * 1024;

static LIVE_SWARMS: LazyLock<Mutex<HashMap<i64, (Instant, SwarmSample)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EngineTelemetry {
    piece_map: Option<String>,
    phase: Option<String>,
}

impl EngineTelemetry {
    pub(super) fn from_report(piece_map: Option<String>, phase: Option<String>) -> Self {
        Self {
            piece_map: piece_map.filter(|map| {
                !map.is_empty() && map.len() <= 96 && map.bytes().all(|b| matches!(b, b'0'..=b'2'))
            }),
            phase: phase.filter(|phase| {
                matches!(
                    phase.as_str(),
                    "metadata" | "checking" | "finished" | "receiving" | "no_peers" | "waiting"
                )
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SwarmSample {
    connections: Option<u32>,
    seeders: Option<u32>,
    upload_bytes_per_second: Option<u64>,
    uploaded_bytes: Option<u64>,
    #[serde(flatten)]
    telemetry: EngineTelemetry,
}

fn parse_swarm_sample(line: &str) -> Option<SwarmSample> {
    // aria2 1.37 emits one detailed [#gid ...] group when one job is active.
    // The aggregate DL/UL prefix and short multi-job readouts aren't samples.
    let start = line.rfind("[#")?;
    let group = line.get(start + 2..)?.split_once(']')?.0;
    let mut tokens = group.split_ascii_whitespace();
    let gid = tokens.next()?;
    if gid.len() != 6 || !gid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut connections = None;
    let mut seeders = None;
    let mut upload_bytes_per_second = None;
    let mut uploaded_bytes = None;
    for token in tokens {
        if let Some(value) = token.strip_prefix("CN:") {
            connections = value.parse::<u32>().ok();
        } else if let Some(value) = token.strip_prefix("SD:") {
            seeders = value.parse::<u32>().ok();
        } else if let Some(value) = token.strip_prefix("UL:") {
            if let Some((speed, total)) = value.split_once('(') {
                upload_bytes_per_second = parse_aria2_byte_value(speed);
                uploaded_bytes = total.strip_suffix(')').and_then(parse_aria2_byte_value);
            } else {
                upload_bytes_per_second = parse_aria2_byte_value(value);
            }
        }
    }
    Some(SwarmSample {
        connections,
        // SD differentiates the live BT registry from a web/download group.
        seeders: Some(seeders?),
        upload_bytes_per_second,
        uploaded_bytes,
        telemetry: EngineTelemetry::default(),
    })
}

pub(super) struct ActiveSwarm(i64);

impl ActiveSwarm {
    pub(super) fn begin(id: i64) -> Self {
        let lease = Self(id);
        lease.clear();
        lease
    }

    pub(super) fn observe(&self, line: &str) {
        if let Some(sample) = parse_swarm_sample(line) {
            self.save_sample(sample);
        }
    }

    pub(super) fn observe_libtorrent(
        &self,
        connections: Option<u32>,
        seeders: Option<u32>,
        upload_bps: u64,
        uploaded_bytes: Option<u64>,
        telemetry: EngineTelemetry,
    ) {
        self.save_sample(SwarmSample {
            connections,
            seeders,
            upload_bytes_per_second: Some(upload_bps),
            uploaded_bytes,
            telemetry,
        });
    }

    fn save_sample(&self, sample: SwarmSample) {
        if let Ok(mut samples) = LIVE_SWARMS.lock() {
            samples.insert(self.0, (Instant::now(), sample));
        }
    }

    fn clear(&self) {
        if let Ok(mut samples) = LIVE_SWARMS.lock() {
            samples.remove(&self.0);
        }
    }
}

impl Drop for ActiveSwarm {
    fn drop(&mut self) {
        self.clear();
    }
}

pub(crate) fn torrent_wait_stage(id: i64) -> Option<&'static str> {
    let sample = fresh_swarm(id)?;
    match sample.telemetry.phase.as_deref()? {
        "metadata" => Some("Obteniendo metadatos"),
        "checking" => Some("Validando"),
        "no_peers" => Some("Buscando pares"),
        "waiting" => Some("Pares conectados"),
        _ => None,
    }
}

fn fresh_swarm(id: i64) -> Option<SwarmSample> {
    let samples = LIVE_SWARMS.lock().ok()?;
    let (observed_at, sample) = samples.get(&id)?;
    (observed_at.elapsed() <= SWARM_SAMPLE_TTL).then(|| sample.clone())
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TorrentTransferLimits {
    max_peers: Option<u32>,
    upload_bytes_per_second: Option<u32>,
    download_bytes_per_second: Option<u32>,
    seed_minutes: Option<u32>,
}

impl TorrentTransferLimits {
    fn validate(self) -> Result<Self, String> {
        if self
            .max_peers
            .is_some_and(|value| !(1..=MAX_PEERS).contains(&value))
            || [self.upload_bytes_per_second, self.download_bytes_per_second]
                .into_iter()
                .flatten()
                .any(|value| {
                    !(1024..=MAX_LIMIT_BPS).contains(&value) || !value.is_multiple_of(1024)
                })
            || self
                .seed_minutes
                .is_some_and(|value| !(1..=1440).contains(&value))
        {
            return Err("torrent_limits_invalid".into());
        }
        Ok(self)
    }

    pub(super) fn effective_download_limit(self, app_download_limit: Option<u64>) -> Option<u64> {
        [
            self.download_bytes_per_second.map(u64::from),
            app_download_limit,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(super) fn max_peers(self) -> Option<u32> {
        self.max_peers
    }

    pub(super) fn upload_limit(self) -> Option<u32> {
        self.upload_bytes_per_second
    }

    pub(super) fn apply(self, command: &mut Command, app_download_limit: Option<u64>) {
        if let Some(limit) = self.effective_download_limit(app_download_limit) {
            command.arg(format!("--max-download-limit={limit}"));
        }
        if let Some(max_peers) = self.max_peers {
            command.arg(format!("--bt-max-peers={max_peers}"));
        }
        if let Some(upload_limit) = self.upload_bytes_per_second {
            command.arg(format!("--max-upload-limit={upload_limit}"));
        }
    }
}

pub(super) fn read_transfer_limits(
    connection: &Connection,
    id: i64,
) -> Result<TorrentTransferLimits, String> {
    let limits = connection
        .query_row(
            "SELECT max_peers,upload_bytes_per_second,download_bytes_per_second,seed_minutes FROM torrent_transfer_limits WHERE job_id=?1",
            [id],
            |row| {
                Ok(TorrentTransferLimits {
                    max_peers: row.get(0)?,
                    upload_bytes_per_second: row.get(1)?,
                    download_bytes_per_second: row.get(2)?,
                    seed_minutes: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    limits.validate()
}

pub(crate) fn save_transfer_limits(
    connection: &Connection,
    id: i64,
    settings: TorrentTransferLimits,
) -> Result<TorrentTransferLimits, String> {
    let settings = settings.validate()?;
    let changed = connection
        .execute(
            "INSERT INTO torrent_transfer_limits(job_id,max_peers,upload_bytes_per_second,download_bytes_per_second,seed_minutes)
         SELECT torrent_jobs.job_id,?2,?3,?4,?5 FROM torrent_jobs JOIN jobs ON jobs.id=torrent_jobs.job_id
         WHERE torrent_jobs.job_id=?1 AND jobs.status IN ('queued','running','paused','failed')
         ON CONFLICT(job_id) DO UPDATE SET max_peers=excluded.max_peers,
           upload_bytes_per_second=excluded.upload_bytes_per_second,
           download_bytes_per_second=excluded.download_bytes_per_second,
           seed_started_at=CASE WHEN torrent_transfer_limits.seed_minutes IS excluded.seed_minutes
                              THEN torrent_transfer_limits.seed_started_at ELSE NULL END,
           seed_minutes=excluded.seed_minutes",
            params![id, settings.max_peers, settings.upload_bytes_per_second, settings.download_bytes_per_second, settings.seed_minutes],
        )
        .map_err(|error| error.to_string())?;
    if changed == 0 {
        return Err("torrent_limits_unavailable".into());
    }
    Ok(settings)
}

pub(crate) const SEEDING_DETAIL: &str = "Compartiendo torrent";

pub(super) fn seed_remaining_seconds(connection: &Connection, id: i64) -> rusqlite::Result<i64> {
    let seconds = connection.query_row(
        "SELECT COALESCE(seed_minutes * 60 - MIN(seed_minutes * 60, MAX(0, unixepoch() - COALESCE(seed_started_at, unixepoch()))), 0)
           FROM torrent_transfer_limits WHERE job_id=?1",
        [id], |row| row.get(0),
    ).optional()?;
    Ok(seconds.unwrap_or(0))
}

pub(super) fn is_seed_sample(line: &str) -> bool {
    let Some(group) = line
        .rsplit_once("[#")
        .and_then(|(_, suffix)| suffix.split_once(']').map(|pair| pair.0))
    else {
        return false;
    };
    let mut tokens = group.split_ascii_whitespace();
    let Some(gid) = tokens.next() else {
        return false;
    };
    gid.len() == 6
        && gid.bytes().all(|byte| byte.is_ascii_hexdigit())
        && tokens
            .next()
            .and_then(|token| token.strip_prefix("SEED("))
            .and_then(|token| token.strip_suffix(')'))
            .and_then(|value| value.parse::<f64>().ok())
            .is_some_and(|ratio| ratio.is_finite() && ratio >= 0.0)
}

pub(super) fn record_seeding_started(connection: &Connection, id: i64) -> rusqlite::Result<()> {
    let tx = connection.unchecked_transaction()?;
    if tx.execute("UPDATE jobs SET detail=?1,progress=100,updated_at=CURRENT_TIMESTAMP WHERE id=?2 AND status='running'",
        params![SEEDING_DETAIL, id])? != 0 {
        tx.execute("UPDATE torrent_transfer_limits SET seed_started_at=COALESCE(seed_started_at, unixepoch()) WHERE job_id=?1 AND seed_minutes IS NOT NULL", [id])?;
        tx.execute("UPDATE torrent_jobs SET speed_bps=0,eta_seconds=0,downloaded_bytes=COALESCE(total_bytes,downloaded_bytes) WHERE job_id=?1", [id])?;
    }
    tx.commit()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TorrentTransferDetails {
    status: String,
    swarm: Option<SwarmSample>,
    limits: TorrentTransferLimits,
}

pub(crate) fn transfer_details(
    connection: &Connection,
    id: i64,
) -> Result<TorrentTransferDetails, String> {
    let status: String = connection
        .query_row(
            "SELECT jobs.status FROM jobs JOIN torrent_jobs ON torrent_jobs.job_id=jobs.id
             WHERE jobs.id=?1 AND jobs.status <> 'deleting'",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .ok_or("torrent_not_found")?;
    let swarm = if status == "running" {
        fresh_swarm(id)
    } else {
        None
    };
    Ok(TorrentTransferDetails {
        status,
        swarm,
        limits: read_transfer_limits(connection, id)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pinned_aria2_bt_readout_without_inventing_missing_information() {
        assert_eq!(
            parse_swarm_sample(
                "[#2089b0 400KiB/32MiB(1%) CN:4 SD:2 DL:120KiB UL:0B(512KiB) ETA:4m]"
            ),
            Some(SwarmSample {
                connections: Some(4),
                seeders: Some(2),
                upload_bytes_per_second: Some(0),
                uploaded_bytes: Some(524_288),
                telemetry: EngineTelemetry::default(),
            })
        );
        assert_eq!(
            parse_swarm_sample("[#2089b0 SEED(1.0) CN:0 SD:0]"),
            Some(SwarmSample {
                connections: Some(0),
                seeders: Some(0),
                upload_bytes_per_second: None,
                uploaded_bytes: None,
                telemetry: EngineTelemetry::default(),
            })
        );
        assert_eq!(parse_swarm_sample("[#2089b0 0B/0B CN:1 DL:0B]"), None);
        assert_eq!(
            parse_swarm_sample("[DL:1KiB UL:2KiB][#2089b0 1KiB/2KiB]"),
            None
        );
        assert_eq!(parse_swarm_sample("not aria2 [#zzzzzz CN:1 SD:2]"), None);
    }

    #[test]
    fn drops_samples_on_worker_stop_and_ignores_stale_data() {
        let id = i64::MAX;
        let active = ActiveSwarm::begin(id);
        active.observe("[#2089b0 CN:1 SD:0]");
        assert!(fresh_swarm(id).is_some());
        LIVE_SWARMS.lock().unwrap().get_mut(&id).unwrap().0 = Instant::now()
            .checked_sub(SWARM_SAMPLE_TTL + Duration::from_secs(1))
            .unwrap();
        assert!(fresh_swarm(id).is_none());
        active.observe("[#2089b0 CN:1 SD:0]");
        drop(active);
        assert!(fresh_swarm(id).is_none());
    }

    #[test]
    fn limits_persist_only_for_torrents_and_map_to_numeric_aria2_options() {
        let connection = Connection::open_in_memory().unwrap();
        crate::db::migrate(&connection).unwrap();
        connection
            .execute("INSERT INTO jobs(id,title,detail,status) VALUES(1,'Example','','paused'), (2,'Not torrent','','paused')", [])
            .unwrap();
        connection
            .execute("INSERT INTO torrent_jobs(job_id,source,source_kind,destination_dir) VALUES(1,'fixture','file','downloads')", [])
            .unwrap();
        let settings = TorrentTransferLimits {
            max_peers: Some(42),
            upload_bytes_per_second: Some(131_072),
            download_bytes_per_second: Some(262_144),
            seed_minutes: Some(10),
        };
        assert!(save_transfer_limits(&connection, 2, settings).is_err());
        assert!(save_transfer_limits(
            &connection,
            1,
            TorrentTransferLimits {
                max_peers: Some(0),
                ..settings
            }
        )
        .is_err());
        assert_eq!(
            save_transfer_limits(&connection, 1, settings).unwrap(),
            settings
        );
        assert_eq!(read_transfer_limits(&connection, 1).unwrap(), settings);
        assert_eq!(seed_remaining_seconds(&connection, 1).unwrap(), 600);
        connection
            .execute("UPDATE jobs SET status='running' WHERE id=1", [])
            .unwrap();
        record_seeding_started(&connection, 1).unwrap();
        connection
            .execute(
                "UPDATE torrent_transfer_limits SET seed_started_at=unixepoch()-601 WHERE job_id=1",
                [],
            )
            .unwrap();
        assert_eq!(seed_remaining_seconds(&connection, 1).unwrap(), 0);
        assert!(is_seed_sample("[#2089b0 SEED(0.0) CN:0 SD:0]"));
        assert!(!is_seed_sample("[#2089b0 400KiB/32MiB(1%) CN:4 SD:2]"));
        connection
            .execute("UPDATE jobs SET status='paused' WHERE id=1", [])
            .unwrap();
        save_transfer_limits(&connection, 1, settings).unwrap();
        assert_eq!(seed_remaining_seconds(&connection, 1).unwrap(), 0);
        assert!(transfer_details(&connection, 2).is_err());
        let details = transfer_details(&connection, 1).unwrap();
        assert_eq!(details.status, "paused");
        assert_eq!(details.limits, settings);
        assert!(details.swarm.is_none());
        let mut command = Command::new("aria2c");
        settings.apply(&mut command, Some(196_608));
        let flags: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert_eq!(
            flags,
            [
                "--max-download-limit=196608",
                "--bt-max-peers=42",
                "--max-upload-limit=131072"
            ]
        );
        assert_eq!(
            save_transfer_limits(&connection, 1, TorrentTransferLimits::default()).unwrap(),
            TorrentTransferLimits::default()
        );
        let mut command = Command::new("aria2c");
        read_transfer_limits(&connection, 1)
            .unwrap()
            .apply(&mut command, None);
        assert_eq!(command.get_args().len(), 0);
        connection
            .execute("UPDATE jobs SET status='completed' WHERE id=1", [])
            .unwrap();
        assert!(save_transfer_limits(&connection, 1, settings).is_err());
        connection
            .execute("DELETE FROM jobs WHERE id=1", [])
            .unwrap();
        let remaining: u32 = connection
            .query_row("SELECT COUNT(*) FROM torrent_transfer_limits", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(remaining, 0);
    }
}
