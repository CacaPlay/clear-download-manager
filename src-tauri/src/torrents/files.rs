// BEP 3 v1 support only. aria2 1.37 indexes the file list in its stored
// order (not alphabetically), and prefers legacy .utf-8 keys when supplied.
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(crate) const MAX_METADATA_BYTES: usize = 4 * 1024 * 1024;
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
    can_reuse_existing: bool,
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
        tracker_entries(&self.root)
    }
}

fn tracker_entries<'r, 'a>(root: &'r Value<'a>) -> impl Iterator<Item = (usize, &'a [u8])> + 'r {
    let tiers = root
        .key(b"announce-list")
        .and_then(|value| value.list().ok());
    let fallback = if tiers.is_none() {
        root.key(b"announce").and_then(|value| value.bytes().ok())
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

pub(super) fn tracker_source_entries(metadata: &[u8]) -> ParseResult<Vec<(usize, &[u8])>> {
    let (root, _) = decode_metainfo(metadata)?;
    Ok(tracker_entries(&root).take(128).collect())
}

fn decode_metainfo(bytes: &[u8]) -> ParseResult<(Value<'_>, &[u8])> {
    let mut decoder = Decoder {
        remaining: bytes,
        nodes: 0,
        raw_info: None,
    };
    let root = decoder.value(0)?;
    if !decoder.remaining.is_empty() {
        return Err(INVALID);
    }
    Ok((root, decoder.raw_info.ok_or(INVALID)?))
}

pub(super) fn validated_metadata(bytes: &[u8]) -> ParseResult<ValidatedMetadata<'_>> {
    let (root, raw_info) = decode_metainfo(bytes)?;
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
        raw_info,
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
        can_reuse_existing: false,
    })
}

fn parse_engine_file_listing(bytes: &[u8]) -> ParseResult<Vec<TorrentFileEntry>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct FileRow {
        index: u32,
        path: String,
        bytes: u64,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ResultRow {
        event: String,
        format: String,
        files: Vec<FileRow>,
    }
    let result: ResultRow = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if result.event != "metadata"
        || !matches!(result.format.as_str(), "v1" | "v2" | "hybrid")
        || result.files.is_empty()
        || result.files.len() > MAX_FILES
    {
        return Err(UNSUPPORTED);
    }
    let mut previous = None;
    let mut paths = BTreeSet::new();
    let mut files = Vec::with_capacity(result.files.len());
    for row in result.files {
        if previous.is_some_and(|prev| prev >= row.index)
            || row.index >= 20_000
            || row.bytes > i64::MAX as u64
            || row.path.len() > 1024
            || row.path.split('/').count() > 33
        {
            return Err(UNSUPPORTED);
        }
        for component in row.path.split('/') {
            safe_component(component.as_bytes())?;
        }
        if !paths.insert(row.path.to_uppercase()) {
            return Err(UNSUPPORTED);
        }
        previous = Some(row.index);
        files.push(TorrentFileEntry {
            index: row.index + 1,
            path: row.path,
            bytes: row.bytes,
        });
    }
    if paths.iter().any(|path| {
        path.match_indices('/')
            .any(|(at, _)| paths.contains(&path[..at]))
    }) {
        return Err(UNSUPPORTED);
    }
    Ok(files)
}

pub(super) fn inspect_snapshot(
    engine: &Path,
    metadata: &[u8],
) -> Result<Vec<TorrentFileEntry>, String> {
    let bytes = engine_metadata_request(engine, metadata, None)?;
    Ok(parse_engine_file_listing(&bytes)?)
}

pub(super) fn verify_v2_snapshot(
    engine: &Path,
    metadata: &[u8],
    destination: &Path,
) -> Result<&'static str, String> {
    let bytes = engine_metadata_request(engine, metadata, Some(destination))?;
    let result: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    if result["event"] != "verified" {
        return Err(INVALID.into());
    }
    match result["matches"].as_bool() {
        Some(true) => Ok("verified"),
        Some(false) => Ok("mismatch"),
        None => Err(INVALID.into()),
    }
}

pub(super) fn is_v2_metadata(metadata: &[u8]) -> bool {
    decode_metainfo(metadata).is_ok_and(|(root, _)| {
        root.key(b"info")
            .and_then(|info| info.key(b"meta version"))
            .and_then(|v| v.unsigned().ok())
            == Some(2)
    })
}

