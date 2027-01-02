//! Signed Windows folder MediaTools generation store. Not connected to the
//! production endpoint or runtime resolver until the distribution review and
//! application-level job lease are implemented.
use crate::tools::trust::TrustedKeys;
use fs2::FileExt;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};
const MAX_FILE: u64 = 256 * 1024 * 1024;
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;
const MAX_PROOF: u64 = 256 * 1024;
const EXE: [&str; 4] = ["yt-dlp/yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe", "deno.exe"];
const MANIFEST: &str = "component.json";
const PROOF: &str = "catalog-v3.json";

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn valid_hash(v: &str) -> bool {
    v.len() == 64
        && v.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn version(v: &str) -> io::Result<Version> {
    if v.len() > 64 {
        return Err(invalid("version length"));
    }
    Version::parse(v).map_err(|_| invalid("version"))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Pin {
    name: String,
    version: String,
    size: u64,
    sha256: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    schema_version: u32,
    layout: String,
    version: String,
    files: Vec<Pin>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Payload {
    schema_version: u32,
    catalog_version: String,
    key_id: String,
    sequence: u64,
    issued_at: i64,
    expires_at: i64,
    minimum_cdm_version: String,
    platform: String,
    package_bytes: u64,
    package_sha256: String,
    folder_distribution_approval: String,
    distribution_review_sha256: String,
    manifest: Manifest,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: Payload,
    signature: String,
}
struct Verified {
    payload: Payload,
    proof: Vec<u8>,
}
impl Verified {
    fn parse(bytes: &[u8], trust: &TrustedKeys, now: Option<i64>) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_PROOF {
            return Err(invalid("catalog size"));
        }
        // Typed structs reject duplicate named fields and unknown fields.
        let e: Envelope = serde_json::from_slice(bytes).map_err(|_| invalid("catalog schema"))?;
        let p = &e.payload;
        if p.schema_version != 3
            || p.catalog_version != "3"
            || p.sequence == 0
            || p.platform != "windows-x64"
            || p.issued_at < 0
            || p.expires_at <= p.issued_at
            || p.expires_at.saturating_sub(p.issued_at) > 90 * 86400
            || now.is_some_and(|n| n < p.issued_at || n > p.expires_at)
            || p.folder_distribution_approval != "APPROVED"
            || !valid_hash(&p.distribution_review_sha256)
            || !valid_hash(&p.package_sha256)
            || p.package_bytes == 0
            || p.package_bytes > MAX_PACKAGE
            || version(&p.minimum_cdm_version)? > version(env!("CARGO_PKG_VERSION"))?
        {
            return Err(invalid("catalog policy"));
        }
        inventory(&p.manifest)?;
        trust
            .verify(
                &p.key_id,
                &serde_json::to_vec(p).map_err(|_| invalid("catalog encoding"))?,
                &e.signature,
            )
            .map_err(|_| invalid("catalog signature"))?;
        Ok(Self {
            payload: e.payload,
            proof: bytes.to_vec(),
        })
    }
}

fn valid_path(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 220
        && name.split('/').all(|part| {
            let stem = part
                .split('.')
                .next()
                .unwrap_or_default()
                .to_ascii_uppercase();
            let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                || (stem.len() == 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.as_bytes()[3].is_ascii_digit());
            !part.is_empty()
                && part.len() <= 100
                && !part.starts_with('.')
                && !part.ends_with('.')
                && !reserved
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        })
}
struct Inventory<'a> {
    files: BTreeMap<&'a str, &'a Pin>,
    dirs: BTreeSet<&'a str>,
}
fn inventory(m: &Manifest) -> io::Result<Inventory<'_>> {
    version(&m.version)?;
    if m.schema_version != 2 || m.layout != "yt-dlp-onedir" || m.files.len() > 1024 {
        return Err(invalid("manifest schema"));
    }
    let mut files = BTreeMap::new();
    let mut dirs = BTreeSet::new();
    let mut names: BTreeMap<String, (&str, bool)> = BTreeMap::new();
    let mut total = 0u64;
    for pin in &m.files {
        let exe = EXE.contains(&pin.name.as_str());
        if !valid_path(&pin.name)
            || (!exe && !pin.name.starts_with("yt-dlp/_internal/"))
            || pin.version.is_empty()
            || pin.version.len() > 64
            || !pin
                .version
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
            || (exe && pin.size == 0)
            || pin.size > MAX_FILE
            || !valid_hash(&pin.sha256)
            || files.insert(pin.name.as_str(), pin).is_some()
        {
            return Err(invalid("file inventory"));
        }
        total = total
            .checked_add(pin.size)
            .filter(|n| *n <= MAX_PACKAGE)
            .ok_or_else(|| invalid("expanded size"))?;
        if names
            .insert(pin.name.to_ascii_lowercase(), (&pin.name, false))
            .is_some()
        {
            return Err(invalid("case or prefix collision"));
        }
        for (i, _) in pin.name.match_indices('/') {
            let parent = &pin.name[..i];
            if let Some((old, dir)) = names.get(&parent.to_ascii_lowercase()) {
                if !dir || *old != parent {
                    return Err(invalid("case or prefix collision"));
                }
            } else {
                names.insert(parent.to_ascii_lowercase(), (parent, true));
            }
            dirs.insert(parent);
        }
    }
    if EXE.iter().any(|name| !files.contains_key(name)) || !dirs.contains("yt-dlp/_internal") {
        return Err(invalid("required runtime files absent"));
    }
    let yt_version = &files[EXE[0]].version;
    if files
        .values()
        .any(|p| p.name.starts_with("yt-dlp/_internal/") && p.version != *yt_version)
    {
        return Err(invalid("mixed yt-dlp versions"));
    }
    Ok(Inventory { files, dirs })
}

