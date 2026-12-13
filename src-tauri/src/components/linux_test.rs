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
}
