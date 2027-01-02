use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{SystemTime, UNIX_EPOCH},
};
use zip::ZipArchive;

use crate::{tools::trust::TrustedKeys, MediaRuntimePaths};

#[cfg(test)]
mod tests;

pub(crate) mod catalog_key;
pub(crate) mod distribution;
// Compiled and tested in isolation; no production runtime activation yet.
#[allow(dead_code)]
mod folder_v3;
#[cfg(all(windows, feature = "qa-media-folder-v3"))]
pub(crate) use folder_v3::qa_probe as qa_folder_probe;
#[cfg(target_os = "linux")]
mod linux_test;

/// One full verified generation supplies extraction, processing and Deno.
pub(crate) struct VerifiedMediaChoiceSnapshot {
    pub(crate) identity: [u8; 32],
    pub(crate) runtime: MediaRuntimePaths,
    pub(crate) deno: Option<PathBuf>,
}

fn media_generation_identity(domain: &[u8], approved_inventory: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(domain);
    hash.update([0]);
    hash.update(approved_inventory);
    hash.finalize().into()
}

const COMPONENT_SCHEMA_VERSION: u32 = 1;
const MAX_PACKAGE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_COMPONENT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_COMPONENT_FILE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const POINTER_NAME: &str = "active.json";
const MANIFEST_NAME: &str = "component.json";
const CATALOG_PROOF_NAME: &str = "catalog.json";
const CATALOG_STATE_NAME: &str = ".catalog-state.json";
const LIBTORRENT_CATALOG_STATE_NAME: &str = ".catalog-state-v2.json";
const STAGING_DIR: &str = ".staging";

pub(crate) fn media_tools_required_error() -> String {
    missing_capability_error(Capability::MediaExtraction)
}

pub(crate) fn torrent_engine_required_error() -> String {
    missing_capability_error(Capability::Bittorrent)
}

pub(crate) fn missing_capability_error(capability: Capability) -> String {
    format!("CDM_MISSING_CAPABILITY:{}", capability.as_str())
}

static NEXT_STAGING_ID: AtomicU64 = AtomicU64::new(0);
static GLOBAL_COMPONENT_MANAGER: OnceLock<Arc<ComponentManager>> = OnceLock::new();

pub(crate) fn install_global(manager: Arc<ComponentManager>) {
    let _ = GLOBAL_COMPONENT_MANAGER.set(manager);
}

pub(crate) fn global() -> Option<&'static Arc<ComponentManager>> {
    GLOBAL_COMPONENT_MANAGER.get()
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ComponentId {
    MediaTools,
    TorrentEngine,
}

impl ComponentId {
    fn as_str(self) -> &'static str {
        match self {
            Self::MediaTools => "media-tools",
            Self::TorrentEngine => "torrent-engine",
        }
    }

    fn capabilities(self) -> &'static [Capability] {
        match self {
            Self::MediaTools => &[
                Capability::MediaExtraction,
                Capability::MediaMerge,
                Capability::MediaProbe,
                Capability::MediaTranscode,
                Capability::JsRuntime,
            ],
            Self::TorrentEngine => &[Capability::Bittorrent],
        }
    }

    fn catalog_artifacts(self, libtorrent: bool) -> &'static [RuntimeArtifact] {
        if self == Self::TorrentEngine && libtorrent {
            &[RuntimeArtifact::Libtorrent]
        } else {
            self.artifacts()
        }
    }

    fn artifacts(self) -> &'static [RuntimeArtifact] {
        match self {
            Self::MediaTools => &[
                RuntimeArtifact::YtDlp,
                RuntimeArtifact::Ffmpeg,
                RuntimeArtifact::Ffprobe,
                RuntimeArtifact::Deno,
            ],
            Self::TorrentEngine => &[RuntimeArtifact::Aria2],
        }
    }
}

impl fmt::Display for ComponentId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Capability {
    MediaExtraction,
    MediaMerge,
    MediaProbe,
    MediaTranscode,
    JsRuntime,
    Bittorrent,
}

impl Capability {
    pub(crate) fn component(self) -> ComponentId {
        match self {
            Self::MediaExtraction
            | Self::MediaMerge
            | Self::MediaProbe
            | Self::MediaTranscode
            | Self::JsRuntime => ComponentId::MediaTools,
            Self::Bittorrent => ComponentId::TorrentEngine,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::MediaExtraction => "media-extraction",
            Self::MediaMerge => "media-merge",
            Self::MediaProbe => "media-probe",
            Self::MediaTranscode => "media-transcode",
            Self::JsRuntime => "js-runtime",
            Self::Bittorrent => "bittorrent",
        }
    }

