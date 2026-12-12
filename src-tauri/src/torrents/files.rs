// BEP 3 v1 support only. aria2 1.37 indexes the file list in its stored
// order (not alphabetically), and prefers legacy .utf-8 keys when supplied.
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;

const MAX_METADATA_BYTES: usize = 4 * 1024 * 1024;
const MAX_FILES: usize = 1000;
const INVALID: &str = "torrent_preview_invalid";
const UNSUPPORTED: &str = "torrent_preview_unsupported";
const CHANGED: &str = "torrent_selection_source_changed";

type ParseResult<T> = Result<T, &'static str>;

#[derive(Debug)]
enum Value<'a> {
    Integer(i64),
    Bytes(&'a [u8]),
    List(Vec<Self>),
    Dictionary(Vec<(&'a [u8], Self)>),
}

impl<'a> Value<'a> {
    fn list(&self) -> ParseResult<&[Self]> {
        match self {
            Self::List(values) => Ok(values),
            _ => Err(INVALID),
        }
    }
    fn bytes(&self) -> ParseResult<&'a [u8]> {
        match self {
            Self::Bytes(value) => Ok(value),
            _ => Err(INVALID),
        }
    }
    fn unsigned(&self) -> ParseResult<u64> {
        match self {
            Self::Integer(value) => u64::try_from(*value).map_err(|_| INVALID),
            _ => Err(INVALID),
        }
    }
    fn key(&self, key: &[u8]) -> Option<&Self> {
        let Self::Dictionary(entries) = self else {
            return None;
        };
        entries
            .binary_search_by(|entry| entry.0.cmp(key))
            .ok()
            .map(|index| &entries[index].1)
    }
}

struct Decoder<'a> {
    remaining: &'a [u8],
    nodes: usize,
    raw_info: Option<&'a [u8]>,
}