fn metadata(path: &Path, dir: bool) -> io::Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(invalid("reparse point"));
        }
    }
    if m.file_type().is_symlink() || (dir && !m.is_dir()) || (!dir && !m.is_file()) {
        return Err(invalid("unsafe filesystem object"));
    }
    #[cfg(unix)]
    if !dir {
        use std::os::unix::fs::MetadataExt;
        if m.nlink() != 1 {
            return Err(invalid("hard link"));
        }
    }
    Ok(m)
}
fn check_dirs(path: &Path) -> io::Result<()> {
    for ancestor in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        metadata(ancestor, true)?;
    }
    Ok(())
}
fn bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    check_dirs(path.parent().ok_or_else(|| invalid("parent"))?)?;
    if metadata(path, false)?.len() > limit {
        return Err(invalid("oversize input"));
    }
    let mut b = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut b)?;
    if b.len() as u64 > limit {
        return Err(invalid("oversize input"));
    }
    Ok(b)
}
fn hash_reader(mut r: impl Read, limit: u64, mut out: impl Write) -> io::Result<(u64, String)> {
    let mut h = Sha256::new();
    let mut size = 0u64;
    let mut buf = [0; 65536];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size = size
            .checked_add(n as u64)
            .filter(|n| *n <= limit)
            .ok_or_else(|| invalid("oversize input"))?;
        h.update(&buf[..n]);
        out.write_all(&buf[..n])?;
    }
    Ok((size, format!("{:x}", h.finalize())))
}
fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
    f.write_all(data)?;
    f.sync_all()
}
fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
fn create_dir(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Ok(()) => sync_dir(path.parent().ok_or_else(|| invalid("directory parent"))?),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            metadata(path, true)?;
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn extract(package: &Path, dest: &Path, v: &Verified) -> io::Result<()> {
    let p = &v.payload;
    let inv = inventory(&p.manifest)?;
    check_dirs(package.parent().ok_or_else(|| invalid("package parent"))?)?;
    if metadata(package, false)?.len() != p.package_bytes {
        return Err(invalid("package size"));
    }
    let mut f = File::open(package)?;
    if hash_reader(&mut f, p.package_bytes, io::sink())?
        != (p.package_bytes, p.package_sha256.clone())
    {
        return Err(invalid("package digest"));
    }
    // Same open descriptor is used for package hash and ZIP parsing.
    f.rewind()?;
    let mut zip = zip::ZipArchive::new(f).map_err(|_| invalid("zip archive"))?;
    if zip.len() != inv.files.len() + 1 {
        return Err(invalid("zip count"));
    }
    for dir in &inv.dirs {
        let target = dest.join(dir);
        check_dirs(target.parent().ok_or_else(|| invalid("zip parent"))?)?;
        fs::create_dir(target)?;
    }
    let mut seen = BTreeSet::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|_| invalid("zip entry"))?;
        let name = entry.name().map_err(|_| invalid("zip path"))?.into_owned();
        if !valid_path(&name)
            || entry.name_raw() != name.as_bytes()
            || entry.encrypted()
            || !entry.is_file()
            || entry
                .unix_mode()
                .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o100000))
            || !seen.insert(name.clone())
        {
            return Err(invalid("unsafe ZIP entry"));
        }
        if name == MANIFEST {
            if entry.size() > MAX_PROOF {
                return Err(invalid("manifest size"));
            }
            let mut b = Vec::new();
            entry.take(MAX_PROOF + 1).read_to_end(&mut b)?;
            let m: Manifest = serde_json::from_slice(&b).map_err(|_| invalid("manifest schema"))?;
            if b.len() as u64 > MAX_PROOF || m != p.manifest {
                return Err(invalid("manifest differs from signed proof"));
            }
            continue;
        }
        let pin = inv
            .files
            .get(name.as_str())
            .ok_or_else(|| invalid("extra ZIP entry"))?;
        if entry.size() != pin.size {
            return Err(invalid("file size"));
        }
        let target = dest.join(&name);
        check_dirs(target.parent().ok_or_else(|| invalid("zip parent"))?)?;
        let mut output = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(target)?;
        if hash_reader(&mut entry, pin.size, &mut output)? != (pin.size, pin.sha256.clone()) {
            return Err(invalid("file digest"));
        }
        output.sync_all()?;
    }
    if !seen.contains(MANIFEST) || inv.files.keys().any(|p| !seen.contains(*p)) {
        return Err(invalid("incomplete zip"));
    }
    write_new(
        &dest.join(MANIFEST),
        &serde_json::to_vec(&p.manifest).map_err(|_| invalid("manifest"))?,
    )?;
    write_new(&dest.join(PROOF), &v.proof)?;
    for dir in inv.dirs.iter().rev() {
        sync_dir(&dest.join(dir))?;
    }
    sync_dir(dest)
}

