// Read-only: never starts aria2, fetches peers, or announces to trackers.
use super::file_priority::{self, FilePriority};
use super::files::{
    inspect_snapshot, is_v2_metadata, read_metadata, tracker_source_entries, validated_metadata,
    verify_v2_snapshot, StoredTorrentSelection, TorrentFileEntry,
};
use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use std::collections::BTreeMap;
use std::{collections::HashSet, fmt::Write, fs, path::Path};
use url::Url;

const MAX_TRACKER_ENDPOINTS: usize = 128;
const MAX_TRACKER_URI: usize = 8192;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TorrentManifestDetails {
    files_status: &'static str,
    files: Vec<ManifestFile>,
    tracker_status: &'static str,
    trackers: Vec<TrackerEndpoint>,
    metadata_source: &'static str,
    selection_fingerprint: Option<String>,
    priority_fingerprint: Option<String>,
    verification_available: bool,
}

#[derive(Serialize)]
struct ManifestFile {
    #[serde(flatten)]
    file: TorrentFileEntry,
    selected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<FilePriority>,
}

#[derive(Debug, PartialEq, Eq, Hash, Serialize)]
struct TrackerEndpoint {
    endpoint: String,
    tier: usize,
}

fn tracker_endpoint(tier: usize, value: &[u8]) -> Option<TrackerEndpoint> {
    if value.len() > MAX_TRACKER_URI {
        return None;
    }
    let url = Url::parse(std::str::from_utf8(value).ok()?.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https" | "udp") {
        return None;
    }
    // Paths, queries, fragments and userinfo can contain tracker passkeys.
    let mut endpoint = format!("{}://{}", url.scheme(), url.host()?);
    if let Some(port) = url.port() {
        write!(endpoint, ":{port}").ok()?;
    }
    Some(TrackerEndpoint { endpoint, tier })
}

fn visible_trackers<'a>(entries: impl Iterator<Item = (usize, &'a [u8])>) -> Vec<TrackerEndpoint> {
    let mut seen = HashSet::new();
    entries
        .filter_map(|(tier, uri)| tracker_endpoint(tier, uri))
        .filter(|row| seen.insert((row.tier, row.endpoint.clone())))
        .take(MAX_TRACKER_ENDPOINTS)
        .collect()
}

// aria2 1.37 uses the first recognized lowercase 'xt=urn:btih:' parameter.
fn magnet_info_hash(url: &Url) -> Option<[u8; 20]> {
    url.query_pairs()
        .filter(|(name, _)| name == "xt")
        .filter_map(|(_, value)| decode_info_hash(value.strip_prefix("urn:btih:")?))
        .next()
}

fn decode_info_hash(value: &str) -> Option<[u8; 20]> {
    if !super::valid_btih_hash(value) {
        return None;
    }
    let mut output = [0u8; 20];
    if value.len() == 40 {
        for (index, destination) in output.iter_mut().enumerate() {
            *destination = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).ok()?;
        }
    } else {
        let mut bits = 0usize;
        for byte in value.bytes() {
            let digit = match byte.to_ascii_uppercase() {
                digit @ b'A'..=b'Z' => digit - b'A',
                digit @ b'2'..=b'7' => digit - b'2' + 26,
                _ => return None,
            };
            for shift in (0..5).rev() {
                output[bits / 8] |= ((digit >> shift) & 1) << (7 - bits % 8);
                bits += 1;
            }
        }
    }
    Some(output)
}

fn expected_filename(hash: &[u8; 20]) -> String {
    let mut name = String::with_capacity(48);
    for byte in hash {
        let _ = write!(name, "{byte:02x}");
    }
    name.push_str(".torrent");
    name
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x0400 != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &fs::Metadata) -> bool {
    false
}

pub(super) fn is_plain_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|info| info.is_file() && !is_reparse_point(&info))
}

pub(super) fn is_plain_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|info| info.is_dir() && !is_reparse_point(&info))
}

impl TorrentManifestDetails {
    fn new(source: &'static str) -> Self {
        Self {
            files_status: "unavailable",
            files: Vec::new(),
            tracker_status: "unavailable",
            trackers: Vec::new(),
            metadata_source: source,
            selection_fingerprint: None,
            priority_fingerprint: None,
            verification_available: false,
        }
    }

    fn set_files(&mut self, files: Vec<TorrentFileEntry>, indexes: Option<&[u32]>) {
        self.files_status = "available";
        self.files = files
            .into_iter()
            .map(|file| ManifestFile {
                selected: indexes.is_none_or(|indexes| indexes.binary_search(&file.index).is_ok()),
                file,
                priority: None,
            })
            .collect();
    }