fn engine_metadata_request(
    engine: &Path,
    metadata: &[u8],
    destination: Option<&Path>,
) -> Result<Vec<u8>, String> {
    const MAX_RESULT: usize = 2 * 1024 * 1024;
    let mut src = tempfile::Builder::new()
        .prefix("cdm-torrent-inspect-")
        .suffix(".torrent")
        .tempfile()
        .map_err(|_| INVALID)?;
    src.write_all(metadata).map_err(|_| INVALID)?;
    src.flush().map_err(|_| INVALID)?;
    let payload = serde_json::json!({"protocol":1,"source":src.path(),"source_kind":"file","destination":destination});
    let mut child = crate::background_command(engine)
        .arg(if destination.is_some() {
            "verify-v2"
        } else {
            "inspect"
        })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "torrent_engine_required")?;
    let setup = child
        .stdin
        .take()
        .ok_or(INVALID)
        .and_then(|mut stdin| writeln!(stdin, "{payload}").map_err(|_| INVALID));
    if setup.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(INVALID.into());
    }
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(INVALID.into());
    };
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take((MAX_RESULT + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| INVALID)?;
        if bytes.len() > MAX_RESULT {
            return Err(UNSUPPORTED);
        }
        Ok(bytes)
    });
    let deadline =
        Instant::now() + Duration::from_secs(if destination.is_some() { 1800 } else { 6 });
    let result = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let bytes = reader.join().map_err(|_| INVALID)??;
    if !result {
        return Err(INVALID.into());
    }
    Ok(bytes)
}