fn verify_tree(root: &Path, inv: &Inventory<'_>) -> io::Result<()> {
    check_dirs(root)?;
    fn walk(
        root: &Path,
        path: &Path,
        inv: &Inventory<'_>,
        files: &mut BTreeSet<String>,
        dirs: &mut BTreeSet<String>,
    ) -> io::Result<()> {
        for entry in fs::read_dir(path)? {
            let p = entry?.path();
            // Convert actual path components, not arbitrary backslashes in a
            // Unix filename (would be ambiguous with a signed nested path).
            let name = p
                .strip_prefix(root)
                .map_err(|_| invalid("tree path"))?
                .components()
                .map(|c| c.as_os_str().to_str().ok_or_else(|| invalid("tree name")))
                .collect::<io::Result<Vec<_>>>()?
                .join("/");
            if inv.dirs.contains(name.as_str()) {
                metadata(&p, true)?;
                dirs.insert(name);
                walk(root, &p, inv, files, dirs)?;
            } else if let Some(pin) = inv.files.get(name.as_str()) {
                if metadata(&p, false)?.len() != pin.size
                    || hash_reader(File::open(&p)?, pin.size, io::sink())?
                        != (pin.size, pin.sha256.clone())
                {
                    return Err(invalid("installed file digest"));
                }
                files.insert(name);
            } else if name == PROOF || name == MANIFEST {
                metadata(&p, false)?;
            } else {
                return Err(invalid("unexpected installed file"));
            }
        }
        Ok(())
    }
    let (mut files, mut dirs) = (BTreeSet::new(), BTreeSet::new());
    walk(root, root, inv, &mut files, &mut dirs)?;
    if files.len() != inv.files.len() || dirs.len() != inv.dirs.len() {
        return Err(invalid("incomplete installed tree"));
    }
    Ok(())
}

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ref {
    directory: String,
    proof_sha256: String,
}
#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct State {
    schema_version: u32,
    sequence: u64,
    highest_version: String,
    highest_proof_sha256: String,
    active: Ref,
    previous: Option<Ref>,
}
#[derive(Debug)]
pub(crate) struct Paths {
    pub(crate) yt_dlp: PathBuf,
    pub(crate) ffmpeg: PathBuf,
    pub(crate) ffprobe: PathBuf,
    pub(crate) deno: PathBuf,
}
/// Caller must provide the configured product trust (not a user-selected key)
/// and enforce exclusive application-level media job leases. This store never
/// modifies an activated generation and never touches v1/v2 files.
pub(crate) struct Store {
    root: PathBuf,
    trust: TrustedKeys,
    speed_demo_inventory: Option<Manifest>,
}
/// A process-lifetime generation lease: the same signed generation supplies
/// all capabilities; cooperative install/rollback cannot change the pointer.
/// Every new operation re-verifies the complete retained directory.
pub(crate) struct Session {
    store: Store,
    state: State,
    _lease: File,
}
impl Session {
    pub(crate) fn verified(&self) -> io::Result<(Paths, String)> {
        let (paths, version, _) = self.verified_with_identity()?;
        Ok((paths, version))
    }