    fn load_file(&mut self, bytes: &[u8], indexes: Option<&[u32]>) {
        match validated_metadata(bytes) {
            Ok(metadata) => {
                self.trackers = visible_trackers(metadata.announce_tiers());
                self.tracker_status = "available";
                self.set_files(metadata.files, indexes);
            }
            Err("torrent_preview_unsupported") => self.files_status = "unsupported",
            Err(_) => {}
        }
    }

    fn load_magnet(&mut self, source: &str, destination: &Path, active: bool) {
        let Ok(url) = Url::parse(source) else {
            return;
        };
        if url.scheme() != "magnet" || source.len() > 8192 {
            return;
        }

        // Tracker fields outside 'info' are not hash-authenticated. Read them only
        // from the original magnet which aria2 was given, never the saved manifest.
        let pairs = url.query_pairs().filter(|(key, _)| key == "tr");
        let owned_pairs: Vec<_> = pairs.map(|(_, value)| value).collect();
        self.trackers = visible_trackers(
            owned_pairs
                .iter()
                .enumerate()
                .map(|(index, value)| (index + 1, value.as_bytes())),
        );
        self.tracker_status = "available";

        let Some(expected) = magnet_info_hash(&url) else {
            self.files_status = "unsupported";
            return;
        };
        if !destination.is_absolute() {
            return;
        }
        let path = destination.join(expected_filename(&expected));
        let pending = if active { "pending" } else { "unavailable" };
        if !is_plain_directory(destination) || !is_plain_file(&path) {
            self.files_status = pending;
            return;
        }
        match read_metadata(&path).and_then(|bytes| {
            let metadata = validated_metadata(&bytes)?;
            // BitTorrent v1 hashes the exact bencoded info bytes, not the
            // whole .torrent and not a normalized re-encoding.
            if digest(&SHA1_FOR_LEGACY_USE_ONLY, metadata.raw_info).as_ref() != expected {
                return Err("torrent_preview_invalid".into());
            }
            Ok(metadata.files)
        }) {
            Ok(files) => self.set_files(files, None),
            Err(error) if error == "torrent_preview_unsupported" => {
                self.files_status = "unsupported";
            }
            // aria2 writes in place. A concurrently read partial file may
            // temporarily be invalid until the next explicit refresh.
            Err(_) => self.files_status = pending,
        }
    }
}

pub(crate) struct ManifestInput {
    source: String,
    kind: String,
    destination: String,
    status: String,
    selection: Option<StoredTorrentSelection>,
    engine: Option<std::path::PathBuf>,
    priorities: Option<BTreeMap<u32, FilePriority>>,
}

#[cfg(test)]
pub(crate) fn manifest_input(connection: &Connection, id: i64) -> Result<ManifestInput, String> {
    manifest_input_for_engine(connection, id, None)
}