    fn artifact(self) -> RuntimeArtifact {
        match self {
            Self::MediaExtraction => RuntimeArtifact::YtDlp,
            Self::MediaMerge | Self::MediaTranscode => RuntimeArtifact::Ffmpeg,
            Self::MediaProbe => RuntimeArtifact::Ffprobe,
            Self::JsRuntime => RuntimeArtifact::Deno,
            Self::Bittorrent => RuntimeArtifact::Aria2,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ComponentState {
    Missing,
    Installed,
    Corrupted,
    UpdateAvailable,
    Preparing,
    Downloading,
    Verifying,
    Installing,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ComponentInstallPhase {
    Preparing,
    Download,
    Verify,
    Install,
    Activate,
    Done,
    Error,
    Cancelled,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComponentInstallProgress {
    pub(crate) component_id: ComponentId,
    pub(crate) phase: ComponentInstallPhase,
    pub(crate) bytes_downloaded: u64,
    pub(crate) total_bytes: Option<u64>,
    pub(crate) progress_ratio: Option<f64>,
    pub(crate) bytes_per_second: Option<f64>,
    pub(crate) error: Option<&'static str>,
}

struct ComponentOperationControl {
    phase: Mutex<ComponentInstallPhase>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
}

impl ComponentOperationControl {
    fn new() -> Self {
        Self {
            phase: Mutex::new(ComponentInstallPhase::Preparing),
            cancelled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    fn transition(&self, next: ComponentInstallPhase) -> Result<(), ComponentError> {
        let mut phase = self.phase.lock().map_err(|_| {
            ComponentError::InvalidPackage("component operation is unavailable".into())
        })?;
        if next == ComponentInstallPhase::Verify && self.cancelled.load(Ordering::Acquire) {
            return Err(ComponentError::Cancelled);
        }
        *phase = next;
        Ok(())
    }

    fn request_cancel(&self) -> Result<bool, ComponentError> {
        let phase = self.phase.lock().map_err(|_| {
            ComponentError::InvalidPackage("component operation is unavailable".into())
        })?;
        if *phase != ComponentInstallPhase::Download {
            return Ok(false);
        }
        self.cancelled.store(true, Ordering::Release);
        Ok(true)
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn cancellation_token(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.cancelled.clone()
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum RuntimeArtifact {
    YtDlp,
    Ffmpeg,
    Ffprobe,
    Deno,
    Aria2,
    Libtorrent,
}

impl RuntimeArtifact {
    fn filename(self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp.exe",
            Self::Ffmpeg => "ffmpeg.exe",
            Self::Ffprobe => "ffprobe.exe",
            Self::Deno => "deno.exe",
            Self::Aria2 => "aria2c.exe",
            Self::Libtorrent => "cdm-torrent-engine.exe",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ArtifactPin {
    artifact: RuntimeArtifact,
    filename: String,
    version: String,
    sha256: String,
    size: Option<u64>,
}

#[derive(Clone, Debug)]
pub(crate) struct RuntimePins {
    artifacts: HashMap<RuntimeArtifact, ArtifactPin>,
}

impl RuntimePins {
    pub(crate) fn embedded() -> Result<Self, ComponentError> {
        #[cfg(target_os = "linux")]
        if crate::is_test_edition() {
            return linux_test::runtime_pins();
        }
        let mut pins =
            Self::from_runtime_manifest(include_str!("../resources/bin/runtime-manifest.json"))?;
        if let (Some(hash), Some(size)) = (
            option_env!("CDM_TEST_LIBTORRENT_SHA256"),
            option_env!("CDM_TEST_LIBTORRENT_BYTES"),
        ) {
            if crate::is_test_edition() {
                pins.set_test_torrent_pin(hash, size)?;
            }
        }
        Ok(pins)
    }

    fn from_catalog_component(
        component: &distribution::CatalogComponent,
    ) -> Result<Self, ComponentError> {
        let expected = component.id.catalog_artifacts(
            component
                .files
                .first()
                .is_some_and(|file| file.artifact == RuntimeArtifact::Libtorrent),
        );
        if component.files.len() != expected.len() {
            return Err(ComponentError::InvalidManifest(
                "catalog file inventory does not match the component".into(),
            ));
        }
        let mut artifacts = HashMap::new();
        for (entry, artifact) in component.files.iter().zip(expected) {
            if entry.artifact != *artifact
                || entry.name != artifact.filename()
                || !is_version_token(&entry.version)
                || !is_sha256(&entry.sha256)
                || entry.size == 0
                || entry.size > MAX_COMPONENT_FILE_BYTES
                || artifacts.contains_key(artifact)
            {
                return Err(ComponentError::InvalidManifest(
                    "catalog runtime pin is invalid".into(),
                ));
            }
            artifacts.insert(
                *artifact,
                ArtifactPin {
                    artifact: *artifact,
                    filename: entry.name.clone(),
                    version: entry.version.clone(),
                    sha256: entry.sha256.clone(),
                    size: Some(entry.size),
                },
            );
        }
        Ok(Self { artifacts })
    }

    fn from_runtime_manifest(contents: &str) -> Result<Self, ComponentError> {
        let value: serde_json::Value =
            serde_json::from_str(contents.trim_start_matches('\u{feff}'))
                .map_err(|error| ComponentError::InvalidManifest(error.to_string()))?;
        let mut artifacts = HashMap::new();
        for (artifact, version_field, hash_field, version_mode) in [
            (RuntimeArtifact::YtDlp, "ytDlp.version", "ytDlp.sha256", 0),
            (
                RuntimeArtifact::Ffmpeg,
                "ffmpeg.version",
                "ffmpeg.ffmpegSha256",
                1,
            ),
            (
                RuntimeArtifact::Ffprobe,
                "ffmpeg.ffprobeVersion",
                "ffmpeg.ffprobeSha256",
                1,
            ),
            (
                RuntimeArtifact::Deno,
                "deno.version",
                "deno.executableSha256",
                2,
            ),
            (
                RuntimeArtifact::Aria2,
                "aria2.version",
                "aria2.executableSha256",
                3,
            ),
        ] {
            let raw_version = json_string(&value, version_field)?;
            let version = match version_mode {
                0 => raw_version.to_string(),
                1 | 3 => raw_version
                    .split_whitespace()
                    .nth(2)
                    .unwrap_or_default()
                    .to_string(),
                2 => raw_version
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_string(),
                _ => String::new(),
            };
            let hash = json_string(&value, hash_field)?.to_ascii_lowercase();
            if !is_version_token(&version) || !is_sha256(&hash) {
                return Err(ComponentError::InvalidManifest(format!(
                    "invalid pin for {}",
                    artifact.filename()
                )));
            }
            artifacts.insert(
                artifact,
                ArtifactPin {
                    artifact,
                    filename: artifact.filename().to_string(),
                    version,
                    sha256: hash,
                    size: None,
                },
            );
        }
        Ok(Self { artifacts })
    }

    fn set_test_torrent_pin(&mut self, hash: &str, size: &str) -> Result<(), ComponentError> {
        let size = size
            .parse::<u64>()
            .ok()
            .filter(|size| *size > 0 && *size <= MAX_COMPONENT_FILE_BYTES);
        if !is_sha256(hash) || size.is_none() {
            return Err(ComponentError::InvalidManifest(
                "invalid pinned Test torrent engine".into(),
            ));
        }
        let artifact = RuntimeArtifact::Libtorrent;
        self.artifacts.remove(&RuntimeArtifact::Aria2);
        self.artifacts.insert(
            artifact,
            ArtifactPin {
                artifact,
                filename: artifact.filename().into(),
                version: "2.1.3".into(),
                sha256: hash.to_ascii_lowercase(),
                size,
            },
        );
        Ok(())
    }

    fn files_for(&self, id: ComponentId) -> Vec<ComponentPackageFile> {
        let expected: &[RuntimeArtifact] = if id == ComponentId::TorrentEngine
            && self.pin(RuntimeArtifact::Libtorrent).is_some()
        {
            &[RuntimeArtifact::Libtorrent]
        } else {
            id.artifacts()
        };
        expected
            .iter()
            .filter_map(|artifact| self.artifacts.get(artifact))
            .map(|pin| ComponentPackageFile {
                artifact: pin.artifact,
                name: pin.filename.clone(),
                version: pin.version.clone(),
                sha256: pin.sha256.clone(),
                size: pin.size.unwrap_or_default(),
            })
            .collect()
    }

    fn pin(&self, artifact: RuntimeArtifact) -> Option<&ArtifactPin> {
        self.artifacts.get(&artifact)
    }

    #[cfg(test)]
    fn from_test_files<'a>(
        files: impl IntoIterator<Item = (RuntimeArtifact, &'static str, &'static str, &'a [u8])>,
    ) -> Self {
        let artifacts = files
            .into_iter()
            .map(|(artifact, filename, version, bytes)| {
                (
                    artifact,
                    ArtifactPin {
                        artifact,
                        filename: filename.to_string(),
                        version: version.to_string(),
                        sha256: sha256_bytes(bytes),
                        size: Some(bytes.len() as u64),
                    },
                )
            })
            .collect();
        Self { artifacts }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentPackageManifest {
    #[serde(rename = "schemaVersion")]
    pub(crate) schema_version: u32,
    pub(crate) id: ComponentId,
    pub(crate) version: String,
    pub(crate) capabilities: Vec<Capability>,
    #[serde(default)]
    pub(crate) dependencies: Vec<String>,
    pub(crate) files: Vec<ComponentPackageFile>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentPackageFile {
    pub(crate) artifact: RuntimeArtifact,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) sha256: String,
    pub(crate) size: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComponentStatus {
    pub(crate) id: ComponentId,
    pub(crate) state: ComponentState,
    pub(crate) schema_version: Option<u32>,
    pub(crate) version: Option<String>,
    pub(crate) directory: Option<PathBuf>,
    pub(crate) manifest: Option<ComponentPackageManifest>,
    pub(crate) error: Option<String>,
    #[serde(rename = "progressPercent")]
    pub(crate) progress_percent: Option<u8>,
    #[serde(rename = "availableVersion")]
    pub(crate) available_version: Option<String>,
    pub(crate) reclaimable_bytes: Option<u64>,
    pub(crate) local_test_package_bytes: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComponentPromptInfo {
    pub(crate) component_id: ComponentId,
    pub(crate) capability: Capability,
    pub(crate) purpose: &'static str,
    pub(crate) installed: bool,
    pub(crate) package_bytes: Option<u64>,
    pub(crate) local_test_package: bool,
}

#[derive(Debug)]
pub(crate) enum ComponentError {
    Io(io::Error),
    InvalidPackage(String),
    InvalidManifest(String),
    HashMismatch { filename: String },
    Missing(ComponentId),
    Corrupted(ComponentId),
    CapabilityUnavailable(Capability),
    Busy(ComponentId),
    Catalog(distribution::CatalogValidationError),
    CatalogFetch(distribution::CatalogFetchError),
    Download(distribution::AssetDownloadError),
    CatalogRollback,
    CatalogReplay,
    Downgrade,
    ImmutableVersionChanged,
    Cancelled,
}

impl fmt::Display for ComponentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "component storage operation failed: {error}"),
            Self::InvalidPackage(reason) => {
                write!(formatter, "invalid component package: {reason}")
            }
            Self::InvalidManifest(reason) => {
                write!(formatter, "invalid component manifest: {reason}")
            }
            Self::HashMismatch { filename } => {
                write!(formatter, "component file hash mismatch: {filename}")
            }
            Self::Missing(id) => write!(formatter, "component is missing: {id}"),
            Self::Corrupted(id) => write!(formatter, "component verification failed: {id}"),
            Self::CapabilityUnavailable(capability) => write!(
                formatter,
                "component capability is unavailable: {capability:?}"
            ),
            Self::Busy(id) => write!(formatter, "component operation is already active: {id}"),
            Self::Catalog(error) => write!(formatter, "component catalog rejected: {error}"),
            Self::CatalogFetch(error) => {
                write!(formatter, "component catalog fetch failed: {error:?}")
            }
            Self::Download(error) => write!(formatter, "component download failed: {error:?}"),
            Self::CatalogRollback => {
                formatter.write_str("component catalog sequence is older than the accepted catalog")
            }
            Self::CatalogReplay => {
                formatter.write_str("component catalog sequence was reused with different contents")
            }
            Self::Downgrade => {
                formatter.write_str("component update would downgrade the installed version")
            }
            Self::ImmutableVersionChanged => {
                formatter.write_str("catalog attempted to change an immutable component version")
            }
            Self::Cancelled => formatter.write_str("component download was cancelled"),
        }
    }
}

impl std::error::Error for ComponentError {}

impl From<io::Error> for ComponentError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ActivePointer {
    #[serde(rename = "schemaVersion")]
    schema_version: u32,
    directory: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    package_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    catalog_sequence: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    catalog_sha256: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CatalogSequenceState {
    schema_version: u32,
    sequence: u64,
    key_id: String,
    catalog_sha256: String,
}

#[cfg(all(windows, feature = "qa-media-folder-v3"))]
enum FolderStartup<'a> {
    Install { proof: &'a Path, package: &'a Path },
    Rollback,
    Resume,
}

pub(crate) struct ComponentManager {
    root: PathBuf,
    pins: Arc<RuntimePins>,
    operation: Mutex<()>,
    installing: Mutex<HashSet<ComponentId>>,
    activity: Mutex<HashMap<ComponentId, ComponentState>>,
    operations: Mutex<HashMap<ComponentId, Arc<ComponentOperationControl>>>,
    progress: Mutex<HashMap<ComponentId, u8>>,
    errors: Mutex<HashMap<ComponentId, String>>,
    catalog_trust: TrustedKeys,
    catalog_cache: Mutex<Option<distribution::VerifiedComponentCatalog>>,
    allow_loopback_http: bool,
    #[cfg(all(windows, feature = "qa-media-folder-v3"))]
    folder_session: Option<folder_v3::Session>,
    #[cfg(feature = "qa-media-speed-demo")]
    speed_demo_locked: bool,
}

impl ComponentManager {
    pub(crate) fn new(root: PathBuf, pins: RuntimePins) -> Result<Self, ComponentError> {
        Self::new_with_trust(root, pins, distribution::configured_trust())
    }

    fn new_with_trust(
        root: PathBuf,
        pins: RuntimePins,
        catalog_trust: TrustedKeys,
    ) -> Result<Self, ComponentError> {
        ensure_directory_without_reparse(&root)?;
        let root = fs::canonicalize(root)?;
        reject_reparse_path(&root)?;
        let staging_root = root.join(STAGING_DIR);
        let staging_setup = (|| -> Result<(), ComponentError> {
            ensure_directory_without_reparse(&staging_root)?;
            for entry in fs::read_dir(&staging_root)? {
                let entry = entry?;
                let path = entry.path();
                reject_reparse_path(&path)?;
                if entry.file_type()?.is_dir() {
                    remove_tree_without_reparse(&path)?;
                } else if entry.file_type()?.is_file() {
                    fs::remove_file(path)?;
                } else {
                    return Err(ComponentError::InvalidPackage(
                        "staging folder contains an unsupported filesystem entry".into(),
                    ));
                }
            }
            Ok(())
        })();
        let mut errors = HashMap::new();
        if let Err(error) = staging_setup {
            eprintln!("[components] startup staging recovery deferred: {error}");
            for id in [ComponentId::MediaTools, ComponentId::TorrentEngine] {
                errors.insert(id, "Component recovery required".into());
            }
        }
        Ok(Self {
            root,
            pins: Arc::new(pins),
            operation: Mutex::new(()),
            installing: Mutex::new(HashSet::new()),
            activity: Mutex::new(HashMap::new()),
            operations: Mutex::new(HashMap::new()),
            progress: Mutex::new(HashMap::new()),
            errors: Mutex::new(errors),
            catalog_trust,
            catalog_cache: Mutex::new(None),
            allow_loopback_http: distribution::ALLOW_LOOPBACK_HTTP,
            #[cfg(all(windows, feature = "qa-media-folder-v3"))]
            folder_session: None,
            #[cfg(feature = "qa-media-speed-demo")]
            speed_demo_locked: false,
        })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Stable and Linux builds never select folder storage. QA can lease a
    /// separately signed generation only before workers and global state exist.
    pub(crate) fn has_folder_session(&self) -> bool {
        #[cfg(all(windows, feature = "qa-media-folder-v3"))]
        return self.folder_session.is_some();
        #[cfg(not(all(windows, feature = "qa-media-folder-v3")))]
        false
    }

    #[cfg(all(windows, feature = "qa-media-folder-v3"))]
    pub(crate) fn prepare_qa_folder_startup(&mut self) -> Result<(), ComponentError> {
        let proof = std::env::var_os("CDM_QA_FOLDER_PROOF").map(PathBuf::from);
        let package = std::env::var_os("CDM_QA_FOLDER_PACKAGE").map(PathBuf::from);
        let rollback = match std::env::var("CDM_QA_FOLDER_ROLLBACK") {
            Ok(value) if value == "1" => true,
            Ok(_) => {
                return Err(ComponentError::InvalidPackage(
                    "invalid folder rollback flag".into(),
                ))
            }
            Err(std::env::VarError::NotPresent) => false,
            Err(_) => {
                return Err(ComponentError::InvalidPackage(
                    "invalid folder rollback flag".into(),
                ))
            }
        };
        let request = match (proof.as_deref(), package.as_deref(), rollback) {
            (Some(proof), Some(package), false) => FolderStartup::Install { proof, package },
            (None, None, true) => FolderStartup::Rollback,
            (None, None, false) => FolderStartup::Resume,
            _ => {
                return Err(ComponentError::InvalidPackage(
                    "supply both signed QA folder inputs, or request rollback alone".into(),
                ))
            }
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs() as i64;
        self.prepare_folder_session(request, now, |paths, expected| {
            let mut command = crate::background_command(&paths.yt_dlp);
            command
                .args(["--ignore-config", "--no-plugin-dirs", "--version"])
                .current_dir(
                    paths
                        .yt_dlp
                        .parent()
                        .ok_or_else(|| io::Error::other("missing folder entrypoint parent"))?,
                )
                .env_remove("PYTHONPATH")
                .env_remove("PYTHONHOME");
            let output = crate::command_output_with_timeout(
                &mut command,
                std::time::Duration::from_secs(30),
                "yt-dlp QA folder",
            )
            .map_err(io::Error::other)?;
            if !output.status.success()
                || String::from_utf8_lossy(&output.stdout).trim() != expected
            {
                return Err(io::Error::other("signed QA folder version probe failed"));
            }
            Ok(())
        })
    }

    #[cfg(all(windows, feature = "qa-media-folder-v3"))]
    fn prepare_folder_session(
        &mut self,
        request: FolderStartup<'_>,
        now: i64,
        health: impl FnOnce(&folder_v3::Paths, &str) -> io::Result<()>,
    ) -> Result<(), ComponentError> {
        if self.folder_session.is_some() {
            return Err(ComponentError::Busy(ComponentId::MediaTools));
        }
        // This runs before Arc/global publication; no media job or preparation
        // operation can see an intermediate generation.
        let store = folder_v3::Store::new(&self.root, self.catalog_trust.clone())?;
        match request {
            FolderStartup::Install { proof, package } => {
                store.install_from_signed_paths(proof, package, now, health)?
            }
            FolderStartup::Rollback => store.rollback()?,
            FolderStartup::Resume => {}
        }
        self.folder_session = store.open_session()?;
        Ok(())
    }

    pub(crate) fn speed_demo_active(&self) -> bool {
        #[cfg(feature = "qa-media-speed-demo")]
        return self.speed_demo_locked;
        #[cfg(not(feature = "qa-media-speed-demo"))]
        false
    }

    #[cfg(feature = "qa-media-speed-demo")]
    pub(crate) fn prepare_speed_demo(
        &mut self,
        profile: crate::speed_demo::Profile,
    ) -> Result<(), ComponentError> {
        use crate::speed_demo::{self, Profile};
        if self.speed_demo_locked || self.has_folder_session() {
            return Err(ComponentError::Busy(ComponentId::MediaTools));
        }
        let required = |name| -> Result<PathBuf, ComponentError> {
            let path = PathBuf::from(
                std::env::var_os(name)
                    .ok_or_else(|| io::Error::other("run supplied speed test launcher"))?,
            );
            if !path.is_absolute() {
                return Err(ComponentError::InvalidPackage(
                    "benchmark asset must be absolute".into(),
                ));
            }
            Ok(path)
        };
        let probe = |path: &Path, expected: &str| -> io::Result<()> {
            let mut command = crate::background_command(path);
            command
                .args(["--ignore-config", "--no-plugin-dirs", "--version"])
                .env_remove("PYTHONPATH")
                .env_remove("PYTHONHOME");
            let output = crate::command_output_with_timeout(
                &mut command,
                std::time::Duration::from_secs(30),
                "speed demo health",
            )
            .map_err(io::Error::other)?;
            if !output.status.success()
                || String::from_utf8_lossy(&output.stdout).trim() != expected
            {
                return Err(io::Error::other("benchmark runtime version mismatch"));
            }
            Ok(())
        };
        match profile {
            Profile::Baseline => {
                let package = required("CDM_SPEED_BASELINE_PACKAGE")?;
                reject_reparse_path(&package)?;
                if !is_regular_file_without_reparse(&package)
                    || fs::metadata(&package)?.len() != speed_demo::LEGACY_BYTES
                    || hash_file(&package)? != speed_demo::LEGACY_SHA256
                {
                    return Err(ComponentError::InvalidPackage(
                        "benchmark legacy package must match the official release SHA and size"
                            .into(),
                    ));
                }
                // Existing local package verifier checks every executable
                // against embedded immutable runtime pins, independently of
                // the input package digest.
                if self.read_active(ComponentId::MediaTools)?.is_none() {
                    self.install_component_from_package_for(ComponentId::MediaTools, &package)?;
                }
                let (directory, manifest, _) = self
                    .read_active(ComponentId::MediaTools)?
                    .ok_or(ComponentError::Missing(ComponentId::MediaTools))?;
                if manifest.version != "1.0.1" {
                    return Err(ComponentError::InvalidManifest(
                        "baseline version differs from pinned release".into(),
                    ));
                }
                validate_manifest(&manifest, &self.pins)?;
                self.verify_directory(ComponentId::MediaTools, &directory, &manifest, &self.pins)?;
                let runtime = self
                    .media_runtime_paths()
                    .ok_or(ComponentError::Corrupted(ComponentId::MediaTools))?;
                probe(&runtime.yt_dlp, "2026.08.19")?;
            }
            Profile::Optimized => {
                let store = folder_v3::Store::new(&self.root, speed_demo::trust()?)?
                    .expect_speed_demo_inventory()?;
                if !store.has_active()? {
                    let proof = required("CDM_SPEED_FOLDER_PROOF")?;
                    let package = required("CDM_SPEED_FOLDER_PACKAGE")?;
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_err(io::Error::other)?
                        .as_secs() as i64;
                    store.install_from_signed_paths(&proof, &package, now, |paths, expected| {
                        probe(&paths.yt_dlp, expected)
                    })?;
                }
                self.folder_session = store.open_session()?;
                if !self.has_folder_session() || self.media_runtime_paths().is_none() {
                    return Err(ComponentError::Corrupted(ComponentId::MediaTools));
                }
            }
        }
        self.speed_demo_locked = true;
        Ok(())
    }

    fn ensure_legacy_media_mutation_allowed(&self, id: ComponentId) -> Result<(), ComponentError> {
        if id == ComponentId::MediaTools && (self.has_folder_session() || self.speed_demo_active())
        {
            return Err(ComponentError::InvalidPackage("QA folder MediaTools is leased for this process; close CDM before updating or rolling back".into()));
        }
        Ok(())
    }

    pub(crate) fn media_runtime_paths(&self) -> Option<MediaRuntimePaths> {
        #[cfg(all(windows, feature = "qa-media-folder-v3"))]
        if let Some(session) = &self.folder_session {
            let (paths, _) = session.verified().ok()?;
            return Some(MediaRuntimePaths {
                yt_dlp: paths.yt_dlp,
                ffmpeg_dir: paths.ffmpeg.parent()?.to_path_buf(),
            });
        }
        let yt_dlp = self.resolve_capability(Capability::MediaExtraction).ok()?;
        let ffmpeg = self.resolve_capability(Capability::MediaMerge).ok()?;
        let ffprobe = self.resolve_capability(Capability::MediaProbe).ok()?;
        let ffmpeg_dir = ffmpeg.parent()?.to_path_buf();
        if ffprobe.parent()? != ffmpeg_dir {
            return None;
        }
        Some(MediaRuntimePaths { yt_dlp, ffmpeg_dir })
    }

    pub(crate) fn aria2_path(&self) -> Option<PathBuf> {
        self.resolve_capability(Capability::Bittorrent).ok()
    }

    pub(crate) fn list_components(&self) -> Vec<ComponentStatus> {
        [ComponentId::MediaTools, ComponentId::TorrentEngine]
            .into_iter()
            .map(|id| self.component_status(id))
            .collect()
    }

    pub(crate) fn component_status(&self, id: ComponentId) -> ComponentStatus {
        #[cfg(all(windows, feature = "qa-media-folder-v3"))]
        if id == ComponentId::MediaTools {
            if let Some(session) = &self.folder_session {
                let verified = session.verified();
                let (state, version, directory, error) = match verified {
                    Ok((paths, version)) => (ComponentState::Installed, Some(version), paths.ffmpeg.parent().map(Path::to_path_buf), None),
                    Err(_) => (ComponentState::Corrupted, None, None, Some("Signed QA folder generation failed verification; restart with verified rollback".into())),
                };
                return ComponentStatus {
                    id,
                    state,
                    schema_version: Some(2),
                    version,
                    directory,
                    manifest: None,
                    error,
                    progress_percent: None,
                    available_version: None,
                    reclaimable_bytes: None,
                    local_test_package_bytes: None,
                };
            }
        }

        let installing = self
            .installing
            .lock()
            .map(|items| items.contains(&id))
            .unwrap_or(false);
        let last_error = self
            .errors
            .lock()
            .ok()
            .and_then(|items| items.get(&id).cloned());
        let activity = self
            .activity
            .lock()
            .ok()
            .and_then(|items| items.get(&id).copied());
        let progress_percent = self
            .progress
            .lock()
            .ok()
            .and_then(|items| items.get(&id).copied());
        let test_package_bytes = self.local_test_package_bytes(id);
        let available_version = if test_package_bytes.is_some() {
            None
        } else {
            self.catalog_cache.lock().ok().and_then(|catalog| {
                catalog
                    .as_ref()
                    .and_then(|catalog| catalog.component(id))
                    .map(|component| component.version.clone())
            })
        };
        let active = self.read_active(id);
        let reclaimable_bytes = managed_tree_bytes(
            &self.component_root(id),
            id,
            &self.pins,
            active
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .map(|(_, _, pins)| pins),
        );
        let mut status = match active {
            Ok(Some((directory, manifest, pins))) => {
                match self.verify_directory(id, &directory, &manifest, &pins) {
                    Ok(()) => ComponentStatus {
                        id,
                        state: if id == ComponentId::TorrentEngine
                            && distribution::stable_libtorrent_enabled()
                            && pins.pin(RuntimeArtifact::Libtorrent).is_none()
                        {
                            ComponentState::Missing
                        } else {
                            ComponentState::Installed
                        },
                        schema_version: Some(manifest.schema_version),
                        version: Some(manifest.version.clone()),
                        directory: Some(directory),
                        manifest: Some(manifest),
                        error: None,
                        progress_percent,
                        available_version,
                        reclaimable_bytes: None,
                        local_test_package_bytes: None,
                    },
                    Err(_) => ComponentStatus {
                        id,
                        state: ComponentState::Corrupted,
                        schema_version: Some(manifest.schema_version),
                        version: Some(manifest.version.clone()),
                        directory: Some(directory),
                        manifest: Some(manifest),
                        error: Some("Component verification failed".into()),
                        progress_percent,
                        available_version,
                        reclaimable_bytes: None,
                        local_test_package_bytes: None,
                    },
                }
            }
            Ok(None) => ComponentStatus {
                id,
                state: if last_error.is_some() {
                    ComponentState::Error
                } else {
                    ComponentState::Missing
                },
                schema_version: None,
                version: None,
                directory: None,
                manifest: None,
                error: last_error,
                progress_percent,
                available_version,
                reclaimable_bytes: None,
                local_test_package_bytes: None,
            },
            Err(_) => ComponentStatus {
                id,
                state: ComponentState::Corrupted,
                schema_version: None,
                version: None,
                directory: None,
                manifest: None,
                error: Some("Component metadata is invalid".into()),
                progress_percent,
                available_version,
                reclaimable_bytes: None,
                local_test_package_bytes: None,
            },
        };
        if let Some(activity) = activity {
            status.state = activity;
        } else if installing {
            status.state = ComponentState::Installing;
        } else if let (Some(installed), Some(available)) =
            (&status.version, &status.available_version)
        {
            if distribution::validate_component_upgrade(installed, available).is_ok()
                && Version::parse(available).ok() > Version::parse(installed).ok()
            {
                status.state = ComponentState::UpdateAvailable;
            }
        }
        status.local_test_package_bytes = test_package_bytes;
        status.reclaimable_bytes = reclaimable_bytes;
        status
    }

    fn local_test_package_bytes(&self, id: ComponentId) -> Option<u64> {
        #[cfg(target_os = "linux")]
        if crate::is_test_edition() {
            return linux_test::bundle(id)
                .ok()
                .flatten()
                .map(|bundle| bundle.package_bytes);
        }
        if id != ComponentId::TorrentEngine || self.pins.pin(RuntimeArtifact::Libtorrent).is_none()
        {
            return None;
        }
        option_env!("CDM_TEST_LIBTORRENT_PACKAGE_BYTES")?
            .parse::<u64>()
            .ok()
            .filter(|size| *size > 0 && *size <= MAX_PACKAGE_BYTES)
    }

    pub(crate) fn component_prompt_info(&self, capability: Capability) -> ComponentPromptInfo {
        let component_id = capability.component();
        let test_bytes = self.local_test_package_bytes(component_id);
        let package_bytes = test_bytes.or_else(|| {
            self.catalog_cache
                .lock()
                .ok()
                .and_then(|catalog| Some(catalog.as_ref()?.component(component_id)?.package_bytes))
        });
        ComponentPromptInfo {
            component_id,
            capability,
            purpose: match component_id {
                ComponentId::MediaTools => "Descarga y procesamiento de medios",
                ComponentId::TorrentEngine => "Descargas BitTorrent",
            },
            installed: self.resolve_capability(capability).is_ok(),
            package_bytes,
            local_test_package: test_bytes.is_some(),
        }
    }

    pub(crate) fn verify_component(
        &self,
        id: ComponentId,
    ) -> Result<ComponentStatus, ComponentError> {
        Ok(self.component_status(id))
    }

    pub(crate) fn refresh_component_catalog(&self) -> Result<Vec<ComponentStatus>, ComponentError> {
        if self.speed_demo_active() {
            return Ok(self.list_components());
        }
        #[cfg(target_os = "linux")]
        if crate::is_test_edition() {
            return Ok(self.list_components());
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        self.refresh_component_catalog_at(
            distribution::active_catalog_endpoint(),
            now,
            distribution::ALLOW_LOOPBACK_HTTP,
        )
    }

    fn refresh_component_catalog_at(
        &self,
        endpoint: &str,
        now: i64,
        allow_loopback_http: bool,
    ) -> Result<Vec<ComponentStatus>, ComponentError> {
        let _operation = self.operation.lock().map_err(|_| {
            ComponentError::InvalidPackage("component manager is unavailable".into())
        })?;
        let bytes = distribution::fetch_catalog_bytes(endpoint, allow_loopback_http)
            .map_err(ComponentError::CatalogFetch)?;
        let verified = distribution::verify_component_catalog(
            &bytes,
            &self.catalog_trust,
            now,
            allow_loopback_http,
        )
        .map_err(ComponentError::Catalog)?;
        distribution::require_endpoint_catalog(endpoint, &verified)
            .map_err(ComponentError::Catalog)?;
        self.accept_catalog_sequence(&verified)?;
        *self.catalog_cache.lock().map_err(|_| {
            ComponentError::InvalidPackage("component manager is unavailable".into())
        })? = Some(verified);
        Ok(self.list_components())
    }

    pub(crate) fn install_component_from_catalog<F>(
        &self,
        id: ComponentId,
        progress: F,
    ) -> Result<ComponentStatus, ComponentError>
    where
        F: FnMut(ComponentInstallProgress),
    {
        self.ensure_legacy_media_mutation_allowed(id)?;
        #[cfg(target_os = "linux")]
        if crate::is_test_edition() {
            return Err(ComponentError::InvalidPackage(
                "CDM Linux Test uses only its pinned local component packages".into(),
            ));
        }
        if id == ComponentId::TorrentEngine && self.pins.pin(RuntimeArtifact::Libtorrent).is_some()
        {
            return Err(ComponentError::InvalidPackage(
                "this Test needs its pinned local torrent package".into(),
            ));
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        self.install_component_from_catalog_at(
            id,
            distribution::active_catalog_endpoint(),
            now,
            distribution::ALLOW_LOOPBACK_HTTP,
            progress,
        )
    }

    fn install_component_from_catalog_at<F>(
        &self,
        id: ComponentId,
        endpoint: &str,
        now: i64,
        allow_loopback_http: bool,
        mut progress: F,
    ) -> Result<ComponentStatus, ComponentError>
    where
        F: FnMut(ComponentInstallProgress),
    {
        let _operation = self.operation.lock().map_err(|_| {
            ComponentError::InvalidPackage("component manager is unavailable".into())
        })?;
        let control = Arc::new(ComponentOperationControl::new());
        self.operations
            .lock()
            .map_err(|_| ComponentError::InvalidPackage("component manager is unavailable".into()))?
            .insert(id, control.clone());
        self.set_activity(id, ComponentState::Preparing, None);
        self.errors.lock().ok().map(|mut errors| errors.remove(&id));
        let mut emit = |phase, downloaded, total, speed, error| {
            progress(ComponentInstallProgress {
                component_id: id,
                phase,
                bytes_downloaded: downloaded,
                total_bytes: total,
                progress_ratio: total.map(|total| {
                    if total == 0 {
                        0.0
                    } else {
                        (downloaded as f64 / total as f64).clamp(0.0, 1.0)
                    }
                }),
                bytes_per_second: speed,
                error,
            });
        };
        emit(ComponentInstallPhase::Preparing, 0, None, None, None);
        let mut last_downloaded = 0_u64;
        let mut last_total = None;
        let result = (|| {
            let catalog_bytes = distribution::fetch_catalog_bytes(endpoint, allow_loopback_http)
                .map_err(ComponentError::CatalogFetch)?;
            let verified = distribution::verify_component_catalog(
                &catalog_bytes,
                &self.catalog_trust,
                now,
                allow_loopback_http,
            )
            .map_err(ComponentError::Catalog)?;
            distribution::require_endpoint_catalog(endpoint, &verified)
                .map_err(ComponentError::Catalog)?;
            self.accept_catalog_sequence(&verified)?;
            let component = verified
                .component(id)
                .cloned()
                .ok_or(ComponentError::Catalog(
                    distribution::CatalogValidationError::InvalidComponent,
                ))?;
            *self.catalog_cache.lock().map_err(|_| {
                ComponentError::InvalidPackage("component manager is unavailable".into())
            })? = Some(verified.clone());

            if let Some((_, active_manifest, _)) = self.read_active(id)? {
                distribution::validate_component_upgrade(
                    &active_manifest.version,
                    &component.version,
                )
                .map_err(|error| match error {
                    distribution::CatalogValidationError::Downgrade => ComponentError::Downgrade,
                    other => ComponentError::Catalog(other),
                })?;
                if active_manifest.version == component.version
                    && active_manifest.files != component.files
                {
                    return Err(ComponentError::ImmutableVersionChanged);
                }
            }

            let pins = RuntimePins::from_catalog_component(&component)?;
            control.transition(ComponentInstallPhase::Download)?;
            self.set_activity(id, ComponentState::Downloading, Some(0));
            last_total = Some(component.package_bytes);
            emit(
                ComponentInstallPhase::Download,
                0,
                Some(component.package_bytes),
                None,
                None,
            );
            let staging_root = self.root.join(STAGING_DIR);
            ensure_directory_without_reparse(&staging_root)?;
            let download_directory = staging_root.join(unique_leaf("component-download"));
            ensure_directory_without_reparse(&download_directory)?;
            let _download_cleanup = InstallCleanupGuard::new(download_directory.clone());
            let package_path = download_directory.join(&component.asset_name);
            let download_request = distribution::AssetDownloadRequest {
                url: &component.package_url,
                release_tag: &component.release_tag,
                asset_name: &component.asset_name,
                destination: &package_path,
                expected_size: component.package_bytes,
                expected_sha256: &component.package_sha256,
                maximum_size: MAX_PACKAGE_BYTES,
                allow_loopback_http,
            };
            distribution::download_asset_to_path(
                &download_request,
                |update| match update {
                    distribution::AssetDownloadUpdate::Bytes(received) => {
                        // Retain exact bytes for terminal events even between ticks.
                        last_downloaded = received;
                    }
                    distribution::AssetDownloadUpdate::Sample {
                        bytes: received,
                        bytes_per_second,
                    } => {
                        let percent = received
                            .saturating_mul(100)
                            .checked_div(component.package_bytes)
                            .unwrap_or(0)
                            .min(100) as u8;
                        self.set_activity(id, ComponentState::Downloading, Some(percent));
                        emit(
                            ComponentInstallPhase::Download,
                            received,
                            Some(component.package_bytes),
                            Some(bytes_per_second),
                            None,
                        );
                    }
                },
                control.cancellation_token(),
            )
            .map_err(ComponentError::Download)?;
            control.transition(ComponentInstallPhase::Verify)?;
            self.set_activity(id, ComponentState::Verifying, Some(100));
            emit(
                ComponentInstallPhase::Verify,
                component.package_bytes,
                Some(component.package_bytes),
                None,
                None,
            );
            let package = self.validate_package_with_pins(&package_path, &pins)?;
            if package.package_sha256 != component.package_sha256
                || package.manifest.id != id
                || package.manifest.version != component.version
                || package.manifest.capabilities != component.capabilities
                || package.manifest.files != component.files
            {
                return Err(ComponentError::InvalidManifest(
                    "downloaded package differs from the signed catalog".into(),
                ));
            }
            control.transition(ComponentInstallPhase::Install)?;
            self.set_activity(id, ComponentState::Installing, Some(100));
            emit(
                ComponentInstallPhase::Install,
                component.package_bytes,
                Some(component.package_bytes),
                None,
                None,
            );
            let mut activate = || {
                let _ = control.transition(ComponentInstallPhase::Activate);
                emit(
                    ComponentInstallPhase::Activate,
                    component.package_bytes,
                    Some(component.package_bytes),
                    None,
                    None,
                );
            };
            self.install_validated_package(
                package,
                &pins,
                Some(&verified.original_bytes),
                Some(verified.signed.payload.sequence),
                Some(&mut activate),
            )?;
            Ok(())
        })();
        self.clear_activity(id);
        self.operations
            .lock()
            .ok()
            .map(|mut operations| operations.remove(&id));
        match result {
            Ok(()) => {
                emit(
                    ComponentInstallPhase::Done,
                    last_downloaded,
                    last_total,
                    None,
                    None,
                );
                Ok(self.component_status(id))
            }
            Err(error) => {
                let phase = if matches!(
                    error,
                    ComponentError::Cancelled
                        | ComponentError::Download(distribution::AssetDownloadError::Cancelled)
                ) {
                    ComponentInstallPhase::Cancelled
                } else {
                    ComponentInstallPhase::Error
                };
                emit(
                    phase,
                    last_downloaded,
                    last_total,
                    None,
                    Some(if phase == ComponentInstallPhase::Cancelled {
                        "cancelled"
                    } else {
                        "operation_failed"
                    }),
                );
                if self.read_active(id).ok().flatten().is_none() {
                    if let Ok(mut errors) = self.errors.lock() {
                        errors.insert(id, "Component installation failed".into());
                    }
                }
                Err(error)
            }
        }
    }

    pub(crate) fn cancel_component_install(&self, id: ComponentId) -> Result<bool, ComponentError> {
        let operation = self
            .operations
            .lock()
            .map_err(|_| ComponentError::InvalidPackage("component manager is unavailable".into()))?
            .get(&id)
            .cloned();
        match operation {
            Some(operation) => operation.request_cancel(),
            None => Ok(false),
        }
    }

    fn set_activity(&self, id: ComponentId, state: ComponentState, progress: Option<u8>) {
        if let Ok(mut activity) = self.activity.lock() {
            activity.insert(id, state);
        }
        if let Ok(mut values) = self.progress.lock() {
            if let Some(progress) = progress {
                values.insert(id, progress);
            } else {
                values.remove(&id);
            }
        }
    }

    fn clear_activity(&self, id: ComponentId) {
        if let Ok(mut activity) = self.activity.lock() {
            activity.remove(&id);
        }
        if let Ok(mut values) = self.progress.lock() {
            values.remove(&id);
        }
    }

    fn accept_catalog_sequence(
        &self,
        catalog: &distribution::VerifiedComponentCatalog,
    ) -> Result<(), ComponentError> {
        let state_path = self
            .root
            .join(if catalog.signed.payload.catalog_version == "2" {
                LIBTORRENT_CATALOG_STATE_NAME
            } else {
                CATALOG_STATE_NAME
            });
        let digest = sha256_bytes(&catalog.original_bytes);
        if state_path.exists() {
            reject_reparse_path(&state_path)?;
            let current: CatalogSequenceState = serde_json::from_slice(&fs::read(&state_path)?)
                .map_err(|error| ComponentError::InvalidManifest(error.to_string()))?;
            if current.schema_version != 1 || !is_sha256(&current.catalog_sha256) {
                return Err(ComponentError::InvalidManifest(
                    "catalog sequence state is invalid".into(),
                ));
            }
            if catalog.signed.payload.sequence < current.sequence {
                return Err(ComponentError::CatalogRollback);
            }
            if catalog.signed.payload.sequence == current.sequence
                && digest != current.catalog_sha256
            {
                return Err(ComponentError::CatalogReplay);
            }
            if catalog.signed.payload.sequence == current.sequence {
                return Ok(());
            }
        }
        let state = CatalogSequenceState {
            schema_version: 1,
            sequence: catalog.signed.payload.sequence,
            key_id: catalog.signed.payload.key_id.clone(),
            catalog_sha256: digest,
        };
        let bytes = serde_json::to_vec(&state)
            .map_err(|error| ComponentError::InvalidManifest(error.to_string()))?;
        write_atomic_file(&state_path, &bytes)?;
        Ok(())
    }

    pub(crate) fn resolve_capability(
        &self,
        capability: Capability,
    ) -> Result<PathBuf, ComponentError> {
        let id = capability.component();
        #[cfg(all(windows, feature = "qa-media-folder-v3"))]
        if id == ComponentId::MediaTools {
            if let Some(session) = &self.folder_session {
                let (paths, _) = session
                    .verified()
                    .map_err(|_| ComponentError::Corrupted(id))?;
                return Ok(match capability {
                    Capability::MediaExtraction => paths.yt_dlp,
                    Capability::MediaMerge | Capability::MediaTranscode => paths.ffmpeg,
                    Capability::MediaProbe => paths.ffprobe,
                    Capability::JsRuntime => paths.deno,
                    Capability::Bittorrent => {
                        return Err(ComponentError::CapabilityUnavailable(capability))
                    }
                });
            }
        }
        let status = self.component_status(id);
        match status.state {
            ComponentState::Missing | ComponentState::Error => {
                return Err(ComponentError::Missing(id))
            }
            ComponentState::Corrupted => return Err(ComponentError::Corrupted(id)),
            ComponentState::Preparing
            | ComponentState::Downloading
            | ComponentState::Verifying
            | ComponentState::Installing => return Err(ComponentError::Busy(id)),
            ComponentState::Installed | ComponentState::UpdateAvailable => {}
        }
        let (directory, manifest, pins) =
            self.read_active(id)?.ok_or(ComponentError::Missing(id))?;
        let artifact = if capability == Capability::Bittorrent
            && pins.pin(RuntimeArtifact::Libtorrent).is_some()
        {
            RuntimeArtifact::Libtorrent
        } else {
            capability.artifact()
        };
        if capability == Capability::Bittorrent
            && distribution::stable_libtorrent_enabled()
            && artifact != RuntimeArtifact::Libtorrent
        {
            return Err(ComponentError::CapabilityUnavailable(capability));
        }
        let pin = pins
            .pin(artifact)
            .ok_or(ComponentError::CapabilityUnavailable(capability))?;
        if !manifest.files.iter().any(|file| {
            file.artifact == pin.artifact
                && file.name == pin.filename
                && file.version == pin.version
                && file.sha256 == pin.sha256
        }) {
            return Err(ComponentError::Corrupted(id));
        }
        let path = directory.join(&pin.filename);
        if !is_regular_file_without_reparse(&path) || hash_file(&path)? != pin.sha256 {
            return Err(ComponentError::Corrupted(id));
        }
        Ok(path)
    }

    pub(crate) fn resolve_media_search_tools(
        &self,
    ) -> Result<(PathBuf, Option<PathBuf>), ComponentError> {
        let snapshot = self.resolve_media_choice_snapshot()?;
        Ok((snapshot.runtime.yt_dlp, snapshot.deno))
    }

    pub(crate) fn resolve_media_choice_snapshot(
        &self,
    ) -> Result<VerifiedMediaChoiceSnapshot, ComponentError> {
        let id = ComponentId::MediaTools;
        #[cfg(all(windows, feature = "qa-media-folder-v3"))]
        if let Some(session) = &self.folder_session {
            let (paths, _, proof_sha256) = session
                .verified_with_identity()
                .map_err(|_| ComponentError::Corrupted(id))?;
            return Ok(VerifiedMediaChoiceSnapshot {
                identity: media_generation_identity(b"cdm-folder-v3", proof_sha256.as_bytes()),
                runtime: MediaRuntimePaths {
                    yt_dlp: paths.yt_dlp,
                    ffmpeg_dir: paths
                        .ffmpeg
                        .parent()
                        .ok_or(ComponentError::Corrupted(id))?
                        .to_path_buf(),
                },
                deno: Some(paths.deno),
            });
        }
        let installing = self
            .installing
            .lock()
            .map_err(|_| ComponentError::Busy(id))?
            .contains(&id);
        let active_operation = self
            .activity
            .lock()
            .map_err(|_| ComponentError::Busy(id))?
            .contains_key(&id);
        if installing || active_operation {
            return Err(ComponentError::Busy(id));
        }

        let Some((directory, manifest, pins)) = self
            .read_active(id)
            .map_err(|_| ComponentError::Corrupted(id))?
        else {
            return Err(ComponentError::Missing(id));
        };
        self.verify_directory(id, &directory, &manifest, &pins)
            .map_err(|_| ComponentError::Corrupted(id))?;

        let resolve_path = |capability: Capability| -> Result<PathBuf, ComponentError> {
            let artifact = capability.artifact();
            let pin = pins
                .pin(artifact)
                .ok_or(ComponentError::CapabilityUnavailable(capability))?;
            let file = manifest
                .files
                .iter()
                .find(|file| file.artifact == artifact)
                .ok_or(ComponentError::CapabilityUnavailable(capability))?;
            if pin.filename != file.name || pin.version != file.version || pin.sha256 != file.sha256
            {
                return Err(ComponentError::Corrupted(id));
            }
            Ok(directory.join(&file.name))
        };

        let yt_dlp = resolve_path(Capability::MediaExtraction)?;
        let js_runtime = manifest
            .capabilities
            .contains(&Capability::JsRuntime)
            .then(|| resolve_path(Capability::JsRuntime))
            .transpose()?;
        let ffmpeg = resolve_path(Capability::MediaMerge)?;
        let ffprobe = resolve_path(Capability::MediaProbe)?;
        let ffmpeg_dir = ffmpeg
            .parent()
            .ok_or(ComponentError::Corrupted(id))?
            .to_path_buf();
        if ffprobe.parent() != Some(ffmpeg_dir.as_path()) {
            return Err(ComponentError::Corrupted(id));
        }
        // The manifest comes from the same read_active/verify_directory
        // operation, including signed catalog equality or embedded pins.
        // Hash the approved inventory, not an unverified filesystem path.
        let inventory = serde_json::to_vec(&manifest)
            .map_err(|error| ComponentError::InvalidManifest(error.to_string()))?;
        Ok(VerifiedMediaChoiceSnapshot {
            identity: media_generation_identity(b"cdm-legacy-v1-v2", &inventory),
            runtime: MediaRuntimePaths { yt_dlp, ffmpeg_dir },
            deno: js_runtime,
        })
    }

    pub(crate) fn install_component_from_package(
        &self,
        package_path: &Path,
    ) -> Result<ComponentStatus, ComponentError> {
        let _operation = self.operation.lock().map_err(|_| {
            ComponentError::InvalidPackage("component manager is unavailable".into())
        })?;
        let package = self.validate_package(package_path)?;
        let id = package.manifest.id;
        self.ensure_legacy_media_mutation_allowed(id)?;
        self.installing
            .lock()
            .map_err(|_| ComponentError::InvalidPackage("component manager is unavailable".into()))?
            .insert(id);
        self.errors
            .lock()
            .map_err(|_| ComponentError::InvalidPackage("component manager is unavailable".into()))?
            .remove(&id);
        let result = self.install_validated_package(package, &self.pins, None, None, None);
        self.installing
            .lock()
            .ok()
            .map(|mut items| items.remove(&id));
        match result {
            Ok(()) => Ok(self.component_status(id)),
            Err(error) => {
                if self.read_active(id).ok().flatten().is_none() {
                    if let Ok(mut errors) = self.errors.lock() {
                        errors.insert(id, "Installation failed".into());
                    }
                }
                Err(error)
            }
        }
    }

    pub(crate) fn install_component_from_package_for(
        &self,
        expected_id: ComponentId,
        package_path: &Path,
    ) -> Result<ComponentStatus, ComponentError> {
        self.ensure_legacy_media_mutation_allowed(expected_id)?;
        let package = match self.validate_package(package_path) {
            Ok(package) => package,
            Err(error) => {
                self.record_install_error_if_missing(expected_id);
                return Err(error);
            }
        };
        if package.manifest.id != expected_id {
            self.record_install_error_if_missing(expected_id);
            return Err(ComponentError::InvalidManifest(
                "package does not match the selected component".into(),
            ));
        }
        self.install_component_from_package(package_path)
    }

    pub(crate) fn repair_component(
        &self,
        id: ComponentId,
        package_path: &Path,
    ) -> Result<ComponentStatus, ComponentError> {
        self.ensure_legacy_media_mutation_allowed(id)?;
        let package = self.validate_package(package_path)?;
        if package.manifest.id != id {
            return Err(ComponentError::InvalidManifest(
                "package does not match requested component".into(),
            ));
        }
        self.install_component_from_package(package_path)
    }

    pub(crate) fn remove_component(&self, id: ComponentId) -> Result<(), ComponentError> {
        self.ensure_legacy_media_mutation_allowed(id)?;
        if self
            .operations
            .lock()
            .map_err(|_| ComponentError::InvalidPackage("component manager is unavailable".into()))?
            .contains_key(&id)
        {
            return Err(ComponentError::Busy(id));
        }
        let _operation = self
            .operation
            .try_lock()
            .map_err(|_| ComponentError::Busy(id))?;
        let component_root = self.component_root(id);
        if !component_root.exists() {
            return Ok(());
        }
        let active = self.read_active(id).ok().flatten();
        let active_pins = active.as_ref().map(|(_, _, pins)| pins);
        let (files, version_directories) =
            inspect_managed_component_tree(&component_root, id, &self.pins, active_pins)?;
        for file in files {
            fs::remove_file(file)?;
        }
        for directory in version_directories.into_iter().rev() {
            fs::remove_dir(directory)?;
        }
        fs::remove_dir(component_root)?;
        if let Ok(mut errors) = self.errors.lock() {
            errors.remove(&id);
        }
        Ok(())
    }

    fn record_install_error_if_missing(&self, id: ComponentId) {
        if self.read_active(id).ok().flatten().is_none() {
            if let Ok(mut errors) = self.errors.lock() {
                errors.insert(id, "Installation failed".into());
            }
        }
    }

    fn install_validated_package(
        &self,
        package: ValidatedPackage,
        pins: &RuntimePins,
        catalog_proof: Option<&[u8]>,
        catalog_sequence: Option<u64>,
        on_activate: Option<&mut dyn FnMut()>,
    ) -> Result<(), ComponentError> {
        let id = package.manifest.id;
        let staging_root = self.root.join(STAGING_DIR);
        ensure_directory_without_reparse(&staging_root)?;
        let component_root = self.component_root(id);
        ensure_directory_without_reparse(&component_root)?;
        let versions_root = component_root.join("versions");
        ensure_directory_without_reparse(&versions_root)?;
        let staging = staging_root.join(unique_leaf(id.as_str()));
        fs::create_dir(&staging)?;
        let mut cleanup = InstallCleanupGuard::new(staging.clone());
        let mut archive = ZipArchive::new(File::open(&package.path)?)
            .map_err(|error| ComponentError::InvalidPackage(error.to_string()))?;
        extract_validated_files(&mut archive, &staging, &package.manifest, pins)?;
        let manifest_bytes = serde_json::to_vec_pretty(&package.manifest)
            .map_err(|error| ComponentError::InvalidManifest(error.to_string()))?;
        let mut manifest_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(staging.join(MANIFEST_NAME))?;
        manifest_file.write_all(&manifest_bytes)?;
        manifest_file.sync_all()?;
        drop(manifest_file);
        if let Some(proof) = catalog_proof {
            let mut proof_file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(staging.join(CATALOG_PROOF_NAME))?;
            proof_file.write_all(proof)?;
            proof_file.sync_all()?;
        }
        for entry in &package.manifest.files {
            let path = staging.join(&entry.name);
            if !is_regular_file_without_reparse(&path) || hash_file(&path)? != entry.sha256 {
                return Err(ComponentError::HashMismatch {
                    filename: entry.name.clone(),
                });
            }
        }
        sync_directory(&staging)?;

        let base_leaf = format!(
            "{}-{}",
            package.manifest.version,
            &package.package_sha256[..16]
        );
        let final_directory = choose_version_directory(&versions_root, &base_leaf)?;
        fs::rename(&staging, &final_directory)?;
        cleanup.set_install_directory(final_directory.clone());
        sync_directory(&versions_root)?;
        let pointer = ActivePointer {
            schema_version: COMPONENT_SCHEMA_VERSION,
            directory: final_directory
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            package_sha256: Some(package.package_sha256.clone()),
            catalog_sequence,
            catalog_sha256: catalog_proof.map(sha256_bytes),
        };
        let pointer_path = component_root.join(POINTER_NAME);
        let pointer_tmp = component_root.join(format!("{POINTER_NAME}.{}.tmp", unique_leaf("ptr")));
        let mut pointer_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pointer_tmp)?;
        cleanup.set_pointer_temp(pointer_tmp.clone());
        pointer_file.write_all(
            &serde_json::to_vec(&pointer)
                .map_err(|error| ComponentError::InvalidManifest(error.to_string()))?,
        )?;
        pointer_file.sync_all()?;
        drop(pointer_file);
        if let Some(on_activate) = on_activate {
            on_activate();
        }
        atomic_replace(&pointer_tmp, &pointer_path)?;
        cleanup.commit();
        if let Err(error) = sync_directory(&component_root) {
            eprintln!("[components] active pointer installed but directory sync failed: {error}");
        }
        Ok(())
    }

    fn validate_package(&self, package_path: &Path) -> Result<ValidatedPackage, ComponentError> {
        let package = self.validate_package_with_pins(package_path, &self.pins)?;
        if package.manifest.id == ComponentId::TorrentEngine
            && distribution::stable_libtorrent_enabled()
        {
            return Err(ComponentError::InvalidPackage(
                "the stable Torrent Engine must be installed from the signed catalog".into(),
            ));
        }
        Ok(package)
    }

    fn validate_package_with_pins(
        &self,
        package_path: &Path,
        pins: &RuntimePins,
    ) -> Result<ValidatedPackage, ComponentError> {
        let metadata = fs::symlink_metadata(package_path)?;
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || is_reparse_metadata(&metadata)
        {
            return Err(ComponentError::InvalidPackage(
                "package must be a regular, non-linked file".into(),
            ));
        }
        if metadata.len() == 0 || metadata.len() > MAX_PACKAGE_BYTES {
            return Err(ComponentError::InvalidPackage(
                "package size is outside the allowed range".into(),
            ));
        }
        let mut archive = ZipArchive::new(File::open(package_path)?)
            .map_err(|error| ComponentError::InvalidPackage(error.to_string()))?;
        let names = validate_archive_entries(&mut archive)?;
        if !names.contains(MANIFEST_NAME) {
            return Err(ComponentError::InvalidPackage(
                "package manifest is missing".into(),
            ));
        }
        let manifest_bytes = read_manifest(&mut archive)?;
        let manifest: ComponentPackageManifest = serde_json::from_slice(&manifest_bytes)
            .map_err(|error| ComponentError::InvalidManifest(error.to_string()))?;
        validate_manifest(&manifest, pins)?;
        let expected_names = manifest
            .files
            .iter()
            .map(|file| file.name.as_str())
            .chain([MANIFEST_NAME])
            .collect::<HashSet<_>>();
        if names.len() != expected_names.len()
            || names
                .iter()
                .any(|name| !expected_names.contains(name.as_str()))
        {
            return Err(ComponentError::InvalidPackage(
                "package contains missing or unlisted files".into(),
            ));
        }
        for file in &manifest.files {
            let entry = archive
                .by_name(&file.name)
                .map_err(|error| ComponentError::InvalidPackage(error.to_string()))?;
            if entry.size() != file.size || file.size == 0 || file.size > MAX_COMPONENT_FILE_BYTES {
                return Err(ComponentError::InvalidPackage(format!(
                    "invalid size for {}",
                    file.name
                )));
            }
            let pin = pins
                .pin(file.artifact)
                .ok_or_else(|| ComponentError::InvalidManifest("runtime pin is missing".into()))?;
            if pin.size.is_some_and(|size| size != file.size) {
                return Err(ComponentError::InvalidManifest(format!(
                    "catalog size does not match {}",
                    file.name
                )));
            }
        }
        let package_sha256 = hash_file(package_path)?;
        #[cfg(target_os = "linux")]
        if crate::is_test_edition() {
            let expected = linux_test::bundle(manifest.id)?.ok_or_else(|| {
                ComponentError::InvalidPackage("No pinned Linux Test package".into())
            })?;
            if package_sha256 != expected.package_sha256
                || metadata.len() != expected.package_bytes
                || manifest != expected.manifest
            {
                return Err(ComponentError::InvalidPackage(
                    "Package differs from the pinned Linux Test bundle".into(),
                ));
            }
        }
        Ok(ValidatedPackage {
            path: package_path.to_path_buf(),
            manifest,
            package_sha256,
        })
    }

    fn read_active(
        &self,
        id: ComponentId,
    ) -> Result<Option<(PathBuf, ComponentPackageManifest, RuntimePins)>, ComponentError> {
        let component_root = self.component_root(id);
        if !component_root.exists() {
            return Ok(None);
        }
        reject_reparse_path(&component_root)?;
        let pointer_path = component_root.join(POINTER_NAME);
        if !pointer_path.exists() {
            return Ok(None);
        }
        reject_reparse_path(&pointer_path)?;
        let pointer: ActivePointer = serde_json::from_slice(&fs::read(&pointer_path)?)
            .map_err(|error| ComponentError::InvalidManifest(error.to_string()))?;
        if pointer.schema_version != COMPONENT_SCHEMA_VERSION
            || !valid_directory_leaf(&pointer.directory)
        {
            return Err(ComponentError::InvalidManifest(
                "active pointer is invalid".into(),
            ));
        }
        let version_root = component_root.join("versions");
        reject_reparse_path(&version_root)?;
        let directory = version_root.join(&pointer.directory);
        reject_reparse_path(&directory)?;
        if !directory.is_dir() {
            return Err(ComponentError::InvalidManifest(
                "active component directory is missing".into(),
            ));
        }
        let proof_path = directory.join(CATALOG_PROOF_NAME);
        let catalog_pin = match (pointer.catalog_sequence, pointer.catalog_sha256.as_deref()) {
            (Some(sequence), Some(expected_catalog_hash)) => {
                if !valid_directory_leaf(&pointer.directory)
                    || !pointer.package_sha256.as_deref().is_some_and(is_sha256)
                    || !is_sha256(expected_catalog_hash)
                    || !is_regular_file_without_reparse(&proof_path)
                    || hash_file(&proof_path)? != expected_catalog_hash
                {
                    return Err(ComponentError::InvalidManifest(
                        "signed component proof is missing or invalid".into(),
                    ));
                }
                let proof_bytes = fs::read(&proof_path)?;
                let verified = distribution::verify_persisted_catalog_snapshot(
                    &proof_bytes,
                    &self.catalog_trust,
                    self.allow_loopback_http,
                )
                .map_err(ComponentError::Catalog)?;
                if verified.signed.payload.sequence != sequence {
                    return Err(ComponentError::InvalidManifest(
                        "signed component proof sequence does not match the active pointer".into(),
                    ));
                }
                let catalog_component = verified.component(id).ok_or(ComponentError::Catalog(
                    distribution::CatalogValidationError::InvalidComponent,
                ))?;
                if Some(catalog_component.package_sha256.as_str())
                    != pointer.package_sha256.as_deref()
                {
                    return Err(ComponentError::InvalidManifest(
                        "signed catalog does not approve the active component package".into(),
                    ));
                }
                let manifest_bytes = fs::read(directory.join(MANIFEST_NAME))?;
                let active_manifest: ComponentPackageManifest =
                    serde_json::from_slice(&manifest_bytes)
                        .map_err(|error| ComponentError::InvalidManifest(error.to_string()))?;
                if active_manifest.id != id
                    || active_manifest.version != catalog_component.version
                    || active_manifest.capabilities != catalog_component.capabilities
                    || active_manifest.files != catalog_component.files
                {
                    return Err(ComponentError::InvalidManifest(
                        "active manifest differs from the signed catalog".into(),
                    ));
                }
                Some(RuntimePins::from_catalog_component(catalog_component)?)
            }
            (None, None) => {
                if pointer.catalog_sha256.is_some()
                    || proof_path.exists()
                    || pointer
                        .package_sha256
                        .as_deref()
                        .is_some_and(|hash| !is_sha256(hash))
                {
                    return Err(ComponentError::InvalidManifest(
                        "local component pointer contains unexpected catalog metadata".into(),
                    ));
                }
                None
            }
            _ => {
                return Err(ComponentError::InvalidManifest(
                    "active pointer has incomplete catalog metadata".into(),
                ));
            }
        };
        let manifest_path = directory.join(MANIFEST_NAME);
        reject_reparse_path(&manifest_path)?;
        let manifest: ComponentPackageManifest = serde_json::from_slice(&fs::read(manifest_path)?)
            .map_err(|error| ComponentError::InvalidManifest(error.to_string()))?;
        #[cfg(target_os = "linux")]
        if crate::is_test_edition() {
            let approved = linux_test::bundle(id)?.filter(|expected| {
                expected.manifest == manifest
                    && Some(expected.package_sha256.as_str()) == pointer.package_sha256.as_deref()
            });
            if approved.is_none() || catalog_pin.is_some() {
                return Err(ComponentError::Corrupted(id));
            }
        }
        let pins = catalog_pin.unwrap_or_else(|| (*self.pins).clone());
        if id == ComponentId::TorrentEngine
            && self.pins.pin(RuntimeArtifact::Libtorrent).is_some()
            && pins.pin(RuntimeArtifact::Libtorrent).is_none()
        {
            return Err(ComponentError::Corrupted(id));
        }
        validate_manifest(&manifest, &pins)?;
        if manifest.id != id {
            return Err(ComponentError::InvalidManifest(
                "active component id does not match its directory".into(),
            ));
        }
        Ok(Some((directory, manifest, pins)))
    }

    fn verify_directory(
        &self,
        id: ComponentId,
        directory: &Path,
        manifest: &ComponentPackageManifest,
        pins: &RuntimePins,
    ) -> Result<(), ComponentError> {
        reject_reparse_path(directory)?;
        let expected = manifest
            .files
            .iter()
            .map(|file| file.name.as_str())
            .chain([MANIFEST_NAME])
            .chain(
                directory
                    .join(CATALOG_PROOF_NAME)
                    .exists()
                    .then_some(CATALOG_PROOF_NAME),
            )
            .collect::<HashSet<_>>();
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !expected.contains(name.as_str()) {
                return Err(ComponentError::InvalidManifest(format!(
                    "unexpected installed file: {name}"
                )));
            }
            reject_reparse_path(&entry.path())?;
            if !entry.file_type()?.is_file() {
                return Err(ComponentError::InvalidManifest(format!(
                    "non-file in component directory: {name}"
                )));
            }
        }
        for file in &manifest.files {
            let pin = pins
                .pin(file.artifact)
                .ok_or_else(|| ComponentError::InvalidManifest("runtime pin is missing".into()))?;
            if pin.filename != file.name || pin.version != file.version || pin.sha256 != file.sha256
            {
                return Err(ComponentError::HashMismatch {
                    filename: file.name.clone(),
                });
            }
            let path = directory.join(&file.name);
            if !is_regular_file_without_reparse(&path) || hash_file(&path)? != file.sha256 {
                return Err(ComponentError::HashMismatch {
                    filename: file.name.clone(),
                });
            }
        }
        if manifest.id != id {
            return Err(ComponentError::InvalidManifest(
                "installed component id is invalid".into(),
            ));
        }
        Ok(())
    }

    fn component_root(&self, id: ComponentId) -> PathBuf {
        self.root.join(id.as_str())
    }
}

struct ValidatedPackage {
    path: PathBuf,
    manifest: ComponentPackageManifest,
    package_sha256: String,
}

struct InstallCleanupGuard {
    install_directory: Option<PathBuf>,
    pointer_temp: Option<PathBuf>,
}

impl InstallCleanupGuard {
    fn new(staging_directory: PathBuf) -> Self {
        Self {
            install_directory: Some(staging_directory),
            pointer_temp: None,
        }
    }

    fn set_install_directory(&mut self, directory: PathBuf) {
        self.install_directory = Some(directory);
    }

    fn set_pointer_temp(&mut self, pointer_temp: PathBuf) {
        self.pointer_temp = Some(pointer_temp);
    }

    fn commit(&mut self) {
        self.install_directory = None;
        self.pointer_temp = None;
    }
}

impl Drop for InstallCleanupGuard {
    fn drop(&mut self) {
        if let Some(pointer_temp) = self.pointer_temp.take() {
            let _ = fs::remove_file(pointer_temp);
        }
        if let Some(directory) = self.install_directory.take() {
            let _ = remove_tree_without_reparse(&directory);
        }
    }
}

fn json_string<'a>(value: &'a serde_json::Value, dotted: &str) -> Result<&'a str, ComponentError> {
    let mut current = value;
    for segment in dotted.split('.') {
        current = current
            .get(segment)
            .ok_or_else(|| ComponentError::InvalidManifest(format!("missing {dotted}")))?;
    }
    current
        .as_str()
        .ok_or_else(|| ComponentError::InvalidManifest(format!("invalid {dotted}")))
}

fn validate_manifest(
    manifest: &ComponentPackageManifest,
    pins: &RuntimePins,
) -> Result<(), ComponentError> {
    if manifest.schema_version != COMPONENT_SCHEMA_VERSION {
        return Err(ComponentError::InvalidManifest(
            "unsupported schemaVersion".into(),
        ));
    }
    if Version::parse(&manifest.version).is_err() {
        return Err(ComponentError::InvalidManifest(
            "component version must be semantic version text".into(),
        ));
    }
    if manifest.capabilities != manifest.id.capabilities() {
        return Err(ComponentError::InvalidManifest(
            "component capabilities do not match the supported contract".into(),
        ));
    }
    if !manifest.dependencies.is_empty() {
        return Err(ComponentError::InvalidManifest(
            "component dependencies are not supported in V1".into(),
        ));
    }
    let expected = pins.files_for(manifest.id);
    if manifest.files.len() != expected.len() {
        return Err(ComponentError::InvalidManifest(
            "component file inventory does not match the pinned runtime set".into(),
        ));
    }
    let mut names = HashSet::new();
    for (actual, expected) in manifest.files.iter().zip(expected.iter()) {
        if actual.artifact != expected.artifact
            || actual.name != expected.name
            || actual.version != expected.version
            || actual.sha256 != expected.sha256
            || !is_sha256(&actual.sha256)
            || actual.size == 0
            || actual.size > MAX_COMPONENT_FILE_BYTES
            || (expected.size != 0 && actual.size != expected.size)
            || !names.insert(actual.name.to_ascii_lowercase())
        {
            return Err(ComponentError::InvalidManifest(format!(
                "file declaration is not pinned: {}",
                actual.name
            )));
        }
    }
    let total = manifest
        .files
        .iter()
        .try_fold(0u64, |sum, file| sum.checked_add(file.size));
    if total.is_none_or(|value| value > MAX_COMPONENT_BYTES) {
        return Err(ComponentError::InvalidManifest(
            "component package exceeds the supported total size".into(),
        ));
    }
    Ok(())
}

fn validate_archive_entries(
    archive: &mut ZipArchive<File>,
) -> Result<HashSet<String>, ComponentError> {
    let mut names = HashSet::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|error| ComponentError::InvalidPackage(error.to_string()))?;
        let raw_name = entry
            .name()
            .map_err(|error| ComponentError::InvalidPackage(error.to_string()))?
            .into_owned();
        let enclosed = entry.enclosed_name().ok_or_else(|| {
            ComponentError::InvalidPackage("archive path escapes the package".into())
        })?;
        if enclosed.components().count() != 1
            || !matches!(enclosed.components().next(), Some(Component::Normal(_)))
            || raw_name.contains('/')
            || raw_name.contains('\\')
            || raw_name.contains(':')
            || entry.is_dir()
            || entry.is_symlink()
        {
            return Err(ComponentError::InvalidPackage(
                "package paths must be flat regular files".into(),
            ));
        }
        if !names.insert(raw_name.to_ascii_lowercase()) {
            return Err(ComponentError::InvalidPackage(
                "package contains duplicate file names".into(),
            ));
        }
        if entry.size() > MAX_COMPONENT_FILE_BYTES.max(MAX_MANIFEST_BYTES) {
            return Err(ComponentError::InvalidPackage(
                "archive entry exceeds the supported size".into(),
            ));
        }
    }
    Ok(names)
}

fn read_manifest(archive: &mut ZipArchive<File>) -> Result<Vec<u8>, ComponentError> {
    let entry = archive
        .by_name(MANIFEST_NAME)
        .map_err(|error| ComponentError::InvalidPackage(error.to_string()))?;
    if entry.size() == 0 || entry.size() > MAX_MANIFEST_BYTES {
        return Err(ComponentError::InvalidPackage(
            "component manifest size is invalid".into(),
        ));
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry.take(MAX_MANIFEST_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(ComponentError::InvalidPackage(
            "component manifest is too large".into(),
        ));
    }
    Ok(bytes)
}

fn extract_validated_files(
    archive: &mut ZipArchive<File>,
    staging: &Path,
    manifest: &ComponentPackageManifest,
    pins: &RuntimePins,
) -> Result<(), ComponentError> {
    let expected = manifest
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect::<HashSet<_>>();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| ComponentError::InvalidPackage(error.to_string()))?;
        let raw_name = entry
            .name()
            .map_err(|error| ComponentError::InvalidPackage(error.to_string()))?
            .into_owned();
        if raw_name == MANIFEST_NAME {
            continue;
        }
        if !expected.contains(raw_name.as_str()) || entry.is_symlink() || entry.is_dir() {
            return Err(ComponentError::InvalidPackage(
                "archive entry is not in the component manifest".into(),
            ));
        }
        let file = manifest
            .files
            .iter()
            .find(|file| file.name == raw_name)
            .ok_or_else(|| {
                ComponentError::InvalidPackage("archive entry has no file record".into())
            })?;
        let pin = pins
            .pin(file.artifact)
            .ok_or_else(|| ComponentError::InvalidManifest("runtime pin is missing".into()))?;
        if entry.size() != file.size || file.name != pin.filename || file.sha256 != pin.sha256 {
            return Err(ComponentError::InvalidManifest(
                "package file differs from the approved pin".into(),
            ));
        }
        let destination = staging.join(&file.name);
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)?;
        let mut hasher = Sha256::new();
        let mut total = 0u64;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = entry.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            total = total.checked_add(read as u64).ok_or_else(|| {
                ComponentError::InvalidPackage("component file size overflow".into())
            })?;
            if total > file.size || total > MAX_COMPONENT_FILE_BYTES {
                return Err(ComponentError::InvalidPackage(
                    "component file expands beyond its declared size".into(),
                ));
            }
            hasher.update(&buffer[..read]);
            output.write_all(&buffer[..read])?;
        }
        output.sync_all()?;
        if total != file.size || format!("{:x}", hasher.finalize()) != file.sha256 {
            return Err(ComponentError::HashMismatch {
                filename: file.name.clone(),
            });
        }
        #[cfg(target_os = "linux")]
        if crate::is_test_edition() {
            use std::os::unix::fs::PermissionsExt;
            output.set_permissions(fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

fn choose_version_directory(
    versions_root: &Path,
    base_leaf: &str,
) -> Result<PathBuf, ComponentError> {
    for suffix in 0..100u32 {
        let leaf = if suffix == 0 {
            base_leaf.to_string()
        } else {
            format!("{base_leaf}-{suffix}")
        };
        let path = versions_root.join(&leaf);
        if !path.exists() {
            return Ok(path);
        }
        reject_reparse_path(&path)?;
    }
    Err(ComponentError::InvalidPackage(
        "too many component versions share this package identity".into(),
    ))
}

fn unique_leaf(prefix: &str) -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    let serial = NEXT_STAGING_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{timestamp:x}-{}-{serial:x}", std::process::id())
}

fn valid_directory_leaf(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 160
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+' | b'_'))
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_version_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+'))
}

fn sha256_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn hash_file(path: &Path) -> Result<String, ComponentError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn reject_reparse_path(path: &Path) -> Result<(), ComponentError> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        if matches!(component, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() || is_reparse_metadata(&metadata) => {
                return Err(ComponentError::InvalidPackage(
                    "component path contains a symbolic link or reparse point".into(),
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

#[cfg(windows)]
fn is_reparse_metadata(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_metadata(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn is_regular_file_without_reparse(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| {
            metadata.is_file()
                && !metadata.file_type().is_symlink()
                && !is_reparse_metadata(&metadata)
        })
        .unwrap_or(false)
}

fn managed_tree_bytes(
    path: &Path,
    id: ComponentId,
    pins: &RuntimePins,
    active_pins: Option<&RuntimePins>,
) -> Option<u64> {
    let (files, _) = inspect_managed_component_tree(path, id, pins, active_pins).ok()?;
    files.into_iter().try_fold(0_u64, |total, file| {
        let metadata = fs::symlink_metadata(file).ok()?;
        total.checked_add(metadata.len())
    })
}

fn inspect_managed_component_tree(
    component_root: &Path,
    id: ComponentId,
    pins: &RuntimePins,
    active_pins: Option<&RuntimePins>,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), ComponentError> {
    reject_reparse_path(component_root)?;
    let root_metadata = fs::symlink_metadata(component_root)?;
    if !root_metadata.is_dir() {
        return Err(ComponentError::InvalidPackage(
            "component storage root is not a directory".into(),
        ));
    }
    let versions_root = component_root.join("versions");
    let mut files = Vec::new();
    let mut directories = Vec::new();
    let mut saw_versions = false;
    let mut active_directory = None;

    for entry in fs::read_dir(component_root)? {
        let entry = entry?;
        let path = entry.path();
        reject_reparse_path(&path)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == POINTER_NAME {
            if !entry.file_type()?.is_file() {
                return Err(ComponentError::InvalidPackage(
                    "component activation metadata is not a regular file".into(),
                ));
            }
            let pointer_bytes = fs::read(&path)?;
            if let Ok(pointer) = serde_json::from_slice::<ActivePointer>(&pointer_bytes) {
                if pointer.schema_version == COMPONENT_SCHEMA_VERSION
                    && valid_directory_leaf(&pointer.directory)
                {
                    active_directory = Some(pointer.directory);
                }
            }
            files.push(path);
        } else if name == "versions" {
            if !entry.file_type()?.is_dir() {
                return Err(ComponentError::InvalidPackage(
                    "component versions root is not a directory".into(),
                ));
            }
            saw_versions = true;
        } else {
            return Err(ComponentError::InvalidPackage(
                "component folder contains an unmanaged file".into(),
            ));
        }
    }

    if !saw_versions {
        return Err(ComponentError::InvalidPackage(
            "component versions folder is missing".into(),
        ));
    }
    reject_reparse_path(&versions_root)?;
    directories.push(versions_root.clone());
    let allowed_files = pins
        .files_for(id)
        .iter()
        .map(|file| file.name.to_ascii_lowercase())
        .chain(
            active_pins
                .into_iter()
                .flat_map(|trusted| trusted.files_for(id))
                .map(|file| file.name.to_ascii_lowercase()),
        )
        .chain([
            MANIFEST_NAME.to_ascii_lowercase(),
            CATALOG_PROOF_NAME.to_ascii_lowercase(),
        ])
        .collect::<HashSet<_>>();
    let mut found_active = active_directory.is_none();

    for version_entry in fs::read_dir(&versions_root)? {
        let version_entry = version_entry?;
        let version_directory = version_entry.path();
        reject_reparse_path(&version_directory)?;
        if !version_entry.file_type()?.is_dir()
            || !managed_version_directory_name(&version_entry.file_name().to_string_lossy())
        {
            return Err(ComponentError::InvalidPackage(
                "component versions folder contains an unmanaged entry".into(),
            ));
        }
        if active_directory
            .as_deref()
            .is_some_and(|active| active == version_entry.file_name().to_string_lossy())
        {
            found_active = true;
        }
        let mut has_manifest = false;
        for file_entry in fs::read_dir(&version_directory)? {
            let file_entry = file_entry?;
            let file_path = file_entry.path();
            reject_reparse_path(&file_path)?;
            let file_name = file_entry
                .file_name()
                .to_string_lossy()
                .to_ascii_lowercase();
            if !file_entry.file_type()?.is_file() || !allowed_files.contains(&file_name) {
                return Err(ComponentError::InvalidPackage(
                    "component version contains an unmanaged file".into(),
                ));
            }
            if file_name == MANIFEST_NAME {
                has_manifest = true;
            }
            files.push(file_path);
        }
        if !has_manifest {
            return Err(ComponentError::InvalidPackage(
                "component version manifest is missing".into(),
            ));
        }
        directories.push(version_directory);
    }
    if !found_active {
        return Err(ComponentError::InvalidPackage(
            "active component pointer does not reference a managed version".into(),
        ));
    }
    Ok((files, directories))
}

fn managed_version_directory_name(value: &str) -> bool {
    if !value.is_ascii() {
        return false;
    }
    for (separator, character) in value.char_indices() {
        if character != '-' || Version::parse(&value[..separator]).is_err() {
            continue;
        }
        let suffix = &value[separator + 1..];
        if suffix.len() < 16 || !suffix[..16].bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        let collision_suffix = &suffix[16..];
        if collision_suffix.is_empty()
            || (collision_suffix.starts_with('-')
                && collision_suffix[1..]
                    .bytes()
                    .all(|byte| byte.is_ascii_digit())
                && collision_suffix.len() > 1)
        {
            return true;
        }
    }
    false
}

fn ensure_directory_without_reparse(path: &Path) -> Result<(), ComponentError> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        if matches!(component, Component::Prefix(_) | Component::RootDir) {
            continue;
        }
        match fs::symlink_metadata(&current) {
            Ok(metadata)
                if !metadata.is_dir()
                    || metadata.file_type().is_symlink()
                    || is_reparse_metadata(&metadata) =>
            {
                return Err(ComponentError::InvalidPackage(
                    "component directory is not a safe directory".into(),
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => fs::create_dir(&current)?,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn remove_tree_without_reparse(path: &Path) -> Result<(), ComponentError> {
    reject_reparse_path(path)?;
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            reject_reparse_path(&entry.path())?;
            if entry.file_type()?.is_dir() {
                remove_tree_without_reparse(&entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        fs::remove_dir(path)?;
    } else if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn sync_directory(_path: &Path) -> Result<(), ComponentError> {
    #[cfg(unix)]
    File::open(_path)?.sync_all()?;
    Ok(())
}

fn write_atomic_file(path: &Path, bytes: &[u8]) -> Result<(), ComponentError> {
    let parent = path
        .parent()
        .ok_or_else(|| ComponentError::InvalidPackage("state path has no parent".into()))?;
    reject_reparse_path(parent)?;
    if fs::symlink_metadata(path).is_ok() {
        reject_reparse_path(path)?;
    }
    let mut temporary_name = path.as_os_str().to_os_string();
    temporary_name.push(format!(".{}.tmp", unique_leaf("state")));
    let temporary = PathBuf::from(temporary_name);
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        atomic_replace(&temporary, path)?;
        sync_directory(parent)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(windows)]
fn atomic_replace(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, new_name: *const u16, flags: u32) -> i32;
    }
    let source = source
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let destination = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let result = unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn atomic_replace(source: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(source, destination)
}
