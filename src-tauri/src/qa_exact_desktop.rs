//! Dedicated disposable Windows desktop fixture. Never in production builds.
use url::Url;
const ORIGIN: &str = "http://127.0.0.1:49302";
const PATHS: &[&str] = &[
    "/stale.html",
    "/early.html",
    "/late.html",
    "/wrong.html",
    "/v.mp4",
    "/a.m4a",
    "/hd.mp4",
    "/stale-stream.mpd",
    "/early-stream.mpd",
    "/late-stream.mpd",
    "/wrong-stream.mpd",
];

fn exact_fixture_path(url: &Url) -> Option<&str> {
    if url.scheme() != "http"
        || url.host_str() != Some("127.0.0.1")
        || url.port() != Some(49302)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    PATHS.iter().copied().find(|path| *path == url.path())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_fixture_only_rejects_every_other_local_target() {
        for path in PATHS {
            assert_eq!(
                exact_fixture_path(&Url::parse(&format!("{ORIGIN}{path}")).unwrap()),
                Some(*path)
            );
        }
        for url in [
            "http://localhost:49302/early.html",
            "http://127.0.0.2:49302/early.html",
            "http://127.0.0.1:49303/early.html",
            "https://127.0.0.1:49302/early.html",
            "http://127.0.0.1:49302/private",
            "http://127.0.0.1:49302/early.html?x=1",
            "http://127.0.0.1:49302/early.html#other",
            "http://user@127.0.0.1:49302/early.html",
        ] {
            assert!(
                exact_fixture_path(&Url::parse(url).unwrap()).is_none(),
                "{url}"
            );
        }
    }
}

// Only static categories reach the QA receipt; never arguments, paths,
// provider metadata, session material or native error text.
#[derive(Clone, Copy)]
pub(crate) enum SubmitStage {
    Entered,
    RuntimeAvailable,
    DestinationReady,
    CurrentOperation,
    RedeemStarted,
    OwnerAndTokenParsed,
    RuntimeVerified,
    RegistryRedeemed,
    RegistryRejected,
    RegistryOwnerMissing,
    RegistryGenerationMismatch,
    RegistryRequestMismatch,
    RegistrySourceMismatch,
    RegistryAnonymousMismatch,
    RegistryTokenMissing,
    RegistryScopeMismatch,
    RegistryRuntimeMismatch,
    RegistryExpiredOrClosed,
    RegistryOtherFailure,
    ModeVerified,
    QueueValidated,
    DurableProofEncoded,
    RowsInserted,
}
impl SubmitStage {
    fn label(self) -> &'static str {
        match self {
            Self::Entered => "native-entered",
            Self::RuntimeAvailable => "native-runtime-available",
            Self::DestinationReady => "native-destination-ready",
            Self::CurrentOperation => "native-current-operation",
            Self::RedeemStarted => "native-redeem-started",
            Self::OwnerAndTokenParsed => "native-owner-token-parsed",
            Self::RuntimeVerified => "native-runtime-verified",
            Self::RegistryRedeemed => "native-registry-redeemed",
            Self::RegistryRejected => "native-registry-rejected",
            Self::RegistryOwnerMissing => "native-registry-owner-missing",
            Self::RegistryGenerationMismatch => "native-registry-generation-mismatch",
            Self::RegistryRequestMismatch => "native-registry-request-mismatch",
            Self::RegistrySourceMismatch => "native-registry-source-mismatch",
            Self::RegistryAnonymousMismatch => "native-registry-anonymous-mismatch",
            Self::RegistryTokenMissing => "native-registry-token-missing",
            Self::RegistryScopeMismatch => "native-registry-scope-mismatch",
            Self::RegistryRuntimeMismatch => "native-registry-runtime-mismatch",
            Self::RegistryExpiredOrClosed => "native-registry-expired-or-closed",
            Self::RegistryOtherFailure => "native-registry-other-failure",
            Self::ModeVerified => "native-mode-verified",
            Self::QueueValidated => "native-queue-validated",
            Self::DurableProofEncoded => "native-proof-encoded",
            Self::RowsInserted => "native-rows-inserted",
        }
    }
}

