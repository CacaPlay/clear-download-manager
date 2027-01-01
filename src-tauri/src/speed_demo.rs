//! Explicitly isolated Windows A/B evaluation only. Not a release edition.
use crate::tools::trust::TrustedKeys;
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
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
static SEARCH_SEQUENCE: AtomicU64 = AtomicU64::new(0);
pub(crate) fn next_search_id() -> u64 {
    SEARCH_SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1
}

// Never serialize raw provider errors; they can contain private query text,
// paths, or URLs. A bounded diagnostic vocabulary is sufficient for A/B.
pub(crate) fn search_outcome(error: Option<&str>) -> &'static str {
    let Some(error) = error else {
        return "ok";
    };
    let error = error.to_ascii_lowercase();
    if error.contains("search_cancelled") {
        "cancelled"
    } else if error.contains("timeout")
        || error.contains("timed out")
        || error.contains("tardó demasiado")
        || error.contains("tiempo agotado")
    {
        "timeout"
    } else if error.contains("certificate_verify_failed")
        || error.contains("certificate verify failed")
    {
        "tls"
    } else if [
        "http error 401",
        "http error 403",
        "http error 429",
        "not a bot",
        "captcha",
        "sign in to confirm",
    ]
    .iter()
    .any(|needle| error.contains(*needle))
    {
        "provider_blocked"
    } else if error.contains("no se pudo iniciar")
        || error.contains("permission denied")
        || error.contains("cdm_missing_capability")
    {
        "runtime"
    } else if error.contains("respuesta inválida") || error.contains("sin lista de resultados") {
        "invalid_response"
    } else {
        "other"
    }
}
pub(crate) fn record_search(
    search_id: u64,
    elapsed: Duration,
    provider_calls: usize,
    results: usize,
    cached: bool,
    outcome: &'static str,
) {
    write_search_event(serde_json::json!({
        "event": "search-complete", "searchId": search_id, "elapsedMs": elapsed.as_millis(),
        "providerCalls": provider_calls, "resultCount": results, "cached": cached, "outcome": outcome
    }));
}
pub(crate) fn record_search_attempt(
    search_id: u64,
    attempt: usize,
    elapsed: Duration,
    budget: Duration,
    outcome: &'static str,
    results: usize,
) {
    write_search_event(serde_json::json!({
        "event": if outcome == "started" { "provider-attempt-start" } else { "provider-attempt-complete" },
        "searchId": search_id, "attempt": attempt, "elapsedMs": elapsed.as_millis(),
        "budgetMs": budget.as_millis(), "outcome": outcome, "resultCount": results
    }));
}
pub(crate) fn record_search_stage(
    search_id: u64,
    attempt: usize,
    stage: &'static str,
    elapsed: Duration,
    outcome: &'static str,
) {
    write_search_event(serde_json::json!({
        "event": "provider-stage", "searchId": search_id, "attempt": attempt,
        "stage": stage, "elapsedMs": elapsed.as_millis(), "outcome": outcome
    }));
}
fn write_search_event(mut value: serde_json::Value) {
    let Some(session) = SESSION.get() else {
        return;
    };
    let Ok(_lock) = TRACE_LOCK.lock() else {
        return;
    };
    value["profile"] = serde_json::json!(session.profile.name());
    // Sequence IDs reset on process restart, so include a process ID to
    // distinguish separate sessions, without recording query identity.
    value["processId"] = serde_json::json!(std::process::id());
    let path = session.data_dir.join("search-timings.jsonl");
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let Ok(mut line) = serde_json::to_vec(&value) else {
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

#[cfg(test)]
#[test]
fn speed_demo_outcome_categories_do_not_serialize_provider_detail() {
    assert_eq!(search_outcome(None), "ok");
    assert_eq!(search_outcome(Some("search_cancelled")), "cancelled");
    assert_eq!(
        search_outcome(Some("la búsqueda multimedia tardó demasiado")),
        "timeout"
    );
    assert_eq!(
        search_outcome(Some("HTTP Error 403: https://private.example/query")),
        "provider_blocked"
    );
    assert_eq!(search_outcome(Some("certificate verify failed")), "tls");
    assert_eq!(
        search_outcome(Some("No se pudo iniciar el resolvedor")),
        "runtime"
    );
    assert_eq!(
        search_outcome(Some("La búsqueda devolvió una respuesta inválida")),
        "invalid_response"
    );
    assert_eq!(
        search_outcome(Some("https://private.example?private=secret")),
        "other"
    );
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
            "providerCallsForTwenty": if folder { 1 } else { 2 },
            "debugAssertions": cfg!(debug_assertions),
            "buildProfile": if cfg!(debug_assertions) { "debug" } else { "release" }
        }))
        .map_err(io::Error::other)?,
    )
}