    pub(crate) fn verified_with_identity(&self) -> io::Result<(Paths, String, String)> {
        if self.store.state()?.as_ref() != Some(&self.state) {
            return Err(invalid("leased folder pointer changed"));
        }
        let (verified, paths) = self.store.open_ref(&self.state.active)?;
        // Same validation as the ordinary active resolver, also enforce the
        // signed generation's sequence against the accepted high-water mark.
        if verified.payload.sequence > self.state.sequence
            || version(&verified.payload.manifest.version)? > version(&self.state.highest_version)?
            || (verified.payload.sequence == self.state.sequence
                && self.state.active.proof_sha256 != self.state.highest_proof_sha256)
        {
            return Err(invalid("leased generation conflicts with state"));
        }
        Ok((
            paths,
            verified.payload.manifest.version.clone(),
            self.state.active.proof_sha256.clone(),
        ))
    }
}

impl Store {
    pub(crate) fn open_session(self) -> io::Result<Option<Session>> {
        let lease = self.lock()?;
        let Some(state) = self.state()? else {
            return Ok(None);
        };
        self.check_state_ref(&state, &state.active)?;
        Ok(Some(Session {
            store: self,
            state,
            _lease: lease,
        }))
    }

    /// The only application install entrypoint: the proof is bounded and
    /// validated using the store's configured trust; there is no raw override.
    pub(crate) fn install_from_signed_paths(
        &self,
        proof_path: &Path,
        package_path: &Path,
        now: i64,
        health: impl FnOnce(&Paths, &str) -> io::Result<()>,
    ) -> io::Result<()> {
        if !proof_path.is_absolute() || !package_path.is_absolute() {
            return Err(invalid("QA folder inputs must be absolute paths"));
        }
        self.install(&bounded(proof_path, MAX_PROOF)?, package_path, now, health)
    }

