//! QA-only early-confirm boundary. Not present in stable builds.
use super::exact_choice::{PreparationRegistry, RequestOwner, Scope};
use super::{MediaAnalysisPreview, MediaQueueReceipt};
use crate::{window_operation_is_cancelled, LocalState, WindowOperation};
use ring::rand::{SecureRandom, SystemRandom};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::{Duration, Instant, SystemTime};
use tauri::State;

static REGISTRY: OnceLock<Mutex<PreparationRegistry>> = OnceLock::new();
static CLOCK: OnceLock<Instant> = OnceLock::new();

static QA_ACTIVE: AtomicBool = AtomicBool::new(false);

fn activation_allowed(
    qa_build: bool,
    identifier: &str,
    expected_qa_identifier: &str,
    signed_folder: bool,
    flag: Option<&str>,
) -> bool {
    qa_build
        && signed_folder
        && identifier == expected_qa_identifier
        && matches!(
            expected_qa_identifier,
            "lat.cacaplay.cleardownloadmanager.qa" | "lat.cacaplay.cleardownloadmanager.qa.speed"
        )
        && flag == Some("1")
}

pub(crate) fn initialize_qa_exact_choices(
    config: &tauri::Config,
    manager: &crate::components::ComponentManager,
) {
    #[cfg(all(feature = "qa-component-manager", feature = "qa-media-folder-v3"))]
    if activation_allowed(
        true,
        &config.identifier,
        crate::qa_build::APPLICATION_IDENTIFIER,
        manager.has_folder_session(),
        std::env::var("CDM_QA_EARLY_CHOICE").ok().as_deref(),
    ) && crate::qa_build::validate_runtime_configuration(config).is_ok()
        && manager
            .resolve_media_choice_snapshot()
            .is_ok_and(|snapshot| snapshot.deno.is_some())
    {
        QA_ACTIVE.store(true, Ordering::SeqCst);
        println!("CDM_QA_EARLY_CHOICES_ENABLED: verified isolated QA folder generation");
    }
    #[cfg(not(all(feature = "qa-component-manager", feature = "qa-media-folder-v3")))]
    let _ = (config, manager);
}

pub(crate) fn qa_exact_choices_active() -> bool {
    QA_ACTIVE.load(Ordering::SeqCst)
}
fn enabled() -> bool {
    qa_exact_choices_active()
}
fn now() -> u64 {
    CLOCK.get_or_init(Instant::now).elapsed().as_secs()
}
fn registry() -> &'static Mutex<PreparationRegistry> {
    REGISTRY.get_or_init(|| Mutex::new(PreparationRegistry::default()))
}
fn owner_for(
    label: &str,
    operation: &WindowOperation,
    request: u64,
    source: &str,
    anonymous: bool,
) -> Option<RequestOwner> {
    let parsed = crate::parse_public_http_url(source, "Enlace no válido").ok()?;
    let normalized = super::normalize_tiktok_source_url(parsed);
    Some(RequestOwner {
        window: label.to_owned(),
        generation: operation.generation,
        request,
        source_digest: super::exact_choice_durable::source_digest(normalized.as_str()),
        anonymous,
    })
}

pub(crate) struct NativePreparationOwner(RequestOwner);