pub(crate) fn inspect_torrent_files_with_engine(
    source: &str,
    engine: Option<&Path>,
) -> Result<TorrentFilesPreview, String> {
    let Some(engine) = engine.filter(|path| super::engine::is_libtorrent(path)) else {
        return inspect_torrent_files(source);
    };
    let (normalized, kind, _) = super::normalize_torrent_source(source)?;
    if kind != "file" {
        return Err(UNSUPPORTED.into());
    }
    let data = read_metadata(normalized)?;
    Ok(TorrentFilesPreview {
        fingerprint: fingerprint(&data),
        files: inspect_snapshot(engine, &data)?,
        can_reuse_existing: true,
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
        let file = files
            .binary_search_by_key(&id, |file| file.index)
            .ok()
            .and_then(|index| files.get(index))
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

    pub(super) fn prepare_all(source: &str) -> Result<Self, String> {
        let metadata = read_metadata(source)?;
        let files = parse_metadata(&metadata)?;
        let indexes = files.iter().map(|file| file.index).collect();
        let chosen = select_indexes(&files, indexes)?;
        Ok(Self { metadata, chosen })
    }

    pub(super) fn prepare_libtorrent(
        source: &str,
        engine: &Path,
        request: Option<RequestedTorrentFiles>,
    ) -> Result<Self, String> {
        let metadata = read_metadata(source)?;
        if request
            .as_ref()
            .is_some_and(|request| request.fingerprint != fingerprint(&metadata))
        {
            return Err(CHANGED.into());
        }
        Self::from_engine_snapshot(metadata, engine, request.map(|request| request.indexes))
    }

    fn from_engine_snapshot(
        metadata: Vec<u8>,
        engine: &Path,
        selected: Option<Vec<u32>>,
    ) -> Result<Self, String> {
        let files = inspect_snapshot(engine, &metadata)?;
        let indexes = selected.unwrap_or_else(|| files.iter().map(|file| file.index).collect());
        let chosen = select_indexes(&files, indexes)?;
        if chosen.bytes > i64::MAX as u64 {
            return Err(UNSUPPORTED.into());
        }
        Ok(Self { metadata, chosen })
    }

    pub(super) fn load_libtorrent(
        connection: &Connection,
        id: i64,
        engine: &Path,
    ) -> Result<Option<Self>, String> {
        let row: Option<(Vec<u8>, String, String)> = connection.query_row(
            "SELECT metadata,fingerprint,selected_indexes FROM torrent_file_selections WHERE job_id=?1",
            [id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)))
            .optional().map_err(|_| INVALID)?;
        row.map(|(metadata, digest, selected)| {
            if digest != fingerprint(&metadata) {
                return Err(CHANGED.into());
            }
            let indexes = serde_json::from_str(&selected).map_err(|_| INVALID)?;
            Self::from_engine_snapshot(metadata, engine, Some(indexes))
        })
        .transpose()
    }

    pub(super) fn stage_existing_files(
        &self,
        engine: &Path,
        root: &Path,
        destination: &Path,
        cancelled: impl Fn() -> bool,
    ) -> Result<(), String> {
        let selected: BTreeSet<_> = self.chosen.indexes.iter().copied().collect();
        let files = inspect_snapshot(engine, &self.metadata)?;
        super::adoption::stage_adoption_files(
            root,
            destination,
            files
                .into_iter()
                .filter(|file| selected.contains(&file.index))
                .map(|file| (file.path, file.bytes)),
            cancelled,
        )
    }

    pub(super) fn fingerprint(&self) -> String {
        fingerprint(&self.metadata)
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

// Only change pinned metadata on a stopped job. Resume re-verifies the
// selected pieces; the counters do not claim the old selection's bytes.
#[cfg(test)]
pub(crate) fn change_paused_selection(
    connection: &mut Connection,
    id: i64,
    request: RequestedTorrentFiles,
) -> Result<(), String> {
    change_paused_selection_for_engine(connection, id, request, None)
}

pub(crate) fn change_paused_selection_for_engine(
    connection: &mut Connection,
    id: i64,
    request: RequestedTorrentFiles,
    engine: Option<&Path>,
) -> Result<(), String> {
    let tx = connection
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    let may_edit: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM torrent_jobs JOIN jobs ON jobs.id=job_id
          WHERE job_id=?1 AND source_kind='file' AND status IN ('paused','failed'))",
            [id],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if !may_edit {
        return Err("torrent_selection_requires_pause".into());
    }
    let job_engine: String = tx
        .query_row(
            "SELECT engine_id FROM torrent_jobs WHERE job_id=?1",
            [id],
            |row| row.get(0),
        )
        .map_err(|_| INVALID)?;
    let engine = engine.filter(|path| super::engine::is_libtorrent(path));
    let stored = if job_engine == "libtorrent" {
        StoredTorrentSelection::load_libtorrent(&tx, id, engine.ok_or(UNSUPPORTED)?)?
    } else {
        StoredTorrentSelection::load(&tx, id)?
    }
    .ok_or(UNSUPPORTED)?;
    if stored.fingerprint() != request.fingerprint {
        return Err(CHANGED.into());
    }
    let revised = if let Some(engine) = engine.filter(|_| job_engine == "libtorrent") {
        StoredTorrentSelection::from_engine_snapshot(
            stored.metadata,
            engine,
            Some(request.indexes),
        )?
    } else {
        StoredTorrentSelection::from_snapshot(
            stored.metadata,
            &request.fingerprint,
            request.indexes,
        )?
    };
    if stored.chosen.indexes == revised.chosen.indexes {
        return Ok(());
    }
    let selected_json =
        serde_json::to_string(&revised.chosen.indexes).map_err(|error| error.to_string())?;
    tx.execute(
        "UPDATE torrent_file_selections SET selected_indexes=?1 WHERE job_id=?2",
        params![selected_json, id],
    )
    .map_err(|error| error.to_string())?;
    tx.execute("UPDATE torrent_jobs SET total_bytes=?1,downloaded_bytes=0,speed_bps=0,eta_seconds=NULL,updated_at=CURRENT_TIMESTAMP WHERE job_id=?2",
        params![revised.bytes() as i64, id]).map_err(|error| error.to_string())?;
    tx.execute(
        "UPDATE jobs SET progress=0,updated_at=CURRENT_TIMESTAMP WHERE id=?1",
        [id],
    )
    .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())
}

// Verify BitTorrent v1's concatenated payload in piece order. Never write
// the payload, ask the engine for peers, or follow a path outside the job.
pub(super) fn verify_complete_payload(
    metadata: &[u8],
    destination: &Path,
) -> Result<&'static str, String> {
    use ring::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY};
    let parsed = validated_metadata(metadata)?;
    let info = parsed.root.key(b"info").ok_or(INVALID)?;
    let piece_length = info.key(b"piece length").ok_or(INVALID)?.unsigned()?;
    let (pieces, _) = info
        .key(b"pieces")
        .ok_or(INVALID)?
        .bytes()?
        .as_chunks::<20>();
    let mut pieces = pieces.iter().map(<[u8; 20]>::as_slice);
    if !destination.is_absolute() || !super::manifest::is_plain_directory(destination) {
        return Ok("missing");
    }
    let root = destination
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let mut context = Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    let mut in_piece = 0;
    let mut buffer = vec![0; 128 * 1024];
    for entry in parsed.files {
        let mut path = root.clone();
        let mut components = entry.path.split('/').peekable();
        while let Some(part) = components.next() {
            path.push(part);
            let safe = if components.peek().is_some() {
                super::manifest::is_plain_directory(&path)
            } else {
                super::manifest::is_plain_file(&path)
            };
            if !safe {
                return Ok("missing");
            }
        }
        let target = path.canonicalize().map_err(|error| error.to_string())?;
        if !target.starts_with(&root) {
            return Ok("missing");
        }
        let mut file = File::open(target).map_err(|error| error.to_string())?;
        if file.metadata().map_err(|error| error.to_string())?.len() != entry.bytes {
            return Ok("mismatch");
        }
        let mut remaining = entry.bytes;
        while remaining > 0 {
            let count = remaining
                .min(piece_length - in_piece)
                .min(buffer.len() as u64) as usize;
            file.read_exact(&mut buffer[..count])
                .map_err(|error| error.to_string())?;
            context.update(&buffer[..count]);
            remaining -= count as u64;
            in_piece += count as u64;
            if in_piece == piece_length {
                let piece =
                    std::mem::replace(&mut context, Context::new(&SHA1_FOR_LEGACY_USE_ONLY))
                        .finish();
                if Some(piece.as_ref()) != pieces.next() {
                    return Ok("mismatch");
                }
                in_piece = 0;
            }
        }
    }
    if in_piece > 0 && Some(context.finish().as_ref()) != pieces.next() || pieces.next().is_some() {
        return Ok("mismatch");
    }
    Ok("verified")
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
    fn local_verification_checks_pieces_crossing_files_without_modifying_them() {
        let digest = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &[7u8; 96]);
        let original = sample("z.bin");
        let mut metadata = original.clone();
        let offset = original
            .windows(20)
            .position(|bytes| bytes == b"abcdefghijklmnopqrst")
            .unwrap();
        metadata[offset..offset + 20].copy_from_slice(digest.as_ref());
        let dir = tempfile::tempdir().unwrap();
        let payload = dir.path().join("bundle");
        std::fs::create_dir(&payload).unwrap();
        std::fs::write(payload.join("z.bin"), [7; 64]).unwrap();
        let second = payload.join("a.bin");
        assert_eq!(
            verify_complete_payload(&metadata, dir.path()).unwrap(),
            "missing"
        );
        std::fs::write(&second, [8; 32]).unwrap();
        assert_eq!(
            verify_complete_payload(&metadata, dir.path()).unwrap(),
            "mismatch"
        );
        assert_eq!(std::fs::read(&second).unwrap(), [8; 32]);
        std::fs::write(&second, [7; 32]).unwrap();
        assert_eq!(
            verify_complete_payload(&metadata, dir.path()).unwrap(),
            "verified"
        );
    }

    #[test]
    fn paused_selection_can_change_without_replacing_the_original_snapshot() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&db).unwrap();
        db.execute(
            "INSERT INTO jobs(id,title,status,progress) VALUES(1,'Fixture','running',30)",
            [],
        )
        .unwrap();
        db.execute("INSERT INTO torrent_jobs(job_id,source,source_kind,destination_dir,total_bytes,downloaded_bytes)
                    VALUES(1,'fixture','file','downloads',96,28)", []).unwrap();
        let metadata = sample("z.bin");
        let digest = fingerprint(&metadata);
        let original =
            StoredTorrentSelection::from_snapshot(metadata, &digest, vec![1, 2]).unwrap();
        original.persist(&db, 1).unwrap();
        let request = |fingerprint: &str, indexes| RequestedTorrentFiles {
            fingerprint: fingerprint.to_owned(),
            indexes,
        };
        assert!(change_paused_selection(&mut db, 1, request(&digest, vec![2])).is_err());
        db.execute("UPDATE jobs SET status='paused' WHERE id=1", [])
            .unwrap();
        assert!(change_paused_selection(&mut db, 1, request("stale", vec![2])).is_err());
        assert!(change_paused_selection(&mut db, 1, request(&digest, vec![])).is_err());
        change_paused_selection(&mut db, 1, request(&digest, vec![2])).unwrap();
        let saved = StoredTorrentSelection::load(&db, 1).unwrap().unwrap();
        assert_eq!(
            saved.manifest_data(),
            (original.metadata.as_slice(), &[2][..])
        );
        let counters = db.query_row("SELECT total_bytes,downloaded_bytes,status,progress FROM torrent_jobs JOIN jobs ON jobs.id=job_id WHERE job_id=1", [],
            |row| Ok((row.get::<_,i64>(0)?,row.get::<_,i64>(1)?,row.get::<_,String>(2)?,row.get::<_,f64>(3)?))).unwrap();
        assert_eq!(counters, (32, 0, "paused".into(), 0.0));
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

#[cfg(test)]
mod engine_index_tests {
    use super::*;

    #[test]
    fn engine_indices_survive_hidden_padding() {
        let data = br#"{"event":"metadata","format":"hybrid","files":[
            {"index":0,"path":"Album/a.bin","bytes":15},
            {"index":2,"path":"Album/b.bin","bytes":30}
        ]}"#;
        let files = parse_engine_file_listing(data).unwrap();
        assert_eq!(files.iter().map(|f| f.index).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(select_indexes(&files, vec![3]).unwrap().bytes, 30);
        assert!(select_indexes(&files, vec![2]).is_err());
    }

    #[test]
    fn engine_results_still_pass_windows_payload_path_checks() {
        for path in ["../a", "C:/a", "Album/CON", "Album/x:y", "/a"] {
            let value = serde_json::json!({"event":"metadata","format":"v2","files":[{"index":0,"path":path,"bytes":1}]});
            assert!(parse_engine_file_listing(&serde_json::to_vec(&value).unwrap()).is_err());
        }
    }
}