pub(crate) fn manifest_input_for_engine(
    connection: &Connection,
    id: i64,
    engine: Option<std::path::PathBuf>,
) -> Result<ManifestInput, String> {
    let (source, kind, destination, status, engine_id): (String, String, String, String, String) = connection
        .query_row(
            "SELECT torrent_jobs.source,torrent_jobs.source_kind,torrent_jobs.destination_dir,jobs.status,torrent_jobs.engine_id
             FROM torrent_jobs JOIN jobs ON jobs.id=torrent_jobs.job_id
             WHERE jobs.id=?1 AND jobs.status <> 'deleting'",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .optional()
        .map_err(|_| "torrent_storage_unavailable")?
        .ok_or("torrent_not_found")?;
    let engine =
        engine.filter(|path| engine_id == "libtorrent" && super::engine::is_libtorrent(path));
    let selection = if let Some(engine) = engine.as_deref() {
        StoredTorrentSelection::load_libtorrent(connection, id, engine)
    } else if engine_id == "aria2" {
        StoredTorrentSelection::load(connection, id)
    } else {
        Ok(None)
    }
    .map_err(|_| "torrent_preview_unavailable")?;
    let priorities = if engine.is_some() && selection.is_some() {
        Some(file_priority::read(connection, id)?)
    } else {
        None
    };
    Ok(ManifestInput {
        source,
        kind,
        destination,
        status,
        selection,
        engine,
        priorities,
    })
}

impl ManifestInput {
    pub(crate) fn verify_payload(self) -> Result<&'static str, String> {
        if self.kind != "file" || self.status != "completed" {
            return Err("torrent_verification_unavailable".into());
        }
        let selection = self.selection.ok_or("torrent_verification_unavailable")?;
        let (bytes, indexes) = selection.manifest_data();
        if let Some(engine) = self.engine.as_deref().filter(|_| is_v2_metadata(bytes)) {
            if inspect_snapshot(engine, bytes)?.len() != indexes.len() {
                return Err("torrent_verification_unavailable".into());
            }
            return verify_v2_snapshot(engine, bytes, Path::new(&self.destination));
        }
        if validated_metadata(bytes)?.files.len() != indexes.len() {
            return Err("torrent_verification_unavailable".into());
        }
        super::files::verify_complete_payload(bytes, Path::new(&self.destination))
    }

    pub(crate) fn details(self) -> TorrentManifestDetails {
        if self.kind == "magnet" {
            let mut details = TorrentManifestDetails::new("magnet");
            details.load_magnet(
                &self.source,
                Path::new(&self.destination),
                matches!(self.status.as_str(), "queued" | "running" | "paused"),
            );
            return details;
        }
        let mut details = TorrentManifestDetails::new("file");
        if let Some(selection) = self.selection {
            let (bytes, indexes) = selection.manifest_data();
            details.load_file(bytes, Some(indexes));
            if let Some(engine) = self.engine.as_deref() {
                if let Ok(files) = inspect_snapshot(engine, bytes) {
                    details.set_files(files, Some(indexes));
                    if let Ok(trackers) = tracker_source_entries(bytes) {
                        details.trackers = visible_trackers(trackers.into_iter());
                        details.tracker_status = "available";
                    }
                }
            }
            if let Some(priorities) = self.priorities.as_ref() {
                for file in details.files.iter_mut().filter(|file| file.selected) {
                    file.priority = Some(
                        priorities
                            .get(&file.file.index)
                            .copied()
                            .unwrap_or_default(),
                    );
                }
                if matches!(
                    self.status.as_str(),
                    "queued" | "running" | "paused" | "failed"
                ) {
                    details.priority_fingerprint = Some(selection.fingerprint());
                }
            }
            details.verification_available = self.status == "completed"
                && !details.files.is_empty()
                && details.files.iter().all(|file| file.selected);
            if matches!(self.status.as_str(), "paused" | "failed") {
                details.selection_fingerprint = Some(selection.fingerprint());
            }
        } else {
            let source = Path::new(&self.source);
            if source.is_absolute()
                && source
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("torrent"))
                && is_plain_file(source)
            {
                match read_metadata(source) {
                    Ok(bytes) => details.load_file(&bytes, None),
                    Err(error) if error == "torrent_preview_unsupported" => {
                        details.files_status = "unsupported";
                    }
                    Err(_) => {}
                }
            }
        }
        details
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use tempfile::tempdir;

    fn manifest(info: &[u8], trackers: bool) -> Vec<u8> {
        fn push_bytes(output: &mut Vec<u8>, value: &[u8]) {
            output.extend_from_slice(format!("{}:", value.len()).as_bytes());
            output.extend_from_slice(value);
        }
        let mut output = b"d".to_vec();
        if trackers {
            output.extend_from_slice(b"8:announce");
            push_bytes(&mut output, b"https://ignored.example/announce");
            output.extend_from_slice(b"13:announce-listll");
            for tracker in [
                b"https://example-user@tracker.example/test-path?field=value#fragment".as_slice(),
                b"https://tracker.example/other-pass",
                b"file:///private-not-a-tracker",
            ] {
                push_bytes(&mut output, tracker);
            }
            output.extend_from_slice(b"el");
            push_bytes(&mut output, b"udp://[2001:db8::a]:6969/announce");
            output.extend_from_slice(b"ee");
        }
        output.extend_from_slice(b"4:info");
        output.extend_from_slice(info);
        output.push(b'e');
        output
    }

    fn info() -> &'static [u8] {
        b"d5:filesld6:lengthi2e4:pathl10:second.bineed6:lengthi3e4:pathl9:first.bineee4:name6:bundle12:piece lengthi5e6:pieces20:00000000000000000000e"
    }

    fn save_job(connection: &Connection, id: i64, kind: &str, source: &str, destination: &Path) {
        connection
            .execute(
                "INSERT INTO jobs(id,title,detail,status) VALUES(?1,'test','','running')",
                [id],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO torrent_jobs(job_id,source,source_kind,destination_dir) VALUES(?1,?2,?3,?4)",
                rusqlite::params![id, source, kind, destination.to_str().unwrap()],
            )
            .unwrap();
    }

    #[test]
    fn file_manifest_uses_immutable_selection_and_redacts_tracker_credentials() {
        let connection = Connection::open_in_memory().unwrap();
        crate::db::migrate(&connection).unwrap();
        let dir = tempdir().unwrap();
        let path = dir.path().join("removed.torrent");
        save_job(&connection, 1, "file", path.to_str().unwrap(), dir.path());
        let data = manifest(info(), true);
        connection
            .execute(
                "INSERT INTO torrent_file_selections(job_id,metadata,fingerprint,selected_indexes) VALUES(1,?1,?2,'[2]')",
                rusqlite::params![data, format!("{:x}", Sha256::digest(&data))],
            )
            .unwrap();
        let details = manifest_input(&connection, 1).unwrap().details();
        let json = serde_json::to_value(details).unwrap();
        assert_eq!(json["filesStatus"], "available");
        assert_eq!(json["metadataSource"], "file");
        assert_eq!(json["files"][0]["path"], "bundle/second.bin");
        assert_eq!(json["files"][0]["selected"], false);
        assert_eq!(json["files"][1]["selected"], true);
        assert_eq!(json["trackerStatus"], "available");
        assert_eq!(
            json["trackers"],
            serde_json::json!([
                {"endpoint": "https://tracker.example", "tier": 1},
                {"endpoint": "udp://[2001:db8::a]:6969", "tier": 2}
            ])
        );
        assert!(!json.to_string().contains("test-path"));
        assert!(!json.to_string().contains("example-user"));
        assert!(!json.to_string().contains("field=value"));
        assert!(manifest_input(&connection, 99).is_err());
    }

    #[test]
    fn magnet_reads_only_named_and_hash_verified_metadata_but_trackers_come_from_source() {
        let connection = Connection::open_in_memory().unwrap();
        crate::db::migrate(&connection).unwrap();
        let dir = tempdir().unwrap();
        let hash = digest(&SHA1_FOR_LEGACY_USE_ONLY, info());
        let bytes: &[u8; 20] = hash.as_ref().try_into().unwrap();
        let name = expected_filename(bytes);
        let source = format!(
            "magnet:?xt=urn:btih:{}&tr=https%3A%2F%2Fmagnet.example%2Fsecret",
            name.trim_end_matches(".torrent")
        );
        save_job(&connection, 1, "magnet", &source, dir.path());
        let details = || manifest_input(&connection, 1).unwrap().details();
        let data = manifest(info(), true);
        fs::write(dir.path().join("other.torrent"), &data).unwrap();
        let path = dir.path().join(name);
        assert_eq!(details().files_status, "pending");
        // Fully valid manifest, wrong info hash, but stored at the expected path.
        let altered = String::from_utf8(data.clone())
            .unwrap()
            .replace("bundle", "forged");
        fs::write(&path, altered).unwrap();
        assert!(details().files.is_empty());
        fs::write(&path, &data).unwrap();
        let details = details();
        assert_eq!(details.files.len(), 2);
        assert!(details.files[0].selected);
        assert_eq!(
            details.trackers,
            [TrackerEndpoint {
                endpoint: "https://magnet.example".into(),
                tier: 1
            }]
        );
    }

    #[test]
    fn btih_decodes_base32_and_hex_to_same_value() {
        let hex = "0123456789012345678901234567890123456789";
        let base32 = "AERUKZ4JAERUKZ4JAERUKZ4JAERUKZ4J";
        assert_eq!(decode_info_hash(hex), decode_info_hash(base32));
        assert_eq!(
            decode_info_hash(hex),
            decode_info_hash(&base32.to_ascii_lowercase())
        );
        assert!(decode_info_hash("3invalid").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_a_magnet_metadata_symlink() {
        let dir = tempdir().unwrap();
        let hash = digest(&SHA1_FOR_LEGACY_USE_ONLY, info());
        let name = expected_filename(hash.as_ref().try_into().unwrap());
        let outside = dir.path().join("outside.torrent");
        let destination = dir.path().join("magnet");
        fs::create_dir(&destination).unwrap();
        fs::write(&outside, manifest(info(), false)).unwrap();
        std::os::unix::fs::symlink(outside, destination.join(&name)).unwrap();

        let mut details = TorrentManifestDetails::new("magnet");
        details.load_magnet(
            &format!("magnet:?xt=urn:btih:{}", name.trim_end_matches(".torrent")),
            &destination,
            false,
        );
        assert_eq!(details.files_status, "unavailable");
        assert!(details.files.is_empty());
    }
}