pub(crate) fn begin_exact_preparation(
    label: &str,
    operation: &Arc<WindowOperation>,
    request: u64,
    source: &str,
    use_brave_cookies: bool,
    cookies_path: Option<&str>,
) -> Option<NativePreparationOwner> {
    if !enabled() || window_operation_is_cancelled(operation) {
        return None;
    }
    let anonymous = !use_brave_cookies && cookies_path.is_none_or(|path| path.trim().is_empty());
    let owner = owner_for(label, operation, request, source, anonymous)?;
    let mut registry = registry().lock().ok()?;
    if window_operation_is_cancelled(operation) || !registry.begin(owner.clone()) {
        return None;
    }
    anonymous.then_some(NativePreparationOwner(owner))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExactChoiceTokenDto {
    token: String,
    output_mode: String,
    height: u32,
    frame_rate: Option<u32>,
}

fn token_hex(token: &[u8; 32]) -> String {
    token.iter().map(|byte| format!("{byte:02x}")).collect()
}
fn parse_token(value: &str) -> Option<[u8; 32]> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

pub(crate) fn issue_exact_preparation_options(
    owner: &NativePreparationOwner,
    operation: &Arc<WindowOperation>,
    preview: &MediaAnalysisPreview,
) -> Vec<ExactChoiceTokenDto> {
    if !enabled() || window_operation_is_cancelled(operation) {
        return vec![];
    }
    let Some(evidence) = preview.exact_evidence.as_ref() else {
        return vec![];
    };
    if evidence.source_digest != owner.0.source_digest {
        return vec![];
    }
    let wall_now = SystemTime::now();
    let age = wall_now
        .duration_since(evidence.captured_at)
        .unwrap_or(Duration::MAX);
    let ttl = Duration::from_secs(120).saturating_sub(age);
    let ttl = evidence
        .expires_at
        .map(|expires| {
            expires
                .duration_since(wall_now)
                .unwrap_or_default()
                .saturating_sub(Duration::from_secs(30))
                .min(ttl)
        })
        .unwrap_or(ttl);
    let monotonic_now = now();
    let expires = monotonic_now.saturating_add(ttl.as_secs());
    if expires <= monotonic_now {
        return vec![];
    }
    let Ok(mut registry) = registry().lock() else {
        return vec![];
    };
    if window_operation_is_cancelled(operation) {
        return vec![];
    }
    let scope = Scope {
        window: owner.0.window.clone(),
        generation: owner.0.generation,
        request: owner.0.request,
        source_digest: evidence.source_digest,
        runtime_digest: evidence.runtime_digest,
        anonymous: true,
        media_id: evidence.media_id.clone(),
    };
    let entropy = SystemRandom::new();
    let mut options = Vec::new();
    for choice in &evidence.choices {
        let mut token = [0u8; 32];
        if entropy.fill(&mut token).is_err() {
            break;
        }
        if let Some(token) = registry.issue(
            &owner.0,
            scope.clone(),
            token,
            choice.clone(),
            monotonic_now,
            expires,
        ) {
            options.push(ExactChoiceTokenDto {
                token: token_hex(&token),
                output_mode: choice.mode.clone(),
                height: choice.height,
                frame_rate: choice.fps,
            });
        }
    }
    options
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn redeem_exact_preparation(
    label: &str,
    operation: &Arc<WindowOperation>,
    request: u64,
    token: &str,
    source: String,
    title: String,
    thumbnail: Option<String>,
    output_mode: String,
    expected_duration_seconds: Option<f64>,
    filename: Option<String>,
    use_brave_cookies: bool,
    cookies_path: Option<String>,
    destination_root: Option<PathBuf>,
    state: State<'_, LocalState>,
) -> Result<MediaQueueReceipt, String> {
    #[cfg(feature = "qa-media-exact-desktop-test")]
    crate::qa_exact_desktop::record_submit_stage(
        &source,
        crate::qa_exact_desktop::SubmitStage::RedeemStarted,
    );
    let invalid =
        || "La opción anticipada ya no es válida; vuelve a analizar el enlace".to_string();
    if !enabled()
        || !state.component_manager.has_folder_session()
        || window_operation_is_cancelled(operation)
        || use_brave_cookies
        || cookies_path
            .as_deref()
            .is_some_and(|path| !path.trim().is_empty())
    {
        return Err(invalid());
    }
    let owner = owner_for(label, operation, request, &source, true).ok_or_else(invalid)?;
    let token = parse_token(token).ok_or_else(invalid)?;
    #[cfg(feature = "qa-media-exact-desktop-test")]
    crate::qa_exact_desktop::record_submit_stage(
        &source,
        crate::qa_exact_desktop::SubmitStage::OwnerAndTokenParsed,
    );
    // Complete verification after destination dialog and before redemption.
    let runtime = state
        .component_manager
        .resolve_media_choice_snapshot()
        .map_err(|error| error.to_string())?;
    if runtime.deno.is_none() {
        return Err(invalid());
    }
    #[cfg(feature = "qa-media-exact-desktop-test")]
    crate::qa_exact_desktop::record_submit_stage(
        &source,
        crate::qa_exact_desktop::SubmitStage::RuntimeVerified,
    );
    let record = match redeem_current(&owner, operation, token, runtime.identity, Some(&source)) {
        Ok(record) => record,
        Err(error) => {
            #[cfg(feature = "qa-media-exact-desktop-test")]
            crate::qa_exact_desktop::record_submit_stage(
                &source,
                crate::qa_exact_desktop::SubmitStage::RegistryRejected,
            );
            return Err(error);
        }
    };
    #[cfg(feature = "qa-media-exact-desktop-test")]
    crate::qa_exact_desktop::record_submit_stage(
        &source,
        crate::qa_exact_desktop::SubmitStage::RegistryRedeemed,
    );
    if record.choice.mode != output_mode {
        return Err(invalid());
    }
    #[cfg(feature = "qa-media-exact-desktop-test")]
    crate::qa_exact_desktop::record_submit_stage(
        &source,
        crate::qa_exact_desktop::SubmitStage::ModeVerified,
    );
    super::queue::queue_verified_exact_download(
        source,
        title,
        thumbnail,
        expected_duration_seconds,
        filename,
        destination_root,
        record,
        state,
    )
}

fn redeem_current(
    owner: &RequestOwner,
    operation: &Arc<WindowOperation>,
    token: [u8; 32],
    runtime_identity: [u8; 32],
    _qa_source: Option<&str>,
) -> Result<super::exact_choice::DurableChoice, String> {
    let invalid =
        || "La opción anticipada ya no es válida; vuelve a analizar el enlace".to_string();
    let mut registry = registry().lock().map_err(|_| invalid())?;
    if !enabled() || window_operation_is_cancelled(operation) {
        return Err(invalid());
    }
    let clock = now();
    #[cfg(feature = "qa-media-exact-desktop-test")]
    let category = registry.rejection_stage(owner, &token, runtime_identity, clock);
    let result = registry.redeem(owner, token, runtime_identity, clock);
    #[cfg(feature = "qa-media-exact-desktop-test")]
    if result.is_none() {
        if let Some(source) = _qa_source {
            crate::qa_exact_desktop::record_submit_stage(source, category);
        }
    }
    result.ok_or_else(invalid)
}

#[cfg(all(test, windows, feature = "qa-media-folder-v3"))]
pub(super) fn qa_fixture_issue_and_redeem(
    source: &str,
    preview: &MediaAnalysisPreview,
    runtime_identity: [u8; 32],
) -> super::exact_choice::DurableChoice {
    let operations: crate::WindowOperationRegistry =
        Arc::new(Mutex::new(std::collections::HashMap::new()));
    let label = "qa-fixture-preparation";
    let operation = crate::begin_window_operation(&operations, label);
    let old = begin_exact_preparation(label, &operation, 1, source, false, None)
        .expect("actual QA request activation");
    let previous = issue_exact_preparation_options(&old, &operation, preview)
        .into_iter()
        .find(|option| {
            option.output_mode == "video_mp4"
                && option.height == 720
                && option.frame_rate == Some(30)
        })
        .expect("actual QA option token");
    let old_token = parse_token(&previous.token).unwrap();
    let owner = begin_exact_preparation(label, &operation, 2, source, false, None)
        .expect("new QA request must invalidate prior token");
    assert!(redeem_current(&old.0, &operation, old_token, runtime_identity, None).is_err());
    let option = issue_exact_preparation_options(&owner, &operation, preview)
        .into_iter()
        .find(|option| {
            option.output_mode == "video_mp4"
                && option.height == 720
                && option.frame_rate == Some(30)
        })
        .expect("fresh QA option");
    let token = parse_token(&option.token).unwrap();
    assert_ne!(token, old_token);
    let record = redeem_current(&owner.0, &operation, token, runtime_identity, None).unwrap();
    assert!(redeem_current(&owner.0, &operation, token, runtime_identity, None).is_err());
    record
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opaque_token_roundtrip_rejects_malformed_or_unicode() {
        let token = [123u8; 32];
        assert_eq!(parse_token(&token_hex(&token)), Some(token));
        assert!(parse_token("not-a-token").is_none());
        assert!(parse_token(&"é".repeat(32)).is_none());
        assert!(parse_token(&"z".repeat(64)).is_none());
    }
    #[test]
    fn isolated_qa_identity_not_test_edition_or_production_controls_activation() {
        let qa = "lat.cacaplay.cleardownloadmanager.qa";
        let speed = "lat.cacaplay.cleardownloadmanager.qa.speed";
        let test = "lat.cacaplay.cacatools.downloadmanager.test";
        let prod = "lat.cacaplay.cacatools.downloadmanager";
        assert!(activation_allowed(true, qa, qa, true, Some("1")));
        assert!(activation_allowed(true, speed, speed, true, Some("1")));
        for identifier in [test, prod, speed] {
            assert!(!activation_allowed(true, identifier, qa, true, Some("1")));
        }
        assert!(!activation_allowed(false, qa, qa, true, Some("1")));
        assert!(!activation_allowed(true, qa, qa, false, Some("1")));
        assert!(!activation_allowed(true, qa, qa, true, None));
        assert!(!activation_allowed(true, qa, qa, true, Some("true")));
        assert!(!activation_allowed(true, prod, prod, true, Some("1")));
    }
}