#[cfg(not(test))]
mod desktop {
    use super::*;
    use crate::{background_command, components, LocalState};
    use rusqlite::{Connection, OptionalExtension};
    use serde::Serialize;
    use serde_json::{json, Value};
    use std::{
        collections::HashMap,
        fs,
        path::Path,
        sync::{mpsc, Mutex, OnceLock},
        thread,
        time::{Duration, Instant},
    };
    use tauri::{AppHandle, Listener, Manager};

    #[derive(Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Evidence {
        events: Vec<(String, u64)>,
        first_ms: Option<u64>,
        final_ms: Option<u64>,
        final_max_height: Option<u64>,
        queue_ms: Option<u64>,
        queue_during_hold: bool,
        job_id: Option<i64>,
        holding: bool,
        terminal_ms: Option<u64>,
        completed_exact: bool,
        rejected_exact: bool,
    }
    struct Case {
        started: Instant,
        evidence: Evidence,
    }
    static CASES: OnceLock<Mutex<HashMap<&'static str, Case>>> = OnceLock::new();
    fn cases() -> &'static Mutex<HashMap<&'static str, Case>> {
        CASES.get_or_init(|| Mutex::new(HashMap::new()))
    }
    fn scenario(path: &str) -> Option<&'static str> {
        match path {
            "/stale.html" => Some("stale"),
            "/early.html" => Some("early"),
            "/late.html" => Some("late"),
            "/wrong.html" => Some("wrong"),
            _ => None,
        }
    }
    fn source_scenario(url: &Url) -> Option<&'static str> {
        super::exact_fixture_path(url).and_then(scenario)
    }
    fn update(name: &str, op: impl FnOnce(&mut Case)) {
        if let Ok(mut cases) = cases().lock() {
            if let Some(case) = cases.get_mut(name) {
                op(case)
            }
        }
    }
    fn elapsed(case: &Case) -> u64 {
        case.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }
    fn snapshot(name: &str) -> Option<Evidence> {
        cases()
            .lock()
            .ok()?
            .get(name)
            .map(|case| case.evidence.clone())
    }
    pub(super) fn enabled() -> bool {
        std::env::var("CI").as_deref() == Ok("true")
            && std::env::var("CDM_QA_EXACT_DESKTOP_TEST").as_deref() == Ok("1")
            && crate::media::qa_exact_choices_active()
            && crate::speed_demo::current() == Some(crate::speed_demo::Profile::Optimized)
            && components::global().is_some_and(|manager| manager.has_folder_session())
    }
    pub(super) fn allow(url: &Url) -> bool {
        enabled() && super::exact_fixture_path(url).is_some()
    }
    pub(super) fn fixture_scenario(url: &Url) -> Option<&'static str> {
        enabled().then(|| source_scenario(url)).flatten()
    }

    pub(super) fn hold_after_projection(url: &Url, cancelled: impl Fn() -> bool) {
        let Some(name) = fixture_scenario(url) else {
            return;
        };
        update(name, |case| {
            case.evidence.first_ms = Some(elapsed(case));
            case.evidence.holding = true;
        });
        let delay = if name == "late" {
            Duration::from_millis(1000)
        } else {
            Duration::from_secs(7)
        };
        let deadline = Instant::now() + delay;
        while Instant::now() < deadline && !cancelled() {
            thread::sleep(Duration::from_millis(20));
        }
        update(name, |case| case.evidence.holding = false);
    }
    pub(super) fn record_final(url: &Url, value: &Value) {
        let Some(name) = fixture_scenario(url) else {
            return;
        };
        let max_height = value
            .get("formats")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|format| format.get("height").and_then(Value::as_u64))
            .max();
        update(name, |case| {
            case.evidence.final_ms = Some(elapsed(case));
            case.evidence.final_max_height = max_height;
        });
    }
    pub(super) fn record_queue(source: &str, job_id: i64) {
        let Some(name) = Url::parse(source).ok().as_ref().and_then(fixture_scenario) else {
            return;
        };
        update(name, |case| {
            case.evidence.queue_ms = Some(elapsed(case));
            case.evidence.queue_during_hold = case.evidence.holding;
            case.evidence.job_id = Some(job_id);
        });
    }
    pub(super) fn record_submit_stage(source: &str, stage: SubmitStage) {
        let Some(name) = Url::parse(source).ok().as_ref().and_then(fixture_scenario) else {
            return;
        };
        update(name, |case| {
            let label = stage.label();
            if !case.evidence.events.iter().any(|(event, _)| event == label) {
                let timestamp = elapsed(case);
                case.evidence.events.push((label.to_owned(), timestamp));
            }
        });
    }
    fn start_case(name: &'static str) {
        cases().lock().unwrap().insert(
            name,
            Case {
                started: Instant::now(),
                evidence: Evidence {
                    events: Vec::new(),
                    first_ms: None,
                    final_ms: None,
                    final_max_height: None,
                    queue_ms: None,
                    queue_during_hold: false,
                    job_id: None,
                    holding: false,
                    terminal_ms: None,
                    completed_exact: false,
                    rejected_exact: false,
                },
            },
        );
    }
    fn record_dom(payload: &str) {
        let Ok(value) = serde_json::from_str::<Value>(payload) else {
            return;
        };
        let Some(name) = value.get("scenario").and_then(Value::as_str) else {
            return;
        };
        let Some(stage) = value.get("stage").and_then(Value::as_str) else {
            return;
        };
        if !matches!(
            stage,
            "no-early-radio"
                | "not-provisional"
                | "invalid-token"
                | "stashed-stale"
                | "no-stale-token"
                | "stale-accepted"
                | "stale-rejected"
                | "choice-replaced"
                | "selection-not-ready"
                | "selected-provisional"
                | "no-final-enrichment"
                | "late-preserved"
                | "clicked-download"
                | "driver-error"
                | "stale-rejection-unexpected"
                | "click-target-changed"
                | "dom-click-propagated"
                | "dom-submit-disabled"
                | "dom-error-stale"
                | "dom-error-runtime"
                | "dom-error-destination"
                | "dom-error-argument"
                | "dom-error-other"
                | "dom-source-mismatch"
        ) {
            return;
        }
        update(name, |case| {
            if !case.evidence.events.iter().any(|(event, _)| event == stage) {
                let timestamp = elapsed(case);
                case.evidence.events.push((stage.to_owned(), timestamp));
            }
        });
    }
    fn observed(evidence: &Evidence, event: &str) -> bool {
        evidence.events.iter().any(|(e, _)| e == event)
    }
    fn bad_observation(evidence: &Evidence) -> Option<&'static str> {
        [
            "no-early-radio",
            "not-provisional",
            "invalid-token",
            "no-stale-token",
            "stale-accepted",
            "choice-replaced",
            "selection-not-ready",
            "no-final-enrichment",
            "driver-error",
            "stale-rejection-unexpected",
            "click-target-changed",
            "dom-error-stale",
            "dom-error-runtime",
            "dom-error-destination",
            "dom-error-argument",
            "dom-error-other",
            "dom-source-mismatch",
        ]
        .into_iter()
        .find(|event| observed(evidence, event))
    }
    fn open(app: &AppHandle, name: &'static str) -> Result<(), &'static str> {
        start_case(name);
        let source = format!("{ORIGIN}/{name}.html");
        let target = app.clone();
        let source_for_open = source.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        app.run_on_main_thread(move || {
            let result = crate::subwindows::open_preparation_window_now(
                "media".into(),
                source_for_open,
                None,
                target,
            );
            let _ = tx.send(result.is_ok());
        })
        .map_err(|_| "open-schedule")?;
        if rx.recv_timeout(Duration::from_secs(10)) != Ok(true) {
            return Err("open-preparation");
        }
        let script = format!(
            "({})({})",
            include_str!("../../scripts/validation/exact-desktop-dom-driver.js"),
            json!({"scenario":name,"source":source,"staleSource":format!("{ORIGIN}/stale.html")})
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Some(evidence) = snapshot(name) {
                if let Some(problem) = bad_observation(&evidence) {
                    return Err(problem);
                }
                if (name == "stale" && observed(&evidence, "stashed-stale"))
                    || (name != "stale" && evidence.job_id.is_some())
                {
                    return Ok(());
                }
            }
            if let Some(window) = app.get_webview_window("media-prep") {
                let _ = window.eval(&script);
            }
            thread::sleep(Duration::from_millis(150));
        }
        Err("gui-or-ipc-timeout")
    }

    fn verify_output(path: &Path, root: &Path) -> Result<(), &'static str> {
        let actual = path.canonicalize().map_err(|_| "output-not-found")?;
        let root = root.canonicalize().map_err(|_| "qa-root-missing")?;
        if !actual.starts_with(root.join("Downloads")) {
            return Err("output-outside-isolated-qa");
        }
        if fs::metadata(&actual).map_err(|_| "output-metadata")?.len() < 32768 {
            return Err("output-too-small");
        }
        let manager = components::global().ok_or("missing-manager")?;
        let snapshot = manager
            .resolve_media_choice_snapshot()
            .map_err(|_| "runtime-verification")?;
        let probe = background_command(snapshot.runtime.ffmpeg_dir.join("ffprobe.exe"))
            .args(["-v", "error", "-show_streams", "-of", "json"])
            .arg(&actual)
            .output()
            .map_err(|_| "ffprobe-launch")?;
        if !probe.status.success() {
            return Err("ffprobe-failed");
        }
        let value: Value = serde_json::from_slice(&probe.stdout).map_err(|_| "ffprobe-json")?;
        let streams = value
            .get("streams")
            .and_then(Value::as_array)
            .ok_or("ffprobe-streams")?;
        if !streams.iter().any(|stream| {
            stream["codec_type"] == "video"
                && stream["height"] == 720
                && stream["r_frame_rate"] == "30/1"
        }) || !streams.iter().any(|stream| stream["codec_type"] == "audio")
        {
            return Err("wrong-output-contract");
        }
        Ok(())
    }
    fn await_job(db: &Path, name: &'static str) -> Result<(), &'static str> {
        let receipt = snapshot(name).ok_or("case-missing")?;
        let id = receipt.job_id.ok_or("ipc-queue-missing")?;
        if !observed(&receipt, "selected-provisional") || !observed(&receipt, "clicked-download") {
            return Err("dom-observation-missing");
        }
        if name == "early" && !observed(&receipt, "stale-rejected") {
            return Err("stale-negative-not-proved");
        }
        if name == "late" {
            if !observed(&receipt, "late-preserved")
                || receipt.final_max_height != Some(1080)
                || receipt.queue_during_hold
            {
                return Err("late-enrichment-not-proved");
            }
        } else if !receipt.queue_during_hold {
            return Err("not-confirmed-before-final");
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            let connection =
                Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .map_err(|_| "read-db")?;
            connection
                .busy_timeout(Duration::from_secs(2))
                .map_err(|_| "db-busy-timeout")?;
            let row:Option<(String,f64,Option<String>,Option<String>,String)>=connection.query_row(
                "SELECT j.status,j.progress,m.exact_choice,m.output_path,m.format_selector FROM jobs j JOIN media_jobs m ON m.job_id=j.id WHERE j.id=?1",
                [id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?))).optional().map_err(|_|"read-job")?;
            if let Some((status, progress, record, path, selector)) = row {
                let record: Value =
                    serde_json::from_str(record.as_deref().ok_or("missing-durable-proof")?)
                        .map_err(|_| "invalid-durable-proof")?;
                if record["height"]!=720||record["fps"]!=30||record["mode"]!="video_mp4"||record["video_id"]!="136"
                    ||record["audio_id"]!="140"||record["media_id"]!=name
                    ||selector!="bv[format_id='136'][ext=mp4][height=720][fps>=29][fps<=31]+ba[format_id='140'][ext=m4a]"{
                    return Err("durable-choice-mismatch");
                }
                if status == "completed" {
                    if name == "wrong" || progress != 100.0 {
                        return Err("wrong-format-completed");
                    }
                    verify_output(
                        Path::new(path.as_deref().ok_or("missing-output-path")?),
                        db.parent().ok_or("qa-db-parent")?,
                    )?;
                    update(name, |case| {
                        case.evidence.terminal_ms = Some(elapsed(case));
                        case.evidence.completed_exact = true;
                    });
                    return Ok(());
                }
                if status == "failed" {
                    if name != "wrong" || path.as_deref().is_some_and(|value| !value.is_empty()) {
                        return Err("unexpected-job-failure");
                    }
                    update(name, |case| {
                        case.evidence.terminal_ms = Some(elapsed(case));
                        case.evidence.rejected_exact = true;
                    });
                    return Ok(());
                }
            }
            drop(connection);
            thread::sleep(Duration::from_millis(200));
        }
        Err("dispatcher-worker-timeout")
    }
    pub(super) fn start(app: AppHandle) {
        let requested = std::env::var("CDM_QA_EXACT_DESKTOP_TEST").as_deref() == Ok("1");
        if !requested {
            return;
        }
        let state = app.state::<LocalState>();
        let db = state.db_path.clone();
        drop(state);
        let report = db.parent().unwrap().join("exact-desktop-report.json");
        let _listener = app.listen("cdm-qa-exact-dom", |event| record_dom(event.payload()));
        thread::spawn(move || {
            let run = (|| -> Result<(), &'static str> {
                if !enabled() || cfg!(debug_assertions) {
                    return Err("qa-release-activation");
                }
                let connection =
                    Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                        .map_err(|_| "read-db")?;
                let initial: i64 = connection
                    .query_row("SELECT COUNT(*) FROM jobs", [], |row| row.get(0))
                    .map_err(|_| "initial-job-count")?;
                if initial != 0 {
                    return Err("qa-profile-not-fresh");
                }
                drop(connection);
                open(&app, "stale")?;
                for name in ["early", "late", "wrong"] {
                    open(&app, name)?;
                    await_job(&db, name)?;
                }
                let connection =
                    Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                        .map_err(|_| "read-db")?;
                let count: i64 = connection
                    .query_row("SELECT COUNT(*) FROM jobs", [], |row| row.get(0))
                    .map_err(|_| "final-job-count")?;
                if count != 3 {
                    return Err("duplicate-or-stale-job");
                }
                Ok(())
            })();
            let evidence = cases()
                .lock()
                .map(|cases| {
                    cases
                        .iter()
                        .map(|(name, case)| (*name, case.evidence.clone()))
                        .collect::<HashMap<_, _>>()
                })
                .unwrap_or_default();
            let output = json!({"status":if run.is_ok(){"PASS"}else{"FAIL"},"reason":run.err(),
                "candidateOnly":true,"debugAssertions":cfg!(debug_assertions),"actualDesktopDom":true,
                "fixtureControlledTiming":true,"cases":evidence});
            if let Ok(bytes) = serde_json::to_vec_pretty(&output) {
                let _ = fs::write(report, bytes);
            }
            let exit_app = app.clone();
            let _ = app.run_on_main_thread(move || crate::request_full_exit(&exit_app));
        });
    }
}