fn number(bytes: &[u8], signed: bool) -> ParseResult<i64> {
    let digits = if signed {
        bytes.strip_prefix(b"-").unwrap_or(bytes)
    } else {
        bytes
    };
    if digits.is_empty()
        || !digits.iter().all(u8::is_ascii_digit)
        || (digits[0] == b'0' && bytes.len() > 1)
        || digits.len() > 19
    {
        return Err(INVALID);
    }
    std::str::from_utf8(bytes)
        .map_err(|_| INVALID)?
        .parse()
        .map_err(|_| INVALID)
}
impl<'a> Decoder<'a> {
    fn split(&mut self, delimiter: u8, max: usize) -> ParseResult<&'a [u8]> {
        let end = self
            .remaining
            .iter()
            .take(max + 1)
            .position(|&part| part == delimiter)
            .ok_or(INVALID)?;
        let (value, trailing) = self.remaining.split_at(end);
        self.remaining = &trailing[1..];
        Ok(value)
    }
    fn bytes(&mut self) -> ParseResult<&'a [u8]> {
        let size = usize::try_from(number(self.split(b':', 10)?, false)?).map_err(|_| INVALID)?;
        let (bytes, trailing) = self.remaining.split_at_checked(size).ok_or(INVALID)?;
        self.remaining = trailing;
        Ok(bytes)
    }
    fn value(&mut self, depth: usize) -> ParseResult<Value<'a>> {
        self.nodes += 1;
        if depth > 32 || self.nodes > 50_000 {
            return Err(INVALID);
        }
        match self.remaining.first() {
            Some(b'i') => {
                self.remaining = &self.remaining[1..];
                Ok(Value::Integer(number(self.split(b'e', 20)?, true)?))
            }
            Some(b'l') => {
                self.remaining = &self.remaining[1..];
                let mut items = Vec::new();
                while self.remaining.first() != Some(&b'e') {
                    items.push(self.value(depth + 1)?);
                }
                self.remaining = &self.remaining[1..];
                Ok(Value::List(items))
            }
            Some(b'd') => {
                self.remaining = &self.remaining[1..];
                let mut entries: Vec<(&[u8], Value<'_>)> = Vec::new();
                while self.remaining.first() != Some(&b'e') {
                    let key = self.bytes()?;
                    if entries.last().is_some_and(|last| last.0 >= key) {
                        return Err(INVALID);
                    }
                    let before = self.remaining;
                    let value = self.value(depth + 1)?;
                    if depth == 0 && key == b"info" {
                        self.raw_info = Some(&before[..before.len() - self.remaining.len()]);
                    }
                    entries.push((key, value));
                }
                self.remaining = &self.remaining[1..];
                Ok(Value::Dictionary(entries))
            }
            Some(b'0'..=b'9') => Ok(Value::Bytes(self.bytes()?)),
            _ => Err(INVALID),
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct TorrentFileEntry {
    pub(super) index: u32,
    path: String,
    bytes: u64,
}

#[derive(Serialize)]
pub(crate) struct TorrentFilesPreview {
    fingerprint: String,
    files: Vec<TorrentFileEntry>,
}

#[derive(Deserialize)]
pub(crate) struct RequestedTorrentFiles {
    fingerprint: String,
    indexes: Vec<u32>,
}

fn safe_component(value: &[u8]) -> ParseResult<&str> {
    let name = std::str::from_utf8(value).map_err(|_| UNSUPPORTED)?;
    if name.is_empty()
        || value.len() > 255
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| {
            c.is_control()
                || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
                || ('\u{202a}'..='\u{202e}').contains(&c)
                || ('\u{2066}'..='\u{2069}').contains(&c)
        })
    {
        return Err(UNSUPPORTED);
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|tail| {
            matches!(
                tail,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    }) {
        return Err(UNSUPPORTED);
    }
    Ok(name)
}

fn unsupported_file_entry(entry: &Value<'_>) -> bool {
    entry.key(b"symlink path").is_some()
        || entry.key(b"attr").is_some_and(|attrs| {
            !matches!(attrs.bytes(), Ok(values) if !values.contains(&b'l') && !values.contains(&b'p'))
        })
}

fn parse_metadata(bytes: &[u8]) -> ParseResult<Vec<TorrentFileEntry>> {
    Ok(validated_metadata(bytes)?.files)
}

pub(super) struct ValidatedMetadata<'a> {
    pub(super) files: Vec<TorrentFileEntry>,
    pub(super) raw_info: &'a [u8],
    root: Value<'a>,
}

impl<'a> ValidatedMetadata<'a> {
    pub(super) fn announce_tiers(&self) -> impl Iterator<Item = (usize, &'a [u8])> + '_ {
        let tiers = self
            .root
            .key(b"announce-list")
            .and_then(|value| value.list().ok());
        let fallback = if tiers.is_none() {
            self.root
                .key(b"announce")
                .and_then(|value| value.bytes().ok())
        } else {
            None
        };
        tiers
            .into_iter()
            .flat_map(|tiers| tiers.iter().filter_map(|value| value.list().ok()))
            .filter(|tier| tier.iter().any(|value| value.bytes().is_ok()))
            .enumerate()
            .flat_map(|(index, tier)| {
                tier.iter()
                    .filter_map(move |value| value.bytes().ok().map(|url| (index + 1, url)))
            })
            .chain(fallback.map(|url| (1, url)))
    }
}

pub(super) fn validated_metadata(bytes: &[u8]) -> ParseResult<ValidatedMetadata<'_>> {
    let mut decoder = Decoder {
        remaining: bytes,
        nodes: 0,
        raw_info: None,
    };
    let root = decoder.value(0)?;
    if !decoder.remaining.is_empty() {
        return Err(INVALID);
    }
    // Reject hybrid or pure v2 files rather than assuming their numbering.
    let info = root.key(b"info").ok_or(INVALID)?;
    if info.key(b"meta version").is_some()
        || info.key(b"file tree").is_some()
        || unsupported_file_entry(info)
    {
        return Err(UNSUPPORTED);
    }
    let name = info
        .key(b"name.utf-8")
        .or_else(|| info.key(b"name"))
        .ok_or(INVALID)?;
    let name = safe_component(name.bytes()?)?;
    let mut files = Vec::new();
    if let Some(entries) = info.key(b"files") {
        let entries = entries.list()?;
        if entries.is_empty() || entries.len() > MAX_FILES || info.key(b"length").is_some() {
            return Err(UNSUPPORTED);
        }
        for (offset, entry) in entries.iter().enumerate() {
            if unsupported_file_entry(entry) {
                return Err(UNSUPPORTED);
            }
            let components = entry
                .key(b"path.utf-8")
                .or_else(|| entry.key(b"path"))
                .ok_or(INVALID)?
                .list()?;
            if components.is_empty() || components.len() > 32 {
                return Err(UNSUPPORTED);
            }
            let mut path = name.to_string();
            for value in components {
                path.push('/');
                path.push_str(safe_component(value.bytes()?)?);
            }
            if path.len() > 1024 {
                return Err(UNSUPPORTED);
            }
            files.push(TorrentFileEntry {
                index: offset as u32 + 1,
                path,
                bytes: entry.key(b"length").ok_or(INVALID)?.unsigned()?,
            });
        }
    } else {
        files.push(TorrentFileEntry {
            index: 1,
            path: name.to_string(),
            bytes: info.key(b"length").ok_or(INVALID)?.unsigned()?,
        });
    }

    let paths: BTreeSet<_> = files.iter().map(|file| file.path.to_uppercase()).collect();
    if paths.len() != files.len()
        || paths.iter().any(|path| {
            path.match_indices('/')
                .any(|(at, _)| paths.contains(&path[..at]))
        })
    {
        return Err(UNSUPPORTED);
    }
    let size = files
        .iter()
        .try_fold(0_u64, |total, file| total.checked_add(file.bytes))
        .ok_or(INVALID)?;
    let piece_length = info.key(b"piece length").ok_or(INVALID)?.unsigned()?;
    let pieces = info.key(b"pieces").ok_or(INVALID)?.bytes()?;
    if piece_length == 0
        || size > i64::MAX as u64
        || !pieces.len().is_multiple_of(20)
        || size.div_ceil(piece_length) != (pieces.len() / 20) as u64
    {
        return Err(INVALID);
    }
    Ok(ValidatedMetadata {
        files,
        raw_info: decoder.raw_info.ok_or(INVALID)?,
        root,
    })
}

pub(super) fn read_metadata(source: impl AsRef<Path>) -> Result<Vec<u8>, String> {
    let file = File::open(source).map_err(|_| "torrent_preview_unreadable")?;
    if !file
        .metadata()
        .map_err(|_| "torrent_preview_unreadable")?
        .is_file()
    {
        return Err("torrent_preview_unreadable".into());
    }
    let mut data = Vec::new();
    file.take((MAX_METADATA_BYTES + 1) as u64)
        .read_to_end(&mut data)
        .map_err(|_| "torrent_preview_unreadable")?;
    if data.len() > MAX_METADATA_BYTES {
        return Err(UNSUPPORTED.into());
    }
    Ok(data)
}

fn fingerprint(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub(crate) fn inspect_torrent_files(source: &str) -> Result<TorrentFilesPreview, String> {
    let (normalized, kind, _) = super::normalize_torrent_source(source)?;
    if kind != "file" {
        return Err(UNSUPPORTED.into());
    }
    let data = read_metadata(&normalized)?;
    Ok(TorrentFilesPreview {
        fingerprint: fingerprint(&data),
        files: parse_metadata(&data)?,
    })
}

struct EngineIndexes {
    indexes: Vec<u32>,
    bytes: u64,
}
fn select_indexes(files: &[TorrentFileEntry], mut indexes: Vec<u32>) -> ParseResult<EngineIndexes> {
    if indexes.is_empty() || indexes.len() > files.len() {
        return Err("torrent_selection_invalid");
    }
    indexes.sort_unstable();
    if indexes.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("torrent_selection_invalid");
    }
    let mut bytes = 0_u64;
    for &id in &indexes {
        let file = id
            .checked_sub(1)
            .and_then(|index| files.get(index as usize))
            .ok_or("torrent_selection_invalid")?;
        bytes = bytes
            .checked_add(file.bytes)
            .ok_or("torrent_selection_invalid")?;
    }
    Ok(EngineIndexes { indexes, bytes })
}

pub(super) struct StoredTorrentSelection {
    metadata: Vec<u8>,
    chosen: EngineIndexes,
}

impl StoredTorrentSelection {
    pub(super) fn prepare(
        source: &str,
        kind: &str,
        request: RequestedTorrentFiles,
    ) -> Result<Self, String> {
        if kind != "file" {
            return Err(UNSUPPORTED.into());
        }
        let metadata = read_metadata(source)?;
        Self::from_snapshot(metadata, &request.fingerprint, request.indexes)
    }

    fn from_snapshot(
        metadata: Vec<u8>,
        expected_fingerprint: &str,
        indexes: Vec<u32>,
    ) -> Result<Self, String> {
        if expected_fingerprint != fingerprint(&metadata) {
            return Err(CHANGED.into());
        }
        let chosen = select_indexes(&parse_metadata(&metadata)?, indexes)?;
        Ok(Self { metadata, chosen })
    }

    pub(super) fn manifest_data(&self) -> (&[u8], &[u32]) {
        (&self.metadata, &self.chosen.indexes)
    }

    pub(super) fn bytes(&self) -> u64 {
        self.chosen.bytes
    }

    pub(super) fn persist(&self, connection: &Connection, id: i64) -> Result<(), String> {
        let selected_json =
            serde_json::to_string(&self.chosen.indexes).map_err(|error| error.to_string())?;
        connection.execute(
            "INSERT INTO torrent_file_selections(job_id, metadata, fingerprint, selected_indexes) VALUES(?1,?2,?3,?4)",
            params![id, self.metadata, fingerprint(&self.metadata), selected_json],
        ).map_err(|error| error.to_string())?;
        Ok(())
    }

    pub(super) fn load(connection: &Connection, id: i64) -> Result<Option<Self>, String> {
        let row = connection.query_row(
            "SELECT metadata,fingerprint,selected_indexes FROM torrent_file_selections WHERE job_id=?1",
            [id],
            |row| Ok((row.get(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?))
        ).optional().map_err(|error| error.to_string())?;
        row.map(|(metadata, digest, selected)| {
            let indexes = serde_json::from_str(&selected).map_err(|error| error.to_string())?;
            Self::from_snapshot(metadata, &digest, indexes)
        })
        .transpose()
    }

    pub(super) fn apply(
        &self,
        command: &mut Command,
        temp_dir: &Path,
    ) -> Result<tempfile::TempPath, String> {
        let mut snapshot = tempfile::Builder::new()
            .prefix("cdm-torrent-")
            .suffix(".torrent")
            .tempfile_in(temp_dir)
            .map_err(|error| error.to_string())?;
        snapshot
            .write_all(&self.metadata)
            .map_err(|error| error.to_string())?;
        snapshot.flush().map_err(|error| error.to_string())?;
        let snapshot = snapshot.into_temp_path();
        let selected = self
            .chosen
            .indexes
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        command
            .arg(format!("--select-file={selected}"))
            .arg("-T")
            .arg(&snapshot);
        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(first_path: &str) -> Vec<u8> {
        // Text repeated 20 times is only test data for the preview; the
        // integration test uses a real piece checksum.
        format!(
            "d4:infod5:filesld6:lengthi64e4:pathl{}:{}eed6:lengthi32e4:pathl5:a.bineee4:name6:bundle12:piece lengthi96e6:pieces20:abcdefghijklmnopqrstee",
            first_path.len(), first_path
        ).into_bytes()
    }

    #[test]
    fn parses_v1_files_in_engine_order_not_name_order() {
        let files = parse_metadata(&sample("z.bin")).unwrap();
        assert_eq!(files[0].path, "bundle/z.bin");
        assert_eq!(files[0].index, 1);
        assert_eq!(files[0].bytes, 64);
        assert_eq!(files[1].path, "bundle/a.bin");
        assert_eq!(files[1].index, 2);
    }

    #[test]
    fn rejects_traversal_duplicate_path_and_trailing_or_ambiguous_metadata() {
        for name in ["..", "x/y", "C:ADS", "CON.txt", "a.BIN", "x "] {
            assert!(
                parse_metadata(&sample(name)).is_err(),
                "unsafe name: {name}"
            );
        }
        let mut trailing = sample("z.bin");
        trailing.extend_from_slice(b"ignored");
        assert!(parse_metadata(&trailing).is_err());
        assert!(parse_metadata(&[b'l'; 50]).is_err());
        let duplicate = b"d4:infod4:name3:one4:name3:twoee";
        assert!(parse_metadata(duplicate).is_err());
    }

    #[test]
    fn rejects_stale_or_invalid_choices_before_launch() {
        let metadata = sample("z.bin");
        let digest = fingerprint(&metadata);
        assert_eq!(
            StoredTorrentSelection::from_snapshot(metadata.clone(), "other", vec![2])
                .err()
                .as_deref(),
            Some(CHANGED)
        );
        for indexes in [vec![], vec![0], vec![3], vec![2, 2]] {
            assert!(
                StoredTorrentSelection::from_snapshot(metadata.clone(), &digest, indexes).is_err()
            );
        }
        let selection = StoredTorrentSelection::from_snapshot(metadata, &digest, vec![2]).unwrap();
        assert_eq!(selection.bytes(), 32);
    }

    #[test]
    fn preserves_reviewed_metadata_and_only_materializes_it_for_the_worker() {
        let temp = tempfile::tempdir().unwrap();
        let live_path = temp.path().join("origin.torrent");
        let original = sample("z.bin");
        std::fs::write(&live_path, &original).unwrap();
        let reviewed = fingerprint(&original);
        let request = || RequestedTorrentFiles {
            fingerprint: reviewed.clone(),
            indexes: vec![2],
        };
        let selection =
            StoredTorrentSelection::prepare(live_path.to_str().unwrap(), "file", request())
                .unwrap();
        let db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&db).unwrap();
        db.execute("INSERT INTO jobs(id,title) VALUES(1,'Fixture')", [])
            .unwrap();
        db.execute(
            "INSERT INTO torrent_jobs(job_id,source,source_kind,destination_dir) VALUES(1,'fixture','file','downloads')",
            [],
        ).unwrap();
        selection.persist(&db, 1).unwrap();
        std::fs::write(&live_path, sample("different.bin")).unwrap();
        assert_eq!(
            StoredTorrentSelection::prepare(live_path.to_str().unwrap(), "file", request())
                .err()
                .as_deref(),
            Some(CHANGED)
        );

        let restored = StoredTorrentSelection::load(&db, 1).unwrap().unwrap();
        let mut command = Command::new("aria2c");
        let snapshot = restored.apply(&mut command, temp.path()).unwrap();
        let snapshot_path: &Path = snapshot.as_ref();
        assert_eq!(std::fs::read(snapshot_path).unwrap(), original);
        let args = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            args,
            ["--select-file=2", "-T", snapshot_path.to_str().unwrap()]
        );
        let path = snapshot_path.to_path_buf();
        drop(snapshot);
        assert!(!path.exists());
        db.execute("DELETE FROM jobs WHERE id=1", []).unwrap();
        assert!(StoredTorrentSelection::load(&db, 1).unwrap().is_none());
    }
}