    pub(crate) fn new(component_root: &Path, trust: TrustedKeys) -> io::Result<Self> {
        check_dirs(component_root)?;
        let root = component_root.join("media-tools-v3");
        create_dir(&root)?;
        create_dir(&root.join("versions"))?;
        Ok(Self {
            root,
            trust,
            speed_demo_inventory: None,
        })
    }
    /// Benchmark trust is additionally constrained to the exact reviewed
    /// fixture inventory. No arbitrary package can be selected, even if it
    /// were signed by the disposable benchmark key.
    pub(crate) fn expect_speed_demo_inventory(mut self) -> io::Result<Self> {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../docs/audits/media-folder-candidate/manifest.json"
        ))
        .map_err(|_| invalid("speed demo pinned inventory"))?;
        let files = source["files"].as_array().ok_or_else(|| invalid("speed demo pins"))?
            .iter().map(|row| serde_json::from_value::<Pin>(serde_json::json!({
                "name": row["name"], "version": row["version"], "size": row["size"], "sha256": row["sha256"]
            })).map_err(|_| invalid("speed demo pin"))).collect::<io::Result<Vec<_>>>()?;
        let manifest = Manifest {
            schema_version: 2,
            layout: "yt-dlp-onedir".into(),
            version: "1.0.2-folder-qa.1".into(),
            files,
        };
        inventory(&manifest)?;
        self.speed_demo_inventory = Some(manifest);
        Ok(self)
    }
    fn require_expected_inventory(&self, v: &Verified) -> io::Result<()> {
        if self
            .speed_demo_inventory
            .as_ref()
            .is_some_and(|expected| expected != &v.payload.manifest)
        {
            return Err(invalid(
                "speed demo inventory differs from exact pinned software",
            ));
        }
        Ok(())
    }
    pub(crate) fn has_active(&self) -> io::Result<bool> {
        Ok(self.state()?.is_some())
    }

    fn lock(&self) -> io::Result<File> {
        check_dirs(&self.root)?;
        let path = self.root.join("operation.lock");
        if fs::symlink_metadata(&path).is_ok() {
            metadata(&path, false)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;
        FileExt::try_lock_exclusive(&file)?;
        metadata(&path, false)?;
        Ok(file)
    }
    fn state(&self) -> io::Result<Option<State>> {
        let path = self.root.join("active.json");
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
            Ok(_) => {
                let s: State = serde_json::from_slice(&bounded(&path, 8192)?)
                    .map_err(|_| invalid("active state"))?;
                if s.schema_version != 3 || s.sequence == 0 || !valid_hash(&s.highest_proof_sha256)
                {
                    return Err(invalid("active state"));
                }
                version(&s.highest_version)?;
                Ok(Some(s))
            }
        }
    }
    fn open_ref(&self, reference: &Ref) -> io::Result<(Verified, Paths)> {
        if !valid_path(&reference.directory)
            || reference.directory.contains('/')
            || !reference.directory.starts_with("generation-")
            || !valid_hash(&reference.proof_sha256)
        {
            return Err(invalid("invalid active directory"));
        }
        let dir = self.root.join("versions").join(&reference.directory);
        let proof = bounded(&dir.join(PROOF), MAX_PROOF)?;
        if digest(&proof) != reference.proof_sha256 {
            return Err(invalid("proof digest"));
        }
        let v = Verified::parse(&proof, &self.trust, None)?;
        self.require_expected_inventory(&v)?;
        let m: Manifest = serde_json::from_slice(&bounded(&dir.join(MANIFEST), MAX_PROOF)?)
            .map_err(|_| invalid("installed manifest"))?;
        if m != v.payload.manifest {
            return Err(invalid("manifest mismatch"));
        }
        verify_tree(&dir, &inventory(&m)?)?;
        Ok((
            v,
            Paths {
                yt_dlp: dir.join(EXE[0]),
                ffmpeg: dir.join(EXE[1]),
                ffprobe: dir.join(EXE[2]),
                deno: dir.join(EXE[3]),
            },
        ))
    }
    fn check_state_ref(&self, s: &State, r: &Ref) -> io::Result<Paths> {
        let (v, paths) = self.open_ref(r)?;
        if v.payload.sequence > s.sequence
            || version(&v.payload.manifest.version)? > version(&s.highest_version)?
            || (v.payload.sequence == s.sequence && r.proof_sha256 != s.highest_proof_sha256)
        {
            return Err(invalid("generation conflicts with state"));
        }
        Ok(paths)
    }
    pub(crate) fn resolve(&self) -> io::Result<Option<Paths>> {
        let _lock = self.lock()?;
        self.state()?
            .map(|s| self.check_state_ref(&s, &s.active))
            .transpose()
    }
    pub(crate) fn install(
        &self,
        proof: &[u8],
        package: &Path,
        now: i64,
        health: impl FnOnce(&Paths, &str) -> io::Result<()>,
    ) -> io::Result<()> {
        self.install_with_commit_guard(proof, package, now, health, || Ok(()))
    }

    fn install_with_commit_guard(
        &self,
        proof: &[u8],
        package: &Path,
        now: i64,
        health: impl FnOnce(&Paths, &str) -> io::Result<()>,
        before_commit: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let _lock = self.lock()?;
        let v = Verified::parse(proof, &self.trust, Some(now))?;
        self.require_expected_inventory(&v)?;
        let old = self.state()?;
        let digest = digest(proof);
        if let Some(s) = &old {
            if v.payload.sequence < s.sequence
                || (v.payload.sequence == s.sequence && digest != s.highest_proof_sha256)
                || version(&v.payload.manifest.version)? < version(&s.highest_version)?
            {
                return Err(invalid("catalog replay or downgrade"));
            }
            self.check_state_ref(s, &s.active)?;
        }
        let versions = self.root.join("versions");
        check_dirs(&versions)?;
        // Fresh uniquely reserved directory; not active until hash verification,
        // health check, and atomic pointer replacement all succeed.
        let staging = tempfile::Builder::new()
            .prefix("generation-")
            .tempdir_in(&versions)?;
        extract(package, staging.path(), &v)?;
        let r = Ref {
            directory: staging
                .path()
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| invalid("generation name"))?
                .into(),
            proof_sha256: digest.clone(),
        };
        let (_, paths) = self.open_ref(&r)?;
        health(
            &paths,
            &inventory(&v.payload.manifest)?.files[EXE[0]].version,
        )?;
        self.open_ref(&r)?;
        sync_dir(&versions)?;
        let s = State {
            schema_version: 3,
            sequence: v.payload.sequence,
            highest_version: v.payload.manifest.version.clone(),
            highest_proof_sha256: digest,
            active: r,
            previous: old.map(|s| s.active),
        };
        // The guard runs after validation, at the activation boundary, while
        // the exclusive lock is still held. Cancellation before this point
        // leaves the prior pointer unchanged; after it commit is in progress.
        before_commit()?;
        // Keep before switch: if switch fails only a verified orphan remains.
        // Never remove a generation after a pointer might reference it.
        let _kept = staging.keep();
        self.commit(&s)
    }
    pub(crate) fn rollback(&self) -> io::Result<()> {
        let _lock = self.lock()?;
        let mut s = self
            .state()?
            .ok_or_else(|| invalid("no active generation"))?;
        let prev = s
            .previous
            .take()
            .ok_or_else(|| invalid("no previous generation"))?;
        self.check_state_ref(&s, &prev)?;
        s.active = prev;
        self.commit(&s)
    }
    fn commit(&self, s: &State) -> io::Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(&self.root)?;
        tmp.write_all(&serde_json::to_vec(s).map_err(|_| invalid("state schema"))?)?;
        tmp.as_file().sync_all()?;
        let path = self.root.join("active.json");
        if fs::symlink_metadata(&path).is_ok() {
            metadata(&path, false)?;
        }
        let (file, temporary) = tmp.keep().map_err(|e| e.error)?;
        drop(file);
        if let Err(error) = replace_state(&temporary, &path) {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        sync_dir(&self.root)
    }
}
#[cfg(windows)]
fn replace_state(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(source: *const u16, destination: *const u16, flags: u32) -> i32;
    }
    let source: Vec<_> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<_> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // REPLACE_EXISTING | WRITE_THROUGH; no cross-volume copy.
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0x1 | 0x8) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_state(source: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(source, destination)
}

