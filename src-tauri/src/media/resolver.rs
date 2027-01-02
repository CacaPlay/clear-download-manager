use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::AppHandle;
use url::Url;

use super::private_info::{PrivateInfoArtifact, PrivateInfoWriter};
use super::{
    extraction, first_string, is_browser_cookie_copy_error, media_download_profiles, media_formats,
    media_host_is, media_metadata_needs_quality_fallback, media_metadata_quality,
    media_preview_budget, retain_richer_media_metadata, sanitize_media_error_for_display,
    tiktok_embed_source_url, youtube_pot_provider_enabled, MediaPreviewBudget, MediaSessionOptions,
    YOUTUBE_POT_PROFILE,
};
use crate::{
    ensure_public_network_resolution, json_exposes_reproducible_stream, media_search_tools,
    normalize_tiktok_source_url, parse_public_http_url, resolver_binary, validate_media_url,
    window_operation_is_cancelled, WindowOperation,
};

mod analysis_policy;
mod analysis_trace;
mod first_usable_progress;
use analysis_policy::{AnalysisPolicy, AnalysisProvider};
use analysis_trace::AnalysisTrace;
use first_usable_progress::FirstUsable;

const ANALYSIS_CACHE_TTL: Duration = Duration::from_secs(7 * 60);
const ANALYSIS_CACHE_LIMIT: usize = 32;
const ANALYSIS_URL_SAFETY_MARGIN: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ResolutionPolicy {
    Analysis,
    PreviewFast,
}

#[derive(Clone)]
pub(super) struct RawExtractionArtifact {
    pub(super) provider: String,
    pub(super) request_url: String,
    pub(super) source_url: String,
    pub(super) profile: String,
    pub(super) session_fingerprint: String,
    pub(super) policy: ResolutionPolicy,
    pub(super) captured_at: SystemTime,
    pub(super) expires_at: Option<SystemTime>,
    pub(super) raw_json: Value,
}

#[derive(Clone)]
pub(super) struct ResolvedMedia {
    pub(super) json: Value,
    pub(super) profile: String,
    pub(super) artifacts: Vec<RawExtractionArtifact>,
}

pub(super) struct DownloadReuseAttempt {
    pub(super) extractor_args: String,
    pub(super) source_url: String,
    pub(super) parsed_source: Url,
    pub(super) selector: String,
    pub(super) info_json: PrivateInfoArtifact,
}

pub(super) type AnalysisResolution = ResolvedMedia;
pub(super) type PreviewResolution = ResolvedMedia;
pub(super) type AnalysisObserver = Box<dyn FnMut(&super::MediaAnalysisPreview) + Send>;

pub(crate) fn media_extraction_profiles(parsed: &Url) -> Vec<&'static str> {
    // Keep the provider's stable profile order. The resolver owns the
    // decision to iterate, stop, or continue; providers only expose the
    // available ordered configurations.
    let mut profiles = media_download_profiles(parsed).to_vec();
    if youtube_pot_provider_enabled(parsed) && !profiles.contains(&YOUTUBE_POT_PROFILE) {
        profiles.push(YOUTUBE_POT_PROFILE);
    }
    profiles
}

struct CacheEntry {
    resolution: ResolvedMedia,
    expires_at: SystemTime,
    last_used: u64,
}

struct InFlight {
    // Only the first usable metadata value, kept in the transient flight, not cached.
    first_usable: FirstUsable<super::MediaAnalysisPreview>,
    result: Mutex<Option<Result<ResolvedMedia, String>>>,
    ready: Condvar,
    consumers: AtomicUsize,
    cancelled: Arc<AtomicBool>,
}

#[derive(Default)]
struct AnalysisState {
    cache: HashMap<String, CacheEntry>,
    in_flight: HashMap<String, std::sync::Arc<InFlight>>,
    clock: u64,
}

struct FlightConsumer {
    flight: Arc<InFlight>,
}

impl Drop for FlightConsumer {
    fn drop(&mut self) {
        if self.flight.consumers.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.flight.cancelled.store(true, Ordering::SeqCst);
        }
    }
}

static ANALYSIS_STATE: OnceLock<Mutex<AnalysisState>> = OnceLock::new();

pub(super) fn resolve_analysis(
    url: String,
    app: AppHandle,
    session: MediaSessionOptions,
    operation: Option<Arc<WindowOperation>>,
    observer: Option<AnalysisObserver>,
) -> Result<AnalysisResolution, String> {
    resolve_with_policy(
        url,
        app,
        session,
        operation,
        ResolutionPolicy::Analysis,
        observer,
    )
}

pub(super) fn resolve_preview(
    url: String,
    app: AppHandle,
    operation: Option<Arc<WindowOperation>>,
) -> Result<PreviewResolution, String> {
    let validated = validate_media_url(&url)?;
    resolve_with_policy(
        validated,
        app,
        MediaSessionOptions::default(),
        operation,
        ResolutionPolicy::PreviewFast,
        None,
    )
}

fn resolve_with_policy(
    url: String,
    app: AppHandle,
    session: MediaSessionOptions,
    operation: Option<Arc<WindowOperation>>,
    policy: ResolutionPolicy,
    observer: Option<AnalysisObserver>,
) -> Result<ResolvedMedia, String> {
    let parsed = parse_public_http_url(&url, "El enlace no es válido")?;
    ensure_public_network_resolution(&parsed)?;
    let parsed = normalize_tiktok_source_url(parsed);
    let reusable = anonymous_session(&session);
    let key = resolution_cache_key(&parsed, &session, policy);
    if reusable {
        if let Some(resolution) = resolution_cache_get(&key) {
            return Ok(resolution);
        }
        if policy == ResolutionPolicy::PreviewFast {
            let analysis_key = resolution_cache_key(&parsed, &session, ResolutionPolicy::Analysis);
            if let Some(resolution) = resolution_cache_get(&analysis_key) {
                if preview_complete(&resolution.json) {
                    return Ok(resolution);
                }
            }
        }
    }

    // A browser profile or cookie-file path is not a snapshot of the actual
    // credentials. Never share a flight or cached result across authenticated
    // requests; the account behind that path may have changed.
    let (flight, leader) = if reusable {
        let state = ANALYSIS_STATE.get_or_init(|| Mutex::new(AnalysisState::default()));
        let mut state = state
            .lock()
            .map_err(|_| "No se pudo bloquear el resolvedor".to_string())?;
        if let Some(existing) = state.in_flight.get(&key) {
            existing.consumers.fetch_add(1, Ordering::SeqCst);
            (existing.clone(), false)
        } else {
            let created = new_analysis_flight();
            state.in_flight.insert(key.clone(), created.clone());
            (created, true)
        }
    } else {
        (new_analysis_flight(), true)
    };
    let _consumer = FlightConsumer {
        flight: flight.clone(),
    };
    if !leader {
        return wait_for_shared_analysis(&flight, operation.as_ref(), observer);
    }

    let result = resolve_uncached(
        &parsed,
        &app,
        session,
        operation.as_ref(),
        &flight,
        policy,
        observer,
    );
    // Do not cache a cancelled flight. If peers remain active, the leader may
    // finish for them, but its closed window gets no preview.
    let result = if shared_operation_cancelled(&flight, operation.as_ref()) {
        Err("preparation_cancelled".into())
    } else {
        result
    };
    if reusable {
        if let Ok(resolution) = &result {
            resolution_cache_put(&key, resolution);
        }
        if let Ok(mut shared) = flight.result.lock() {
            *shared = Some(clone_resolution_result(&result));
            flight.ready.notify_all();
        }
        if let Ok(mut state) = ANALYSIS_STATE
            .get_or_init(|| Mutex::new(AnalysisState::default()))
            .lock()
        {
            state.in_flight.remove(&key);
        }
    }
    result
}

fn new_analysis_flight() -> Arc<InFlight> {
    Arc::new(InFlight {
        first_usable: FirstUsable::default(),
        result: Mutex::new(None),
        ready: Condvar::new(),
        consumers: AtomicUsize::new(1),
        cancelled: Arc::new(AtomicBool::new(false)),
    })
}

fn anonymous_session(session: &MediaSessionOptions) -> bool {
    !session.use_brave_cookies && session.cookies_path.is_none()
}

fn resolve_uncached(
    parsed: &Url,
    app: &AppHandle,
    session: MediaSessionOptions,
    operation: Option<&Arc<WindowOperation>>,
    flight: &Arc<InFlight>,
    policy: ResolutionPolicy,
    observer: Option<AnalysisObserver>,
) -> Result<ResolvedMedia, String> {
    match policy {
        ResolutionPolicy::Analysis => {
            resolve_analysis_uncached(parsed, app, session, operation, flight, observer)
        }
        ResolutionPolicy::PreviewFast => resolve_preview_uncached(parsed, app, operation, flight),
    }
}