#[cfg(not(test))]
pub(crate) fn allows_fixture(url: &Url) -> bool {
    desktop::allow(url)
}
#[cfg(test)]
pub(crate) fn allows_fixture(_url: &Url) -> bool {
    false
}
#[cfg(not(test))]
pub(crate) fn fixture_scenario(url: &Url) -> Option<&'static str> {
    desktop::fixture_scenario(url)
}
#[cfg(test)]
pub(crate) fn fixture_scenario(_url: &Url) -> Option<&'static str> {
    None
}
#[cfg(not(test))]
pub(crate) fn hold_after_projection(url: &Url, cancelled: impl Fn() -> bool) {
    desktop::hold_after_projection(url, cancelled)
}
#[cfg(test)]
pub(crate) fn hold_after_projection(_url: &Url, _cancelled: impl Fn() -> bool) {}
#[cfg(not(test))]
pub(crate) fn record_final(url: &Url, value: &serde_json::Value) {
    desktop::record_final(url, value)
}
#[cfg(test)]
pub(crate) fn record_final(_url: &Url, _value: &serde_json::Value) {}
#[cfg(not(test))]
pub(crate) fn record_submit_stage(source: &str, stage: SubmitStage) {
    desktop::record_submit_stage(source, stage)
}
#[cfg(test)]
pub(crate) fn record_submit_stage(_source: &str, _stage: SubmitStage) {}
#[cfg(not(test))]
pub(crate) fn record_queue(source: &str, job_id: i64) {
    desktop::record_queue(source, job_id)
}
#[cfg(test)]
pub(crate) fn record_queue(_source: &str, _job_id: i64) {}
#[cfg(not(test))]
pub(crate) fn start(app: tauri::AppHandle) {
    desktop::start(app)
}
#[cfg(test)]
pub(crate) fn start(_app: tauri::AppHandle) {}
