//! Explicitly isolated Windows A/B evaluation only. Not a release edition.
use crate::tools::trust::TrustedKeys;
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Duration,
};

pub(crate) const KEY_ID: &str = "cdm-speed-demo-ephemeral";
pub(crate) const IDENTIFIER: &str = "lat.cacaplay.cleardownloadmanager.qa.speed";
pub(crate) const LEGACY_SHA256: &str =
    "179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88";
pub(crate) const LEGACY_BYTES: u64 = 88_957_291;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Profile {
    Baseline,
    Optimized,
}
impl Profile {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Baseline => "A-anterior",
            Self::Optimized => "B-optimizado",
        }
    }
}
pub(crate) fn requested_profile() -> io::Result<Profile> {
    match std::env::var("CDM_SPEED_PROFILE").as_deref() {
        Ok("baseline") => Ok(Profile::Baseline),
        Ok("optimized") => Ok(Profile::Optimized),
        _ => Err(io::Error::other(
            "Use the supplied A or B speed-test launcher.",
        )),
    }
}
fn public_key() -> io::Result<[u8; 32]> {
    let encoded = option_env!("CDM_SPEED_DEMO_PUBLIC_KEY")
        .ok_or_else(|| io::Error::other("speed benchmark key missing"))?;
    let bytes = STANDARD.decode(encoded).map_err(io::Error::other)?;
    let key: [u8; 32] = bytes
        .try_into()
        .map_err(|_| io::Error::other("invalid speed benchmark key"))?;
    if STANDARD.encode(key) != encoded
        || encoded == "zysvJaYHVxSS5rFZ8FOdCM29HZVjmANqXE1wQG/RvcY="
        || encoded == "VmFFlBFPcTFAsUDbjFQTDJA40vvEHMe9MWfmcCCB2fw="
    {
        return Err(io::Error::other(
            "speed key must be distinct from product and QA trust",
        ));
    }
    Ok(key)
}
pub(crate) fn trust() -> io::Result<TrustedKeys> {
    TrustedKeys::from_public_key_bytes([(KEY_ID.into(), public_key()?)]).map_err(io::Error::other)
}
pub(crate) fn profile_dir(root: &Path, profile: Profile) -> io::Result<PathBuf> {
    let fingerprint = format!("{:x}", Sha256::digest(public_key()?));
    Ok(root
        .join(format!("ab-{}", &fingerprint[..16]))
        .join(profile.name()))
}
struct Session {
    profile: Profile,
    data_dir: PathBuf,
}
static SESSION: OnceLock<Session> = OnceLock::new();
static TRACE_LOCK: Mutex<()> = Mutex::new(());
pub(crate) fn initialize(profile: Profile, data_dir: PathBuf) -> io::Result<()> {
    SESSION
        .set(Session { profile, data_dir })
        .map_err(|_| io::Error::other("speed profile already set"))
}
pub(crate) fn current() -> Option<Profile> {
    SESSION.get().map(|s| s.profile)
}
pub(crate) fn analysis_trace_path() -> Option<PathBuf> {
    SESSION
        .get()
        .map(|s| s.data_dir.join("analysis-timings.jsonl"))
}
pub(crate) fn baseline() -> bool {
    current() == Some(Profile::Baseline)
}
pub(crate) fn record_search(
    elapsed: Duration,
    provider_calls: usize,
    results: usize,
    cached: bool,
) {
    let Some(session) = SESSION.get() else {
        return;
    };
    let Ok(_lock) = TRACE_LOCK.lock() else {
        return;
    };
    let path = session.data_dir.join("search-timings.jsonl");
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let Ok(mut line) = serde_json::to_vec(&serde_json::json!({
        "profile": session.profile.name(), "elapsedMs": elapsed.as_millis(), "providerCalls": provider_calls,
        "resultCount": results, "cached": cached
    })) else {
        return;
    };
    line.push(b'\n');
    if file
        .metadata()
        .is_ok_and(|m| m.len().saturating_add(line.len() as u64) <= 1024 * 1024)
    {
        let _ = file.write_all(&line);
    }
}

pub(crate) fn mark_ready(folder: bool) -> io::Result<()> {
    let session = SESSION
        .get()
        .ok_or_else(|| io::Error::other("speed profile not initialized"))?;
    if folder != (session.profile == Profile::Optimized) {
        return Err(io::Error::other("speed mode mismatch"));
    }
    let marker = session.data_dir.join("speed-demo-ready.json");
    std::fs::write(
        marker,
        serde_json::to_vec(&serde_json::json!({
            "profile": session.profile.name(), "folder": folder, "ready": true,
            "providerCallsForTwenty": if folder { 1 } else { 2 }
        }))
        .map_err(io::Error::other)?,
    )
}