fn flat_playlist_ready(value: &Value) -> bool {
    value
        .get("entries")
        .and_then(Value::as_array)
        .is_some_and(|entries| {
            entries.iter().any(|item| {
                ["url", "webpage_url", "id"].into_iter().any(|field| {
                    item.get(field)
                        .and_then(Value::as_str)
                        .is_some_and(|name| !name.trim().is_empty())
                })
            })
        })
}

type AnalysisToolPaths = (
    std::path::PathBuf,
    Option<std::path::PathBuf>,
    Option<[u8; 32]>,
);

fn verified_analysis_tools(app: &AppHandle) -> Result<AnalysisToolPaths, String> {
    #[cfg(feature = "qa-media-performance")]
    if super::qa_exact_choices_active() && !crate::media_e2e_acceptance_enabled() {
        use tauri::Manager;
        let state = app.state::<crate::LocalState>();
        if !state.component_manager.has_folder_session() {
            return media_search_tools(app).map(|(binary, deno)| (binary, deno, None));
        }
        let snapshot = state
            .component_manager
            .resolve_media_choice_snapshot()
            .map_err(|error| match error {
                crate::components::ComponentError::Missing(_) => {
                    crate::components::media_tools_required_error()
                }
                other => other.to_string(),
            })?;
        return Ok((
            snapshot.runtime.yt_dlp,
            snapshot.deno,
            Some(snapshot.identity),
        ));
    }
    media_search_tools(app).map(|(binary, deno)| (binary, deno, None))
}

fn resolve_analysis_uncached(
    parsed: &Url,
    app: &AppHandle,
    session: MediaSessionOptions,
    operation: Option<&Arc<WindowOperation>>,
    flight: &Arc<InFlight>,
    observer: Option<AnalysisObserver>,
) -> Result<AnalysisResolution, String> {
    resolve_analysis_uncached_using(
        parsed,
        session,
        operation,
        flight,
        || verified_analysis_tools(app),
        AnalysisTrace::new,
        None,
        observer,
    )
}