#[cfg(all(windows, feature = "qa-media-folder-v3"))]
pub(crate) fn qa_probe(proof_path: &Path, package: &Path) -> io::Result<()> {
    // Never accept a profile/root or trust key from the caller. This example
    // always uses ephemeral storage and the compile-time QA catalog trust.
    let proof = bounded(proof_path, MAX_PROOF)?;
    let sandbox = tempfile::tempdir()?;
    let trust = super::distribution::configured_trust();
    let store = Store::new(sandbox.path(), trust)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| invalid("system clock"))?
        .as_secs() as i64;
    store.install(&proof, package, now, |paths, expected| {
        let mut command = crate::background_command(&paths.yt_dlp);
        command.args(["--ignore-config", "--no-plugin-dirs", "--version"]);
        command
            .current_dir(sandbox.path())
            .env_remove("PYTHONPATH")
            .env_remove("PYTHONHOME");
        let output = crate::command_output_with_timeout(
            &mut command,
            std::time::Duration::from_secs(30),
            "yt-dlp folder QA",
        )
        .map_err(io::Error::other)?;
        if !output.status.success() || String::from_utf8_lossy(&output.stdout).trim() != expected {
            return Err(invalid("yt-dlp health/version mismatch"));
        }
        Ok(())
    })?;
    let paths = store.resolve()?.ok_or_else(|| invalid("no QA runtime"))?;
    println!(
        "Verified signed runtime generation with entry points: yt-dlp, FFmpeg, FFprobe and Deno"
    );
    assert!(
        paths.yt_dlp.is_file()
            && paths.ffmpeg.is_file()
            && paths.ffprobe.is_file()
            && paths.deno.is_file()
    );
    Ok(())
}
#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod acquisition_recipe_qa;

mod reconstruct;

pub(crate) mod acquisition;
