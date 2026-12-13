use super::{
    is_sha256, is_version_token, validate_manifest, ArtifactPin, ComponentError, ComponentId,
    ComponentPackageManifest, RuntimeArtifact, RuntimePins, MAX_COMPONENT_FILE_BYTES,
    MAX_PACKAGE_BYTES,
};
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BundlePin {
    pub(super) package_bytes: u64,
    pub(super) package_sha256: String,
    pub(super) manifest: ComponentPackageManifest,
}

const PIN_JSON: &str = match option_env!("CDM_LINUX_TEST_COMPONENT_PINS") {
    Some(value) => value,
    None => "[]",
};

fn parse_pins(json: &str) -> Result<HashMap<ComponentId, BundlePin>, String> {
    let bundles: Vec<BundlePin> = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let mut by_id = HashMap::new();
    for bundle in bundles {
        if bundle.package_bytes == 0
            || bundle.package_bytes > MAX_PACKAGE_BYTES
            || !is_sha256(&bundle.package_sha256)
        {
            return Err("Invalid Linux Test component package pin".into());
        }
        let id = bundle.manifest.id;
        if by_id.insert(id, bundle).is_some() {
            return Err("Duplicate Linux Test component package pin".into());
        }
    }
    Ok(by_id)
}

fn bundle_pins() -> Result<&'static HashMap<ComponentId, BundlePin>, ComponentError> {
    static PINS: OnceLock<Result<HashMap<ComponentId, BundlePin>, String>> = OnceLock::new();
    PINS.get_or_init(|| parse_pins(PIN_JSON))
        .as_ref()
        .map_err(|error| ComponentError::InvalidManifest(error.clone()))
}

pub(super) fn bundle(id: ComponentId) -> Result<Option<&'static BundlePin>, ComponentError> {
    Ok(bundle_pins()?.get(&id))
}

pub(super) fn runtime_pins() -> Result<RuntimePins, ComponentError> {
    let bundles = bundle_pins()?;
    let mut pins = RuntimePins {
        artifacts: HashMap::new(),
    };
    for (&id, bundle) in bundles {
        let expected = id.catalog_artifacts(true);
        let manifest = &bundle.manifest;
        if manifest.files.len() != expected.len() {
            return Err(ComponentError::InvalidManifest(
                "Wrong Linux component inventory".into(),
            ));
        }
        for (file, artifact) in manifest.files.iter().zip(expected) {
            let native_filename = match artifact {
                RuntimeArtifact::Libtorrent => "cdm-torrent-engine",
                RuntimeArtifact::YtDlp => "yt-dlp",
                RuntimeArtifact::Ffmpeg => "ffmpeg",
                RuntimeArtifact::Ffprobe => "ffprobe",
                RuntimeArtifact::Deno => "deno",
                RuntimeArtifact::Aria2 => unreachable!("No aria2 in the Linux test inventory"),
            };
            if file.artifact != *artifact
                || file.name != native_filename
                || !is_version_token(&file.version)
                || !is_sha256(&file.sha256)
                || file.size == 0
                || file.size > MAX_COMPONENT_FILE_BYTES
            {
                return Err(ComponentError::InvalidManifest(
                    "Invalid Linux runtime pin".into(),
                ));
            }
            pins.artifacts.insert(
                *artifact,
                ArtifactPin {
                    artifact: *artifact,
                    filename: file.name.clone(),
                    version: file.version.clone(),
                    sha256: file.sha256.clone(),
                    size: Some(file.size),
                },
            );
        }
        validate_manifest(manifest, &pins)?;
    }
    Ok(pins)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_pins_require_package_digest_and_positive_size() {
        let pack = serde_json::json!({
            "package_bytes": 0, "package_sha256": "a".repeat(64),
            "manifest": {"schemaVersion":1,"id":"torrent-engine","version":"2.0.0",
                         "capabilities":["bittorrent"],"dependencies":[],"files":[]}
        });
        assert!(parse_pins(&serde_json::json!([pack]).to_string()).is_err());
        let mut pack = pack;
        pack["package_bytes"] = 10.into();
        assert!(parse_pins(&serde_json::json!([pack, pack]).to_string()).is_err());
    }

    #[test]
    #[ignore = "requires CDM Test build pins and real Linux component packages"]
    fn linux_test_installs_exact_native_packages_and_runs_the_verified_tools() {
        use crate::components::{Capability, ComponentManager, ComponentState};
        use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

        assert!(crate::is_test_edition());
        let package_dir = PathBuf::from(std::env::var_os("CDM_TEST_PACKAGE_DIR").unwrap());
        let test_profile = tempfile::tempdir().unwrap();
        let install_dir = test_profile.path().join("components");
        let manager =
            ComponentManager::new(install_dir.clone(), RuntimePins::embedded().unwrap()).unwrap();
        for (id, name) in [
            (
                ComponentId::TorrentEngine,
                "torrent-engine-2.0.0-linux-x86_64.cdmcomponent",
            ),
            (
                ComponentId::MediaTools,
                "media-tools-1.0.1-linux-x86_64.cdmcomponent",
            ),
        ] {
            let path = package_dir.join(name);
            let mut modified = fs::read(&path).unwrap();
            modified.push(0);
            let changed = test_profile.path().join("changed.cdmcomponent");
            fs::write(&changed, modified).unwrap();
            assert!(manager
                .install_component_from_package_for(id, &changed)
                .is_err());
            let status = manager
                .install_component_from_package_for(id, &path)
                .unwrap();
            assert_eq!(status.state, ComponentState::Installed);
        }
        drop(manager);

        let reopened =
            ComponentManager::new(install_dir, RuntimePins::embedded().unwrap()).unwrap();
        for (cap, version_flag, expected) in [
            (Capability::Bittorrent, "--version", "libtorrent 2.1.3"),
            (Capability::MediaExtraction, "--version", "2026.08.19"),
            (Capability::MediaMerge, "-version", "ffmpeg version"),
            (Capability::MediaProbe, "-version", "ffprobe version"),
            (Capability::JsRuntime, "--version", "deno"),
        ] {
            let binary = reopened.resolve_capability(cap).unwrap();
            assert_eq!(
                fs::metadata(&binary).unwrap().permissions().mode() & 0o777,
                0o700
            );
            let output = Command::new(&binary).arg(version_flag).output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains(expected));
        }
    }
}