// Shared private resolver core. Only the test-only caller below supplies
// a loopback fixture and an explicit signed Deno path. Public IPC URL
// validation and DNS restrictions are unchanged.
fn resolve_analysis_uncached_using(
    parsed: &Url,
    session: MediaSessionOptions,
    operation: Option<&Arc<WindowOperation>>,
    flight: &Arc<InFlight>,
    mut resolve_tools: impl FnMut() -> Result<AnalysisToolPaths, String>,
    new_trace: impl FnOnce(&'static str, bool) -> AnalysisTrace,
    signed_fixture_deno: Option<&std::path::Path>,
    mut observer: Option<AnalysisObserver>,
) -> Result<AnalysisResolution, String> {
    let query = parsed.query().unwrap_or_default().to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    let likely_playlist =
        query.contains("list=") || path.contains("playlist") || path.contains("album");
    let provider = if media_host_is(parsed, "tiktok.com") {
        AnalysisProvider::TikTok
    } else if media_host_is(parsed, "pinterest.com") || media_host_is(parsed, "pin.it") {
        AnalysisProvider::Pinterest
    } else {
        AnalysisProvider::Generic
    };
    let trace_provider =
        if media_host_is(parsed, "youtube.com") || media_host_is(parsed, "youtu.be") {
            "youtube"
        } else {
            match provider {
                AnalysisProvider::TikTok => "tiktok",
                AnalysisProvider::Pinterest => "pinterest",
                AnalysisProvider::Generic => "generic",
            }
        };
    let mut trace = new_trace(trace_provider, likely_playlist);
    let mut timing = AnalysisPolicy::new(likely_playlist, provider);
    let _requested_anonymous = !session.use_brave_cookies && session.cookies_path.is_none();
    let mut active_session = session;
    let mut selected: Option<AnalysisResolution> = None;
    let mut last_error = String::new();
    let mut stable_attempts = 0_u8;

    let profiles = media_extraction_profiles(parsed);
    #[cfg(feature = "qa-media-exact-desktop-test")]
    let profiles = if crate::qa_exact_desktop::fixture_scenario(parsed) == Some("late") {
        // The second actual extraction exercises genuine later enrichment of
        // the authored DASH fixture. No fabricated JSON or production policy.
        vec!["", ""]
    } else {
        profiles
    };
    for (index, extractor_args) in profiles.into_iter().enumerate() {
        if shared_operation_cancelled(flight, operation) {
            trace.finish("cancelled");
            return Err("preparation_cancelled".into());
        }
        if timing.profile_budget(Instant::now(), index).is_none() {
            trace.finish("budget_exhausted");
            break;
        }
        // Select both executables from the same complete verified generation
        // immediately before each spawn. Never use a stale yt-dlp path if the
        // Deno/support integrity check failed on a later profile.
        let verification_started = Instant::now();
        let tools = resolve_tools();
        trace.runtime_verification(index, verification_started.elapsed(), tools.is_ok());
        let (binary, verified_deno, _runtime_identity) = tools.inspect_err(|_| {
            trace.finish("component_unavailable");
        })?;
        if shared_operation_cancelled(flight, operation) {
            trace.finish("cancelled");
            return Err("preparation_cancelled".into());
        }
        let Some(analysis_timeout) = timing.profile_budget(Instant::now(), index) else {
            trace.finish("budget_exhausted");
            break;
        };
        let attempt_started = Instant::now();
        let attempt = extraction::run_analysis_attempt(
            &binary,
            parsed,
            extractor_args,
            &active_session,
            likely_playlist,
            timing.socket_timeout(),
            analysis_timeout,
            signed_fixture_deno,
            verified_deno.as_deref(),
            || shared_operation_cancelled(flight, operation),
        );
        let elapsed = attempt_started.elapsed();
        let output = match attempt {
            Ok(output) => output,
            Err(error) => {
                if error == "preparation_cancelled" || shared_operation_cancelled(flight, operation)
                {
                    trace.record(
                        index,
                        extractor_args,
                        elapsed,
                        analysis_timeout,
                        "cancelled",
                        None,
                        false,
                        false,
                    );
                    trace.finish("cancelled");
                    return Err("preparation_cancelled".into());
                }
                trace.record(
                    index,
                    extractor_args,
                    elapsed,
                    analysis_timeout,
                    "continue_process_error",
                    None,
                    false,
                    false,
                );
                if active_session.use_brave_cookies && is_browser_cookie_copy_error(&error) {
                    active_session = MediaSessionOptions::default();
                    last_error =
                        "No se pudo abrir la sesión local; reintentando sin cookies…".into();
                } else {
                    last_error = error;
                }
                continue;
            }
        };
        if !output.status.success() {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
            last_error = if message.is_empty() {
                "El enlace no pudo analizarse".into()
            } else {
                message
            };
            if provider.stops_on_error(&last_error) {
                trace.record(
                    index,
                    extractor_args,
                    elapsed,
                    analysis_timeout,
                    "stop_provider_refusal",
                    None,
                    false,
                    false,
                );
                trace.finish("provider_refusal");
                if selected
                    .as_ref()
                    .is_some_and(|resolution| analysis_contract_complete(&resolution.json))
                {
                    break;
                }
                return Err(sanitize_media_error_for_display(&last_error));
            }
            trace.record(
                index,
                extractor_args,
                elapsed,
                analysis_timeout,
                "continue_provider_error",
                None,
                false,
                false,
            );
            if active_session.use_brave_cookies && is_browser_cookie_copy_error(&last_error) {
                active_session = MediaSessionOptions::default();
            }
            continue;
        }
        let value = match serde_json::from_slice::<Value>(&output.stdout) {
            Ok(value) => value,
            Err(error) => {
                last_error = format!("El resolvedor devolvió una respuesta inválida: {error}");
                trace.record(
                    index,
                    extractor_args,
                    elapsed,
                    analysis_timeout,
                    "continue_invalid_json",
                    None,
                    false,
                    false,
                );
                continue;
            }
        };
        if value.get("has_drm").and_then(Value::as_bool) == Some(true) {
            trace.record(
                index,
                extractor_args,
                elapsed,
                analysis_timeout,
                "stop_drm",
                None,
                false,
                false,
            );
            trace.finish("drm");
            if selected
                .as_ref()
                .is_some_and(|resolution| analysis_contract_complete(&resolution.json))
            {
                break;
            }
            return Err("This content is DRM protected".into());
        }
        let profile = extractor_args.to_string();
        if flat_playlist_ready(&value) {
            // Flat playlists have no video tracks by design. Do not spawn
            // any compatibility player profiles or clone an unused artifact.
            trace.record(
                index,
                extractor_args,
                elapsed,
                analysis_timeout,
                "stop_playlist_ready",
                None,
                true,
                true,
            );
            trace.finish("playlist_ready");
            trace.returned_result(true);
            return Ok(AnalysisResolution {
                json: value,
                profile,
                artifacts: vec![],
            });
        }

        let artifact = raw_extraction_artifact(
            parsed,
            parsed.as_str(),
            &profile,
            &active_session,
            ResolutionPolicy::Analysis,
            value.clone(),
        );
        let mut selected_changed = true;
        let merged = match &mut selected {
            Some(resolution) => {
                if prefer_analysis_candidate(&resolution.json, &value) {
                    resolution.json = value;
                    resolution.profile = profile;
                    stable_attempts = 0;
                } else {
                    selected_changed = false;
                    stable_attempts = stable_attempts.saturating_add(1);
                }
                resolution.artifacts.push(artifact);
                resolution
            }
            slot @ None => slot.insert(AnalysisResolution {
                json: value,
                profile,
                artifacts: vec![artifact],
            }),
        };

        let usable = analysis_contract_complete(&merged.json);
        if usable {
            timing.mark_usable(Instant::now());
        }
        let done = quality_discovery_complete(&merged.json, stable_attempts);
        #[cfg(feature = "qa-media-exact-desktop-test")]
        let done = if index == 0
            && crate::qa_exact_desktop::fixture_scenario(parsed).is_some()
            && usable
        {
            // Controlled delay only for the fixed local fixture; options are
            // still constructed from genuine signed-runtime extraction.
            false
        } else {
            done
        };
        if usable && !done && flight.first_usable.get().is_none() {
            let preview = super::analysis::first_usable_preview(&merged.json);
            #[cfg(feature = "qa-media-performance")]
            let preview = preview.map(|mut preview| {
                // Never bind the current generation to metadata from a
                // previous winner or silently changed authenticated session.
                if selected_changed
                    && _requested_anonymous
                    && !active_session.use_brave_cookies
                    && active_session.cookies_path.is_none()
                    && verified_deno.is_some()
                {
                    if let (Some(identity), Some(artifact)) =
                        (_runtime_identity, merged.artifacts.last())
                    {
                        preview.exact_evidence = super::exact_choice_artifact::early_evidence(
                            parsed.as_str(),
                            &artifact.profile,
                            &artifact.raw_json,
                            identity,
                            artifact.captured_at,
                            artifact.expires_at,
                        );
                    }
                }
                preview
            });
            if publish_first_usable_projection(
                flight,
                operation,
                &mut observer,
                &merged.json,
                preview,
            ) {
                trace.first_preview_published();
                #[cfg(feature = "qa-media-exact-desktop-test")]
                crate::qa_exact_desktop::hold_after_projection(parsed, || {
                    shared_operation_cancelled(flight, operation)
                });
            }
        }
        trace.record(
            index,
            extractor_args,
            elapsed,
            analysis_timeout,
            if done && stable_attempts >= 2 {
                "stop_stable_attempts"
            } else if done {
                "stop_quality_complete"
            } else if usable {
                "continue_more_quality"
            } else {
                "continue_incomplete"
            },
            merged.artifacts.last().map(|artifact| &artifact.raw_json),
            usable,
            selected_changed,
        );
        if done {
            trace.finish(if stable_attempts >= 2 {
                "stable_attempts"
            } else {
                "quality_complete"
            });
            break;
        }
    }
    if selected.is_none() {
        if let Some((embed_source, timeout)) =
            tiktok_embed_source_url(parsed).zip(timing.embed_budget(Instant::now()))
        {
            if shared_operation_cancelled(flight, operation) {
                trace.finish("cancelled");
                return Err("preparation_cancelled".into());
            }
            let embed_index = media_extraction_profiles(parsed).len();
            let verification_started = Instant::now();
            let tools = resolve_tools();
            trace.runtime_verification(embed_index, verification_started.elapsed(), tools.is_ok());
            let (binary, verified_deno, _runtime_identity) = tools.inspect_err(|_| {
                trace.finish("component_unavailable");
            })?;
            if shared_operation_cancelled(flight, operation) {
                trace.finish("cancelled");
                return Err("preparation_cancelled".into());
            }
            let Some(timeout) = timing
                .embed_budget(Instant::now())
                .map(|remaining| remaining.min(timeout))
            else {
                trace.finish("budget_exhausted");
                return Err(sanitize_media_error_for_display(if last_error.is_empty() {
                    "El enlace no pudo analizarse"
                } else {
                    &last_error
                }));
            };
            let embed_started = Instant::now();
            let embed_result = extraction::run_tiktok_embed_attempt(
                &binary,
                &embed_source,
                &active_session,
                timeout,
                timing.socket_timeout(),
                "1",
                Some(verified_deno.as_deref()),
                || shared_operation_cancelled(flight, operation),
            );
            let embed_elapsed = embed_started.elapsed();
            match embed_result {
                Ok(output) if output.status.success() => {
                    match serde_json::from_slice::<Value>(&output.stdout) {
                        Ok(value) => {
                            let candidate = value
                                .get("entries")
                                .and_then(Value::as_array)
                                .and_then(|entries| entries.first())
                                .cloned()
                                .unwrap_or(value);
                            if json_exposes_reproducible_stream(&candidate) {
                                trace.record(
                                    embed_index,
                                    "tiktok-embed",
                                    embed_elapsed,
                                    timeout,
                                    "stop_embed_usable",
                                    Some(&candidate),
                                    true,
                                    true,
                                );
                                trace.finish("embed_usable");
                                selected = Some(AnalysisResolution {
                                    json: candidate.clone(),
                                    profile: "tiktok-embed".into(),
                                    artifacts: vec![raw_extraction_artifact(
                                        parsed,
                                        &embed_source,
                                        "tiktok-embed",
                                        &active_session,
                                        ResolutionPolicy::Analysis,
                                        candidate,
                                    )],
                                });
                            } else {
                                trace.record(
                                    embed_index,
                                    "tiktok-embed",
                                    embed_elapsed,
                                    timeout,
                                    "stop_embed_incomplete",
                                    Some(&candidate),
                                    false,
                                    false,
                                );
                                trace.finish("embed_incomplete");
                                last_error = "TikTok no entregó un flujo reproducible; la plataforma rechazó la extracción".into();
                            }
                        }
                        Err(error) => {
                            trace.record(
                                embed_index,
                                "tiktok-embed",
                                embed_elapsed,
                                timeout,
                                "stop_embed_invalid_json",
                                None,
                                false,
                                false,
                            );
                            trace.finish("embed_invalid_json");
                            last_error = format!(
                                "yt-dlp devolvió una respuesta alternativa inválida: {error}"
                            )
                        }
                    }
                }
                Ok(output) => {
                    trace.record(
                        embed_index,
                        "tiktok-embed",
                        embed_elapsed,
                        timeout,
                        "stop_embed_error",
                        None,
                        false,
                        false,
                    );
                    trace.finish("embed_error");
                    let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    if !message.is_empty() {
                        last_error = message;
                    }
                }
                Err(error) if error == "preparation_cancelled" => {
                    trace.record(
                        embed_index,
                        "tiktok-embed",
                        embed_elapsed,
                        timeout,
                        "cancelled",
                        None,
                        false,
                        false,
                    );
                    trace.finish("cancelled");
                    return Err(error);
                }
                Err(error) => {
                    trace.record(
                        embed_index,
                        "tiktok-embed",
                        embed_elapsed,
                        timeout,
                        "stop_embed_error",
                        None,
                        false,
                        false,
                    );
                    trace.finish("embed_error");
                    last_error = error;
                }
            }
        }
    }
    trace.returned_result(selected.is_some());
    #[cfg(feature = "qa-media-exact-desktop-test")]
    if let Some(resolution) = selected.as_ref() {
        crate::qa_exact_desktop::record_final(parsed, &resolution.json);
    }
    selected.ok_or_else(|| {
        if last_error.is_empty() {
            "El enlace no pudo analizarse".to_string()
        } else {
            sanitize_media_error_for_display(&last_error)
        }
    })
}

fn resolve_preview_uncached(
    parsed: &Url,
    app: &AppHandle,
    operation: Option<&Arc<WindowOperation>>,
    flight: &Arc<InFlight>,
) -> Result<PreviewResolution, String> {
    let MediaPreviewBudget {
        retries,
        extractor_retries,
        socket_timeout,
        timeout_seconds,
    } = media_preview_budget(parsed);
    let binary = resolver_binary(app)?;
    let mut selected = None;
    let mut selected_profile = String::new();
    let mut artifacts = Vec::new();
    let mut last_error = String::new();
    // Keep YouTube native preparation within one preview request; the UI
    // will offer the official link rather than restarting a timed-out job.
    let youtube = media_host_is(parsed, "youtube.com") || media_host_is(parsed, "youtu.be");
    let deadline = youtube.then(|| Instant::now() + Duration::from_secs(26));

    for (attempt_index, extractor_args) in media_extraction_profiles(parsed).into_iter().enumerate()
    {
        if shared_operation_cancelled(flight, operation) {
            return Err("preparation_cancelled".into());
        }
        let timeout_seconds = if let Some(deadline) = deadline {
            let remaining = deadline.saturating_duration_since(Instant::now()).as_secs();
            if remaining == 0 {
                break;
            }
            remaining.min(if attempt_index == 0 { 12 } else { 8 })
        } else {
            timeout_seconds
        };
        let attempt = extraction::run_preview_attempt(
            &binary,
            parsed,
            extractor_args,
            socket_timeout,
            retries,
            extractor_retries,
            timeout_seconds,
            operation,
        );
        let output = match attempt {
            Ok(output) => output,
            Err(error) => {
                if error == "preparation_cancelled" || shared_operation_cancelled(flight, operation)
                {
                    return Err("preparation_cancelled".into());
                }
                last_error = error;
                continue;
            }
        };
        if !output.status.success() {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if preview_access_refused(&message) {
                return Err(sanitize_media_error_for_display(&message));
            }
            last_error = if message.is_empty() {
                "La fuente no ofrece una vista previa reproducible sin descargar".into()
            } else {
                message
            };
            continue;
        }
        let value = match serde_json::from_slice::<Value>(&output.stdout) {
            Ok(value) => value,
            Err(error) => {
                last_error = format!("yt-dlp devolvió una vista previa inválida: {error}");
                continue;
            }
        };
        let raw_value = value.clone();
        let replaces_selected = selected
            .as_ref()
            .map(|current| media_metadata_quality(&value) > media_metadata_quality(current))
            .unwrap_or(true);
        retain_richer_media_metadata(&mut selected, value);
        artifacts.push(raw_extraction_artifact(
            parsed,
            parsed.as_str(),
            extractor_args,
            &MediaSessionOptions::default(),
            ResolutionPolicy::PreviewFast,
            raw_value,
        ));
        if replaces_selected {
            selected_profile = extractor_args.to_string();
        }
        if selected.as_ref().is_some_and(preview_complete) {
            break;
        }
    }

    if selected.is_none() {
        if let Some(embed_source) = tiktok_embed_source_url(parsed) {
            if shared_operation_cancelled(flight, operation) {
                return Err("preparation_cancelled".into());
            }
            match extraction::run_tiktok_embed_attempt(
                &binary,
                &embed_source,
                &MediaSessionOptions::default(),
                Duration::from_secs(45),
                "15",
                "3",
                None,
                || shared_operation_cancelled(flight, operation),
            ) {
                Ok(output) if output.status.success() => {
                    match serde_json::from_slice::<Value>(&output.stdout) {
                        Ok(value) => {
                            let candidate = value
                                .get("entries")
                                .and_then(Value::as_array)
                                .and_then(|entries| entries.first())
                                .cloned()
                                .unwrap_or(value);
                            if json_exposes_reproducible_stream(&candidate) {
                                artifacts.push(raw_extraction_artifact(
                                    parsed,
                                    &embed_source,
                                    "tiktok-embed",
                                    &MediaSessionOptions::default(),
                                    ResolutionPolicy::PreviewFast,
                                    candidate.clone(),
                                ));
                                selected = Some(candidate);
                                selected_profile = "tiktok-embed".into();
                            } else {
                                last_error = "TikTok no entregó un flujo reproducible; la plataforma rechazó la extracción".into();
                            }
                        }
                        Err(error) => {
                            last_error = format!(
                                "yt-dlp devolvió una vista previa alternativa inválida: {error}"
                            );
                        }
                    }
                }
                Ok(output) => {
                    let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    if !message.is_empty() {
                        last_error = message;
                    }
                }
                Err(error) if error == "preparation_cancelled" => return Err(error),
                Err(error) => last_error = error,
            }
        }
    }

    selected
        .map(|json| ResolvedMedia {
            json,
            profile: selected_profile,
            artifacts,
        })
        .ok_or_else(|| {
            if last_error.is_empty() {
                "La fuente no ofrece una vista previa reproducible sin descargar".to_string()
            } else {
                sanitize_media_error_for_display(&last_error)
            }
        })
}

fn preview_access_refused(error: &str) -> bool {
    let message = error.to_ascii_lowercase();
    [
        "http error 401",
        "http error 403",
        "sign in to confirm",
        "login required",
        "private video",
        "authentication required",
    ]
    .iter()
    .any(|reason| message.contains(reason))
}

fn preview_complete(value: &Value) -> bool {
    let selected = super::player_preview_selected_entry(value);
    let selected_codec = first_string(selected, &["acodec"]);
    let selected_has_audio = !selected_codec.is_empty() && selected_codec != "none";
    let separate_audio = super::player_preview_audio_entry(value).is_some();
    !first_string(value, &["title", "fulltitle"]).is_empty()
        && json_exposes_reproducible_stream(value)
        && !first_string(selected, &["url"]).is_empty()
        && (selected_has_audio || separate_audio)
        && value
            .get("formats")
            .and_then(Value::as_array)
            .is_some_and(|formats| {
                formats.iter().any(|format| {
                    !first_string(format, &["url"]).is_empty()
                        && first_string(format, &["vcodec"]) != "none"
                })
            })
}

fn shared_operation_cancelled(
    flight: &Arc<InFlight>,
    operation: Option<&Arc<WindowOperation>>,
) -> bool {
    flight.cancelled.load(Ordering::SeqCst)
        || operation.is_some_and(|owner| {
            flight.consumers.load(Ordering::SeqCst) <= 1 && window_operation_is_cancelled(owner)
        })
}

fn clone_resolution_result(
    result: &Result<ResolvedMedia, String>,
) -> Result<ResolvedMedia, String> {
    result
        .as_ref()
        .map(|resolution| AnalysisResolution {
            json: resolution.json.clone(),
            profile: resolution.profile.clone(),
            artifacts: resolution.artifacts.clone(),
        })
        .map_err(Clone::clone)
}

#[cfg(test)]
fn publish_first_usable(
    flight: &Arc<InFlight>,
    operation: Option<&Arc<WindowOperation>>,
    observer: &mut Option<AnalysisObserver>,
    value: &Value,
) -> bool {
    publish_first_usable_projection(
        flight,
        operation,
        observer,
        value,
        super::analysis::first_usable_preview(value),
    )
}

fn publish_first_usable_projection(
    flight: &Arc<InFlight>,
    operation: Option<&Arc<WindowOperation>>,
    observer: &mut Option<AnalysisObserver>,
    value: &Value,
    preview: Option<super::MediaAnalysisPreview>,
) -> bool {
    if !analysis_contract_complete(value)
        || value.get("entries").is_some()
        || value.get("has_drm").and_then(Value::as_bool) == Some(true)
    {
        return false;
    }
    if flight.first_usable.get().is_some() || shared_operation_cancelled(flight, operation) {
        return false;
    }
    let Some(preview) = preview else {
        return false;
    };
    let Some(progress) = flight.first_usable.publish(preview) else {
        return false;
    };
    flight.ready.notify_all();
    // A leader can still serve a peer after its own window was closed.
    // Never send that leader's obsolete progress to its old preparation UI.
    if !operation.is_some_and(|owner| window_operation_is_cancelled(owner)) {
        if let Some(observer) = observer.as_mut() {
            observer(&progress);
        }
    }
    true
}

fn wait_for_shared_analysis(
    flight: &std::sync::Arc<InFlight>,
    operation: Option<&Arc<WindowOperation>>,
    mut observer: Option<AnalysisObserver>,
) -> Result<AnalysisResolution, String> {
    let mut shared = flight
        .result
        .lock()
        .map_err(|_| "No se pudo esperar al resolvedor".to_string())?;
    loop {
        if flight.cancelled.load(Ordering::SeqCst)
            || operation.is_some_and(|owner| window_operation_is_cancelled(owner))
        {
            return Err("preparation_cancelled".into());
        }
        if let Some(result) = shared.as_ref() {
            return clone_resolution_result(result);
        }
        if observer.is_some() {
            let partial = flight.first_usable.get();
            if let Some(partial) = partial {
                drop(shared);
                if !operation.is_some_and(|owner| window_operation_is_cancelled(owner)) {
                    if let Some(mut callback) = observer.take() {
                        callback(&partial);
                    }
                }
                shared = flight
                    .result
                    .lock()
                    .map_err(|_| "No se pudo esperar al resolvedor".to_string())?;
                continue;
            }
        }
        let (next, _) = flight
            .ready
            .wait_timeout(shared, Duration::from_millis(100))
            .map_err(|_| "No se pudo esperar al resolvedor".to_string())?;
        shared = next;
    }
}

fn analysis_cache_key(parsed: &Url, session: &MediaSessionOptions) -> String {
    resolution_cache_key(parsed, session, ResolutionPolicy::Analysis)
}

fn preview_cache_key(parsed: &Url) -> String {
    resolution_cache_key(
        parsed,
        &MediaSessionOptions::default(),
        ResolutionPolicy::PreviewFast,
    )
}

fn resolution_cache_key(
    parsed: &Url,
    session: &MediaSessionOptions,
    policy: ResolutionPolicy,
) -> String {
    let mut url_hasher = Sha256::new();
    url_hasher.update(parsed.as_str().as_bytes());
    let url_fingerprint = format!("{:x}", url_hasher.finalize());
    let session_key = if session.use_brave_cookies {
        "brave".to_string()
    } else if let Some(path) = &session.cookies_path {
        format!("netscape:{}", path.to_string_lossy())
    } else {
        "anonymous".to_string()
    };
    let policy_key = match policy {
        ResolutionPolicy::Analysis => "analysis",
        ResolutionPolicy::PreviewFast => "preview-fast",
    };
    format!(
        "media:v1|url:{}|{}|{}|policy={policy_key}",
        url_fingerprint,
        media_provider_key(parsed),
        session_key
    )
}

fn media_provider_key(parsed: &Url) -> String {
    if media_host_is(parsed, "youtube.com") || media_host_is(parsed, "youtu.be") {
        "youtube".into()
    } else if media_host_is(parsed, "tiktok.com") {
        "tiktok".into()
    } else {
        parsed.host_str().unwrap_or("unknown").into()
    }
}

fn session_fingerprint(session: &MediaSessionOptions) -> String {
    let identity = if session.use_brave_cookies {
        "brave".to_string()
    } else if let Some(path) = &session.cookies_path {
        format!("netscape:{}", path.to_string_lossy())
    } else {
        "anonymous".to_string()
    };
    let mut hasher = Sha256::new();
    hasher.update(identity.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn raw_extraction_artifact(
    request_url: &Url,
    source_url: &str,
    profile: &str,
    session: &MediaSessionOptions,
    policy: ResolutionPolicy,
    raw_json: Value,
) -> RawExtractionArtifact {
    let expires_at =
        collect_stream_expiration(&raw_json).map(|unix| UNIX_EPOCH + Duration::from_secs(unix));
    RawExtractionArtifact {
        provider: media_provider_key(request_url),
        request_url: request_url.as_str().to_string(),
        source_url: source_url.to_string(),
        profile: profile.to_string(),
        session_fingerprint: session_fingerprint(session),
        policy,
        captured_at: SystemTime::now(),
        expires_at,
        raw_json,
    }
}

pub(super) fn prepare_download_reuse(
    parsed: &Url,
    session: &MediaSessionOptions,
    selector: &str,
    output_mode: &str,
    app_data: &std::path::Path,
) -> Option<DownloadReuseAttempt> {
    if !anonymous_session(session) {
        return None;
    }
    let candidates = [
        resolution_cache_get(&analysis_cache_key(parsed, session)),
        resolution_cache_get(&preview_cache_key(parsed)),
    ];
    let session_key = session_fingerprint(session);
    for resolution in candidates.into_iter().flatten() {
        for artifact in resolution.artifacts.iter().rev() {
            if !download_artifact_compatible(artifact, parsed, &session_key, selector, output_mode)
            {
                continue;
            }
            let source_url = artifact.source_url.clone();
            let Some(parsed_source) = Url::parse(&source_url).ok() else {
                continue;
            };
            let Some(info_json) = materialize_download_artifact(&artifact.raw_json, app_data)
            else {
                continue;
            };
            return Some(DownloadReuseAttempt {
                extractor_args: artifact.profile.clone(),
                source_url,
                parsed_source,
                selector: selector.to_string(),
                info_json,
            });
        }
    }
    None
}

fn download_artifact_compatible(
    artifact: &RawExtractionArtifact,
    parsed: &Url,
    expected_session: &str,
    selector: &str,
    output_mode: &str,
) -> bool {
    if super::selector_pins_video(selector)
        || artifact.provider != media_provider_key(parsed)
        || artifact.request_url != parsed.as_str()
        || artifact.session_fingerprint != expected_session
        || !matches!(
            artifact.policy,
            ResolutionPolicy::Analysis | ResolutionPolicy::PreviewFast
        )
        || artifact.raw_json.get("entries").is_some()
    {
        return false;
    }
    if artifact
        .expires_at
        .is_some_and(|expires| expires <= SystemTime::now() + ANALYSIS_URL_SAFETY_MARGIN)
    {
        return false;
    }
    if artifact.source_url.trim().is_empty() {
        return false;
    }

    let formats = artifact
        .raw_json
        .get("formats")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let has_audio = formats.iter().any(usable_audio_format);
    let height_limit = selector_height_limit(selector);
    let has_video = formats.iter().any(|format| {
        usable_video_format(format)
            && height_limit.is_none_or(|limit| {
                format
                    .get("height")
                    .and_then(Value::as_u64)
                    .is_some_and(|height| height <= u64::from(limit))
            })
    });
    let explicit_format_id = selector_explicit_format_id(selector);
    if let Some(format_id) = explicit_format_id {
        if !formats.iter().any(|format| {
            first_string(format, &["format_id"]) == format_id
                && (!format
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .is_empty())
        }) {
            return false;
        }
    }

    match output_mode {
        "audio_best" | "audio_mp3" | "audio_m4a" | "audio_opus" | "audio_flac"
        | "audio_flac_hires" | "audio_flac_max" => has_audio,
        "source" => has_audio || has_video,
        "video_mp4" | "video_webm" | "video_mkv" => has_video && has_audio,
        _ => false,
    }
}

fn usable_audio_format(format: &Value) -> bool {
    !first_string(format, &["url"]).is_empty()
        && !matches!(first_string(format, &["acodec"]).as_str(), "" | "none")
}

fn usable_video_format(format: &Value) -> bool {
    !first_string(format, &["url"]).is_empty()
        && !matches!(first_string(format, &["vcodec"]).as_str(), "" | "none")
}

fn selector_height_limit(selector: &str) -> Option<u32> {
    let lower = selector.to_ascii_lowercase();
    let marker = "height<=";
    let start = lower.find(marker)? + marker.len();
    let digits: String = lower[start..]
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn selector_explicit_format_id(selector: &str) -> Option<String> {
    let candidate = selector.split('/').next()?.trim();
    if candidate.is_empty()
        || candidate.contains('[')
        || candidate.contains('*')
        || candidate.contains('+')
        || candidate.starts_with("best")
    {
        return None;
    }
    candidate
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
        .then(|| candidate.to_string())
}

fn materialize_download_artifact(
    raw_json: &Value,
    app_data: &std::path::Path,
) -> Option<PrivateInfoArtifact> {
    let bytes = serde_json::to_vec(raw_json).ok()?;
    PrivateInfoWriter::create(app_data)
        .ok()?
        .finish(&bytes)
        .ok()
}

fn analysis_cache_get(key: &str) -> Option<AnalysisResolution> {
    resolution_cache_get(key)
}

fn resolution_cache_get(key: &str) -> Option<ResolvedMedia> {
    let state = ANALYSIS_STATE.get_or_init(|| Mutex::new(AnalysisState::default()));
    let mut state = state.lock().ok()?;
    let now = SystemTime::now();
    let expired = state
        .cache
        .get(key)
        .is_some_and(|entry| entry.expires_at <= now);
    if expired {
        state.cache.remove(key);
        return None;
    }
    state.clock = state.clock.saturating_add(1);
    let tick = state.clock;
    state.cache.get_mut(key).map(|entry| {
        entry.last_used = tick;
        AnalysisResolution {
            json: entry.resolution.json.clone(),
            profile: entry.resolution.profile.clone(),
            artifacts: entry.resolution.artifacts.clone(),
        }
    })
}

fn analysis_cache_put(key: &str, resolution: &AnalysisResolution) {
    resolution_cache_put(key, resolution)
}

fn resolution_cache_put(key: &str, resolution: &ResolvedMedia) {
    let Some(expires_at) = effective_stream_expiration(&resolution.json) else {
        return;
    };
    let state = ANALYSIS_STATE.get_or_init(|| Mutex::new(AnalysisState::default()));
    let Ok(mut state) = state.lock() else { return };
    state.clock = state.clock.saturating_add(1);
    let tick = state.clock;
    state.cache.insert(
        key.to_string(),
        CacheEntry {
            resolution: AnalysisResolution {
                json: resolution.json.clone(),
                profile: resolution.profile.clone(),
                artifacts: resolution.artifacts.clone(),
            },
            expires_at,
            last_used: tick,
        },
    );
    while state.cache.len() > ANALYSIS_CACHE_LIMIT {
        if let Some(oldest) = state
            .cache
            .iter()
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(key, _)| key.clone())
        {
            state.cache.remove(&oldest);
        } else {
            break;
        }
    }
}

fn effective_stream_expiration(value: &Value) -> Option<SystemTime> {
    let now = SystemTime::now();
    let configured = now.checked_add(ANALYSIS_CACHE_TTL)?;
    let known = collect_stream_expiration(value).map(|unix| UNIX_EPOCH + Duration::from_secs(unix));
    Some(match known {
        Some(expiration) => configured.min(
            expiration
                .checked_sub(ANALYSIS_URL_SAFETY_MARGIN)
                .unwrap_or(UNIX_EPOCH),
        ),
        None => configured,
    })
}

fn collect_stream_expiration(value: &Value) -> Option<u64> {
    let mut earliest = None;
    fn visit(value: &Value, earliest: &mut Option<u64>) {
        match value {
            Value::Object(map) => {
                if let Some(url) = map.get("url").and_then(Value::as_str) {
                    if let Ok(parsed) = Url::parse(url) {
                        for (name, value) in parsed.query_pairs() {
                            if matches!(name.as_ref(), "expire" | "expires") {
                                if let Ok(timestamp) = value.parse::<u64>() {
                                    *earliest =
                                        Some(earliest.map_or(timestamp, |old| old.min(timestamp)));
                                }
                            }
                        }
                    }
                }
                for child in map.values() {
                    visit(child, earliest);
                }
            }
            Value::Array(values) => {
                for child in values {
                    visit(child, earliest);
                }
            }
            _ => {}
        }
    }
    visit(value, &mut earliest);
    earliest
}

fn metadata_complete(value: &Value) -> bool {
    !first_string(value, &["title", "fulltitle"]).is_empty()
        && (value.get("duration").and_then(Value::as_f64).is_some()
            || value.get("entries").is_some())
}

fn analysis_contract_complete(value: &Value) -> bool {
    value.get("has_drm").and_then(Value::as_bool) != Some(true)
        && metadata_complete(value)
        && json_exposes_reproducible_stream(value)
        && !media_formats(value).is_empty()
}

fn prefer_analysis_candidate(current: &Value, candidate: &Value) -> bool {
    // A later profile's impressive raw height/count must not replace an
    // already usable result with an incomplete one.
    let current_usable = analysis_contract_complete(current);
    let candidate_usable = analysis_contract_complete(candidate);
    if current_usable != candidate_usable {
        return candidate_usable;
    }
    let current_quality = media_metadata_quality(current);
    let candidate_quality = media_metadata_quality(candidate);
    candidate_quality > current_quality
        || (candidate_quality == current_quality
            && selectable_video_count(candidate) > selectable_video_count(current))
}

fn quality_discovery_complete(value: &Value, stable_attempts: u8) -> bool {
    if !analysis_contract_complete(value) {
        return false;
    }
    !media_metadata_needs_quality_fallback(value) || stable_attempts >= 2
}

fn selectable_video_count(value: &Value) -> usize {
    super::formats::source_download_choices(value).0.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reusable_artifact() -> RawExtractionArtifact {
        let request_url = Url::parse("https://www.youtube.com/watch?v=reusable").unwrap();
        let raw_json = serde_json::json!({
            "title": "Reusable",
            "duration": 12,
            "formats": [
                {"format_id":"137","height":1080,"vcodec":"avc1","acodec":"none","url":"https://cdn.example.test/video.mp4?expire=4102444800"},
                {"format_id":"140","height":null,"vcodec":"none","acodec":"mp4a","url":"https://cdn.example.test/audio.m4a?expire=4102444800"}
            ]
        });
        raw_extraction_artifact(
            &request_url,
            request_url.as_str(),
            "",
            &MediaSessionOptions::default(),
            ResolutionPolicy::Analysis,
            raw_json,
        )
    }

    #[test]
    fn analysis_cache_key_scopes_provider_and_session_without_cookie_contents() {
        let parsed = Url::parse("https://www.youtube.com/watch?v=abc").unwrap();
        let anonymous = MediaSessionOptions::default();
        let brave = MediaSessionOptions {
            use_brave_cookies: true,
            cookies_path: None,
        };
        assert_ne!(
            analysis_cache_key(&parsed, &anonymous),
            analysis_cache_key(&parsed, &brave)
        );
        assert!(analysis_cache_key(&parsed, &brave).contains("brave"));
        assert!(!analysis_cache_key(&parsed, &brave).contains("cookie"));
    }

    #[test]
    fn analysis_cache_key_scopes_distinct_urls() {
        let first = Url::parse("https://www.youtube.com/watch?v=first").unwrap();
        let second = Url::parse("https://www.youtube.com/watch?v=second").unwrap();
        let session = MediaSessionOptions::default();

        assert_ne!(
            analysis_cache_key(&first, &session),
            analysis_cache_key(&second, &session)
        );
    }

    #[test]
    fn compatible_raw_artifact_can_seed_video_and_audio_downloads() {
        let artifact = reusable_artifact();
        let parsed = Url::parse("https://www.youtube.com/watch?v=reusable").unwrap();
        let session_key = session_fingerprint(&MediaSessionOptions::default());
        assert!(download_artifact_compatible(
            &artifact,
            &parsed,
            &session_key,
            "bestvideo[height<=1080]+bestaudio/best",
            "video_mp4"
        ));
        assert!(download_artifact_compatible(
            &artifact,
            &parsed,
            &session_key,
            "bestaudio/best",
            "audio_m4a"
        ));
    }

    #[test]
    fn raw_artifact_reuse_isolated_by_session_selector_and_expiration() {
        let parsed = Url::parse("https://www.youtube.com/watch?v=reusable").unwrap();
        let anonymous_key = session_fingerprint(&MediaSessionOptions::default());
        let brave_key = session_fingerprint(&MediaSessionOptions {
            use_brave_cookies: true,
            cookies_path: None,
        });
        let artifact = reusable_artifact();
        assert!(!download_artifact_compatible(
            &artifact,
            &parsed,
            &brave_key,
            "bestvideo[height<=1080]+bestaudio/best",
            "video_mp4"
        ));
        assert!(!download_artifact_compatible(
            &artifact,
            &parsed,
            &anonymous_key,
            "bestvideo[height<=720]+bestaudio/best",
            "video_mp4"
        ));

        let mut expired = artifact.clone();
        expired.expires_at = Some(UNIX_EPOCH);
        assert!(!download_artifact_compatible(
            &expired,
            &parsed,
            &anonymous_key,
            "bestvideo[height<=1080]+bestaudio/best",
            "video_mp4"
        ));
        let mut near_expired = artifact;
        near_expired.expires_at = Some(SystemTime::now() + Duration::from_secs(10));
        assert!(!download_artifact_compatible(
            &near_expired,
            &parsed,
            &anonymous_key,
            "bestvideo[height<=1080]+bestaudio/best",
            "video_mp4"
        ));
    }

    #[test]
    fn search_metadata_and_invalid_raw_artifacts_never_seed_downloads() {
        let parsed = Url::parse("https://www.youtube.com/watch?v=reusable").unwrap();
        let session_key = session_fingerprint(&MediaSessionOptions::default());
        let mut search = reusable_artifact();
        search.raw_json = serde_json::json!({
            "_type": "url",
            "entries": [{"id":"reusable","title":"Search only"}]
        });
        assert!(!download_artifact_compatible(
            &search,
            &parsed,
            &session_key,
            "bestvideo*+bestaudio/best",
            "video_mp4"
        ));

        let mut invalid = reusable_artifact();
        invalid.raw_json = serde_json::json!({"title":"No streams"});
        assert!(!download_artifact_compatible(
            &invalid,
            &parsed,
            &session_key,
            "bestvideo*+bestaudio/best",
            "video_mp4"
        ));
    }

    #[test]
    fn materialized_raw_artifact_is_exact_and_has_a_cleanup_path() {
        let data = tempfile::tempdir().unwrap();
        let raw_json = serde_json::json!({"title":"exact","formats":[],"http_headers":{"Authorization":"dummy"}});
        let artifact = materialize_download_artifact(&raw_json, data.path()).unwrap();
        let path = artifact.path().to_owned();
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written, raw_json);
        assert!(path.starts_with(data.path()));
        drop(artifact);
        assert!(!path.exists());
    }

    #[test]
    fn compatible_cached_artifact_is_selected_for_download_without_synthetic_json() {
        let parsed = Url::parse("https://www.youtube.com/watch?v=reusable").unwrap();
        let artifact = reusable_artifact();
        let key = analysis_cache_key(&parsed, &MediaSessionOptions::default());
        let resolution = AnalysisResolution {
            json: artifact.raw_json.clone(),
            profile: artifact.profile.clone(),
            artifacts: vec![artifact],
        };
        analysis_cache_put(&key, &resolution);
        let data = tempfile::tempdir().unwrap();
        let selected = prepare_download_reuse(
            &parsed,
            &MediaSessionOptions::default(),
            "bestvideo[height<=1080]+bestaudio/best",
            "video_mp4",
            data.path(),
        )
        .unwrap();
        let path = selected.info_json.path().to_owned();
        assert!(path.is_file());
        assert_eq!(selected.extractor_args, "");
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written, resolution.json);
        drop(selected);
        assert!(!path.exists());
    }

    #[test]
    fn authenticated_metadata_cannot_seed_downloads_even_if_previously_cached() {
        let parsed = Url::parse("https://www.youtube.com/watch?v=reusable").unwrap();
        let data = tempfile::tempdir().unwrap();
        for session in [
            MediaSessionOptions {
                use_brave_cookies: true,
                cookies_path: None,
            },
            MediaSessionOptions {
                use_brave_cookies: false,
                cookies_path: Some("dummy-cookie-path".into()),
            },
        ] {
            let mut artifact = reusable_artifact();
            artifact.session_fingerprint = session_fingerprint(&session);
            let key = analysis_cache_key(&parsed, &session);
            let resolution = AnalysisResolution {
                json: artifact.raw_json.clone(),
                profile: artifact.profile.clone(),
                artifacts: vec![artifact],
            };
            analysis_cache_put(&key, &resolution);
            assert!(!anonymous_session(&session));
            assert!(prepare_download_reuse(
                &parsed,
                &session,
                "bestvideo[height<=1080]+bestaudio/best",
                "video_mp4",
                data.path()
            )
            .is_none());
        }
        assert!(anonymous_session(&MediaSessionOptions::default()));
        assert_eq!(std::fs::read_dir(data.path()).unwrap().count(), 0);
    }

    #[test]
    fn signed_url_expiration_can_reduce_metadata_cache_lifetime() {
        let value = serde_json::json!({
            "formats":[{"url":"https://cdn.example.test/x?expire=4102444800"}]
        });
        assert!(effective_stream_expiration(&value).is_some());
    }

    #[test]
    fn nonempty_flat_playlist_needs_no_video_profiles() {
        let inventory = serde_json::json!({
            "_type":"playlist", "title":"Local example",
            "entries":[null, {"id":"test", "url":"https://video.example.test/watch"}]
        });
        assert!(flat_playlist_ready(&inventory));
        assert!(!flat_playlist_ready(
            &serde_json::json!({"entries":[null, {"title":"Unavailable"}]})
        ));
        assert!(!flat_playlist_ready(
            &serde_json::json!({"formats":[{"url":"https://video.example.test/file"}]})
        ));
    }

    #[test]
    fn completeness_levels_keep_a_limited_result_on_the_fallback_path() {
        let limited = serde_json::json!({
            "title": "Example",
            "duration": 10,
            "formats": [{"format_id":"18","height":720,"vcodec":"avc1","acodec":"mp4a","url":"https://cdn.example.test/720.mp4"}]
        });
        assert!(metadata_complete(&limited));
        assert!(analysis_contract_complete(&limited));
        assert!(!quality_discovery_complete(&limited, 0));
        assert!(quality_discovery_complete(&limited, 2));
    }

    #[test]
    fn cache_isolates_urls_sessions_expiration_and_errors() {
        let first = Url::parse("https://www.youtube.com/watch?v=cache-isolation-first").unwrap();
        let second = Url::parse("https://www.youtube.com/watch?v=cache-isolation-second").unwrap();
        let anonymous = MediaSessionOptions::default();
        let brave = MediaSessionOptions {
            use_brave_cookies: true,
            cookies_path: None,
        };
        let first_key = analysis_cache_key(&first, &anonymous);
        let second_key = analysis_cache_key(&second, &anonymous);
        let first_resolution = AnalysisResolution {
            json: serde_json::json!({
                "title": "FIRST",
                "duration": 1,
                "formats": [{
                    "format_id": "18",
                    "height": 720,
                    "vcodec": "avc1",
                    "acodec": "mp4a",
                    "url": "https://cdn.example.test/first.mp4?expire=4102444800"
                }]
            }),
            profile: "first".into(),
            artifacts: vec![],
        };

        analysis_cache_put(&first_key, &first_resolution);
        assert_eq!(
            analysis_cache_get(&first_key)
                .and_then(|resolution| resolution.json.get("title").cloned()),
            Some(Value::String("FIRST".into()))
        );
        assert!(analysis_cache_get(&second_key).is_none());
        assert!(analysis_cache_get(&analysis_cache_key(&first, &brave)).is_none());
        assert!(analysis_cache_get(&analysis_cache_key(
            &Url::parse("https://www.youtube.com/watch?v=cache-isolation-error").unwrap(),
            &anonymous
        ))
        .is_none());

        let expired_key = analysis_cache_key(
            &Url::parse("https://www.youtube.com/watch?v=cache-isolation-expired").unwrap(),
            &anonymous,
        );
        if let Ok(mut state) = ANALYSIS_STATE
            .get_or_init(|| Mutex::new(AnalysisState::default()))
            .lock()
        {
            state.cache.insert(
                expired_key.clone(),
                CacheEntry {
                    resolution: first_resolution,
                    expires_at: UNIX_EPOCH,
                    last_used: 0,
                },
            );
        }
        assert!(analysis_cache_get(&expired_key).is_none());
    }

    #[test]
    fn identical_analysis_waiters_receive_one_shared_result() {
        let flight = std::sync::Arc::new(InFlight {
            first_usable: FirstUsable::default(),
            result: Mutex::new(None),
            ready: Condvar::new(),
            consumers: AtomicUsize::new(2),
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        let waiter_flight = flight.clone();
        let waiter =
            std::thread::spawn(move || wait_for_shared_analysis(&waiter_flight, None, None));
        std::thread::sleep(Duration::from_millis(20));
        if let Ok(mut shared) = flight.result.lock() {
            *shared = Some(Ok(AnalysisResolution {
                json: serde_json::json!({"title":"SHARED"}),
                profile: "shared".into(),
                artifacts: vec![],
            }));
            flight.ready.notify_all();
        }
        let result = waiter.join().unwrap().unwrap();
        assert_eq!(
            result.json.get("title").and_then(Value::as_str),
            Some("SHARED")
        );
    }

    fn usable_progress_fixture(height: u32) -> Value {
        serde_json::json!({
            "title":"Fixture metadata", "duration":12,
            "formats":[
                {"format_id":"video","height":height,"vcodec":"avc1","acodec":"none","ext":"mp4","url":"https://cdn.example.test/video"},
                {"format_id":"audio","vcodec":"none","acodec":"mp4a","ext":"m4a","url":"https://cdn.example.test/audio"}
            ]
        })
    }
    #[test]
    fn first_usable_progress_is_shared_before_final_and_not_replaced_by_later_profile() {
        let flight = Arc::new(InFlight {
            first_usable: FirstUsable::default(),
            result: Mutex::new(None),
            ready: Condvar::new(),
            consumers: AtomicUsize::new(2),
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        let (leader_tx, leader_rx) = std::sync::mpsc::channel();
        let (peer_tx, peer_rx) = std::sync::mpsc::channel();
        let waiter_flight = flight.clone();
        let waiter = std::thread::spawn(move || {
            wait_for_shared_analysis(
                &waiter_flight,
                None,
                Some(Box::new(move |json| {
                    peer_tx.send(json.available_video_heights[0]).unwrap();
                })),
            )
        });
        let mut observer: Option<AnalysisObserver> = Some(Box::new(move |json| {
            leader_tx.send(json.available_video_heights[0]).unwrap();
        }));
        let initial = usable_progress_fixture(720);
        let final_value = usable_progress_fixture(1080);
        publish_first_usable(
            &flight,
            None,
            &mut observer,
            &serde_json::json!({"title":"not ready"}),
        );
        assert!(flight.first_usable.get().is_none());
        publish_first_usable(&flight, None, &mut observer, &initial);
        assert_eq!(leader_rx.recv_timeout(Duration::from_secs(1)).unwrap(), 720);
        assert_eq!(peer_rx.recv_timeout(Duration::from_secs(1)).unwrap(), 720);
        assert!(flight.result.lock().unwrap().is_none());
        publish_first_usable(&flight, None, &mut observer, &final_value);
        assert!(leader_rx.try_recv().is_err());
        assert!(peer_rx.try_recv().is_err());
        *flight.result.lock().unwrap() = Some(Ok(AnalysisResolution {
            json: final_value,
            profile: "new".into(),
            artifacts: vec![],
        }));
        flight.ready.notify_all();
        assert_eq!(
            waiter.join().unwrap().unwrap().json["formats"][0]["height"],
            1080
        );
    }

    #[test]
    fn cancelled_waiter_does_not_get_late_first_usable_progress() {
        let flight = Arc::new(InFlight {
            first_usable: FirstUsable::default(),
            result: Mutex::new(None),
            ready: Condvar::new(),
            consumers: AtomicUsize::new(1),
            cancelled: Arc::new(AtomicBool::new(true)),
        });
        flight
            .first_usable
            .publish(
                super::super::analysis::first_usable_preview(&usable_progress_fixture(720))
                    .unwrap(),
            )
            .unwrap();
        let result = wait_for_shared_analysis(
            &flight,
            None,
            Some(Box::new(|_| panic!("cancelled progress emitted"))),
        );
        assert_eq!(result.err().as_deref(), Some("preparation_cancelled"));
    }

    #[test]
    fn first_usable_is_not_replaced_by_later_higher_unusable_raw_metadata() {
        let current = usable_progress_fixture(720);
        let mut broken = usable_progress_fixture(2160);
        broken["formats"][0].as_object_mut().unwrap().remove("url");
        broken["formats"][1].as_object_mut().unwrap().remove("url");
        assert!(!prefer_analysis_candidate(&current, &broken));
        assert!(prefer_analysis_candidate(&broken, &current));
        assert!(prefer_analysis_candidate(
            &current,
            &usable_progress_fixture(1080)
        ));
        let mut drm = usable_progress_fixture(2160);
        drm["has_drm"] = serde_json::json!(true);
        assert!(!prefer_analysis_candidate(&current, &drm));
    }

    #[test]
    fn analysis_joint_runtime_preflight_error_stops_before_any_spawn_or_progress() {
        let flight = Arc::new(InFlight {
            first_usable: FirstUsable::default(),
            result: Mutex::new(None),
            ready: Condvar::new(),
            consumers: AtomicUsize::new(1),
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        let parsed = Url::parse("https://www.youtube.com/watch?v=synthetic").unwrap();
        let mut verified = 0;
        let result = resolve_analysis_uncached_using(
            &parsed,
            MediaSessionOptions::default(),
            None,
            &flight,
            || {
                verified += 1;
                Err("verified generation unavailable".into())
            },
            |provider, playlist| AnalysisTrace::with_path(None, provider, playlist),
            None,
            Some(Box::new(|_| panic!("unverified runtime emitted progress"))),
        );
        assert_eq!(verified, 1);
        assert_eq!(
            result.err().as_deref(),
            Some("verified generation unavailable")
        );
        assert!(flight.first_usable.get().is_none());
    }

    #[test]
    fn preview_complete_primary_can_stop_before_secondary_profile() {
        let complete = serde_json::json!({
            "title": "Preview",
            "duration": 10,
            "requested_formats": [
                {"url":"https://cdn.example.test/video.mp4","vcodec":"avc1","acodec":"none"},
                {"url":"https://cdn.example.test/audio.m4a","vcodec":"none","acodec":"mp4a"}
            ],
            "formats": [
                {"format_id":"18","height":360,"vcodec":"avc1","acodec":"mp4a","url":"https://cdn.example.test/video.mp4"}
            ]
        });
        assert!(preview_complete(&complete));
    }

    #[test]
    fn preview_incomplete_result_continues_to_compatibility_profiles() {
        let incomplete = serde_json::json!({
            "title": "Preview",
            "duration": 10,
            "formats": [{"format_id":"137","height":1080,"vcodec":"avc1","acodec":"none"}]
        });
        assert!(!preview_complete(&incomplete));
        let youtube = Url::parse("https://www.youtube.com/watch?v=preview-fallback").unwrap();
        assert!(media_extraction_profiles(&youtube).len() >= 3);
    }

    #[test]
    fn preview_policy_cache_key_is_distinct_from_analysis() {
        let parsed = Url::parse("https://www.youtube.com/watch?v=preview-policy").unwrap();
        let session = MediaSessionOptions::default();
        assert_ne!(
            resolution_cache_key(&parsed, &session, ResolutionPolicy::Analysis),
            preview_cache_key(&parsed)
        );
    }

    #[test]
    fn four_preview_consumers_share_one_flight() {
        let flight = std::sync::Arc::new(InFlight {
            first_usable: FirstUsable::default(),
            result: Mutex::new(None),
            ready: Condvar::new(),
            consumers: AtomicUsize::new(1),
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        for _ in 0..3 {
            flight.consumers.fetch_add(1, Ordering::SeqCst);
        }
        assert_eq!(flight.consumers.load(Ordering::SeqCst), 4);
        assert!(!flight.cancelled.load(Ordering::SeqCst));
    }

    #[test]
    fn dropping_one_preview_consumer_keeps_another_active() {
        let flight = std::sync::Arc::new(InFlight {
            first_usable: FirstUsable::default(),
            result: Mutex::new(None),
            ready: Condvar::new(),
            consumers: AtomicUsize::new(0),
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        flight.consumers.fetch_add(2, Ordering::SeqCst);
        let peer = FlightConsumer {
            flight: flight.clone(),
        };
        drop(peer);
        assert_eq!(flight.consumers.load(Ordering::SeqCst), 1);
        assert!(!flight.cancelled.load(Ordering::SeqCst));
    }

    #[test]
    fn analysis_reuse_requires_preview_complete() {
        let analysis_only = serde_json::json!({
            "title": "Analysis",
            "duration": 10,
            "formats": [{"format_id":"137","height":1080,"vcodec":"avc1","acodec":"none","url":"https://cdn.example.test/video.mp4"}]
        });
        assert!(!preview_complete(&analysis_only));
    }
}

#[cfg(all(
    test,
    windows,
    feature = "qa-media-folder-v3",
    feature = "qa-media-performance"
))]
pub(crate) fn qa_real_folder_metadata_trace(
    binary: &std::path::Path,
    deno: &std::path::Path,
    output: &std::path::Path,
) -> Result<(), String> {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    // Deliberately generated synthetic header; no downloaded media, protected
    // music, cookies, external URLs or account data. yt-dlp gets metadata only.
    const BODY: &[u8] = b"\0\0\0\x18ftypisom\0\0\0\0isommp41";
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let child_stop = stop.clone();
    let server = std::thread::spawn(move || {
        while !child_stop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut request = [0u8; 8192];
                    let n = stream.read(&mut request).unwrap_or(0);
                    if n == 0 {
                        continue;
                    }
                    let head = request[..n].starts_with(b"HEAD ");
                    let header = format!("HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", BODY.len());
                    let _ = stream.write_all(header.as_bytes());
                    if !head {
                        let _ = stream.write_all(BODY);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(_) => break,
            }
        }
    });
    let parsed = Url::parse(&format!("http://{address}/private-fixture-marker.mp4"))
        .map_err(|e| e.to_string())?;
    let flight = Arc::new(InFlight {
        first_usable: FirstUsable::default(),
        result: Mutex::new(None),
        ready: Condvar::new(),
        consumers: AtomicUsize::new(1),
        cancelled: Arc::new(AtomicBool::new(false)),
    });
    let result = resolve_analysis_uncached_using(
        &parsed,
        MediaSessionOptions::default(),
        None,
        &flight,
        || Ok((binary.to_path_buf(), Some(deno.to_path_buf()), None)),
        |provider, playlist| {
            AnalysisTrace::with_path(Some(output.to_path_buf()), provider, playlist)
        },
        Some(deno),
        None,
    );
    stop.store(true, Ordering::SeqCst);
    server
        .join()
        .map_err(|_| "synthetic metadata fixture thread failed".to_string())?;
    let resolution = result?;
    if resolution.json.get("url").is_none() && resolution.json.get("formats").is_none() {
        return Err("synthetic metadata result missing stream fields".into());
    }
    let receipt = std::fs::read_to_string(output).map_err(|e| e.to_string())?;
    if receipt.contains("private-fixture-marker")
        || receipt.contains("127.0.0.1")
        || receipt.contains("http://")
    {
        return Err("trace leaked fixture URL or metadata".into());
    }
    let report: Value = serde_json::from_str(receipt.trim()).map_err(|e| e.to_string())?;
    if report.get("returnedResult").and_then(Value::as_bool) != Some(true)
        || !report
            .get("attempts")
            .and_then(Value::as_array)
            .is_some_and(|attempts| !attempts.is_empty())
    {
        return Err("trace missing result or timing attempts".into());
    }
    Ok(())
}
