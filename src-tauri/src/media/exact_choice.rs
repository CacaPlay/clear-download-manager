//! Exact early-choice contract (no IPC/UI exposure until worker integration).
#[cfg(any(test, feature = "qa-media-performance"))]
use std::collections::HashMap;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ExactVideo {
    pub(super) video_id: String,
    pub(super) audio_id: Option<String>,
    pub(super) height: u32,
    pub(super) fps: Option<u32>,
    pub(super) mode: String,
    pub(super) profile: String,
}
impl ExactVideo {
    pub(super) fn selector(&self) -> Option<String> {
        fn valid_id(id: &str) -> bool {
            !id.is_empty() && id.len() <= 16 && id.bytes().all(|b| b.is_ascii_digit())
        }
        if !valid_id(&self.video_id)
            || self
                .audio_id
                .as_ref()
                .is_some_and(|id| !valid_id(id) || id == &self.video_id)
            || !(1..=16_384).contains(&self.height)
            || !matches!(self.mode.as_str(), "video_mp4" | "video_webm" | "video_mkv")
        {
            return None;
        }
        let fps = match self.fps {
            None => "",
            Some(30) => "[fps>=29][fps<=31]",
            Some(60) => "[fps>=59][fps<=61]",
            _ => return None,
        };
        let base = if self.audio_id.is_some() { "bv" } else { "b" };
        let (video_ext, audio_ext) = match self.mode.as_str() {
            "video_mp4" => ("[ext=mp4]", "[ext=m4a]"),
            "video_webm" => ("[ext=webm]", "[ext=webm]"),
            "video_mkv" => ("", ""),
            _ => return None,
        };
        let selector = format!(
            "{base}[format_id='{}']{video_ext}[height={}]{fps}",
            self.video_id, self.height
        );
        Some(match &self.audio_id {
            Some(audio) => format!("{selector}+ba[format_id='{audio}']{audio_ext}"),
            None => selector,
        })
    }
}
/// Validated track observation from exactly one extraction artifact. The
/// caller must derive these fields from native extractor JSON, not IPC.
#[cfg(any(test, feature = "qa-media-performance"))]
pub(super) struct Track {
    pub(super) id: String,
    pub(super) public_http: bool,
    pub(super) drm: bool,
    pub(super) extension: String,
    pub(super) video: bool,
    pub(super) audio: bool,
    pub(super) height: Option<u32>,
    pub(super) fps: Option<u32>,
}
#[cfg(any(test, feature = "qa-media-performance"))]
pub(super) fn choices_from_artifact(profile: &str, tracks: &[Track]) -> Vec<ExactVideo> {
    // Keep ambiguous IDs out even when the conflicting row is private/DRM.
    // Never combine tracks supplied by callers from different artifacts.
    let mut counts = HashMap::<&str, usize>::new();
    for track in tracks {
        *counts.entry(&track.id).or_default() += 1;
    }
    let eligible = |track: &&Track| {
        track.public_http
            && !track.drm
            && counts.get(track.id.as_str()) == Some(&1)
            && matches!(track.extension.as_str(), "mp4" | "webm" | "m4a" | "mkv")
            && !track.id.is_empty()
            && track.id.len() <= 16
            && track.id.bytes().all(|byte| byte.is_ascii_digit())
    };
    let mut result = Vec::new();
    let candidates = tracks.iter().filter(eligible).collect::<Vec<_>>();
    for video in candidates.iter().copied().filter(|track| track.video) {
        let Some(height) = video.height else { continue };
        for (mode, video_extension, audio_extension) in [
            ("video_mp4", Some("mp4"), Some("m4a")),
            ("video_webm", Some("webm"), Some("webm")),
            ("video_mkv", None, None),
        ] {
            if video_extension.is_some_and(|expected| video.extension != expected) {
                continue;
            }
            let audio_id = if video.audio {
                None
            } else {
                let Some(audio) = candidates.iter().copied().find(|track| {
                    !track.video
                        && track.audio
                        && !track.extension.is_empty()
                        && audio_extension.is_none_or(|expected| track.extension == expected)
                }) else {
                    continue;
                };
                Some(audio.id.clone())
            };
            let choice = ExactVideo {
                video_id: video.id.clone(),
                audio_id,
                height,
                fps: video.fps,
                mode: mode.to_string(),
                profile: profile.to_string(),
            };
            if choice.selector().is_some() {
                result.push(choice);
                if result.len() >= 192 {
                    return result;
                }
            }
        }
    }
    result
}
// One native proof can be consumed exactly once, and only in its originating
// request context. Caller must supply cryptographic randomness and reverify the
// signed runtime before redemption. This module deliberately has no IPC entry.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg(any(test, feature = "qa-media-performance"))]
pub(super) struct Scope {
    pub(super) window: String,
    pub(super) generation: u64,
    pub(super) request: u64,
    pub(super) source_digest: [u8; 32],
    // Only Anonymous is eligible; authenticated workflows stay final-only.
    pub(super) anonymous: bool,
    pub(super) runtime_digest: [u8; 32],
    pub(super) media_id: String,
}

#[cfg(any(test, feature = "qa-media-performance"))]
pub(super) type Token = [u8; 32];

#[cfg(any(test, feature = "qa-media-performance"))]
struct Proof {
    scope: Scope,
    choice: ExactVideo,
    expires: u64,
}

#[cfg(any(test, feature = "qa-media-performance"))]
const MAX_PENDING_PROOFS: usize = 512;
#[cfg(any(test, feature = "qa-media-performance"))]
const MAX_PROOF_TTL_SECONDS: u64 = 120;

#[derive(Default)]
#[cfg(any(test, feature = "qa-media-performance"))]
pub(super) struct ChoiceProofs {
    pending: HashMap<Token, Proof>,
    current: HashMap<String, (Scope, bool)>,
}
#[cfg(any(test, feature = "qa-media-performance"))]
impl ChoiceProofs {
    // Activation and redemption share a lock, preserving ordering even when
    // late enrichment and confirmation arrive concurrently.
    pub(super) fn activate(&mut self, scope: Scope) -> bool {
        if !scope.anonymous
            || scope.window.is_empty()
            || scope.generation == 0
            || scope.request == 0
        {
            return false;
        }
        if let Some((current, closed)) = self.current.get(&scope.window) {
            if current == &scope {
                return !closed;
            }
            if scope.generation < current.generation
                || (scope.generation == current.generation && scope.request <= current.request)
            {
                return false;
            }
        } else if self.current.len() >= 64 {
            return false;
        }
        self.pending
            .retain(|_, proof| proof.scope.window != scope.window);
        self.current.insert(scope.window.clone(), (scope, false));
        true
    }
    fn is_current(&self, scope: &Scope) -> bool {
        self.current
            .get(&scope.window)
            .is_some_and(|(current, closed)| current == scope && !closed)
    }
    // now/expires are monotonic seconds; expiration supplied by caller must
    // already account for the provider URL safety margin.
    pub(super) fn issue(
        &mut self,
        token: Token,
        scope: Scope,
        choice: ExactVideo,
        now: u64,
        expires: u64,
    ) -> Option<Token> {
        self.pending.retain(|_, proof| proof.expires > now);
        let expires = expires.min(now.saturating_add(MAX_PROOF_TTL_SECONDS));
        if !self.is_current(&scope)
            || !scope.anonymous
            || token == [0; 32]
            || expires <= now
            || choice.selector().is_none()
            || scope.window.is_empty()
        {
            return None;
        }
        if let Some((existing, proof)) = self
            .pending
            .iter_mut()
            .find(|(_, proof)| proof.scope == scope && proof.choice == choice)
        {
            // Repeated delivery must not extend the original authorization.
            proof.expires = proof.expires.min(expires);
            return Some(*existing);
        }
        if self.pending.len() >= MAX_PENDING_PROOFS || self.pending.contains_key(&token) {
            return None;
        }
        self.pending.insert(
            token,
            Proof {
                scope,
                choice,
                expires,
            },
        );
        Some(token)
    }
    pub(super) fn redeem(&mut self, token: Token, scope: &Scope, now: u64) -> Option<ExactVideo> {
        self.pending.retain(|_, proof| proof.expires > now);
        if !self.is_current(scope)
            || !self
                .pending
                .get(&token)
                .is_some_and(|proof| &proof.scope == scope)
        {
            return None;
        }
        let choice = self.pending.remove(&token).map(|proof| proof.choice)?;
        self.invalidate(&scope.window, scope.generation);
        Some(choice)
    }
    pub(super) fn invalidate(&mut self, window: &str, generation: u64) {
        self.pending.retain(|_, proof| {
            proof.scope.window != window || proof.scope.generation != generation
        });
        if let Some((scope, closed)) = self.current.get_mut(window) {
            if scope.generation == generation {
                *closed = true;
            }
        }
    }
}
#[cfg(any(test, feature = "qa-media-performance"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RequestOwner {
    pub(super) window: String,
    pub(super) generation: u64,
    pub(super) request: u64,
    pub(super) source_digest: [u8; 32],
    pub(super) anonymous: bool,
}

#[cfg(any(test, feature = "qa-media-performance"))]
#[derive(Default)]
pub(super) struct PreparationRegistry {
    requests: HashMap<String, RequestOwner>,
    proofs: ChoiceProofs,
}
#[cfg(any(test, feature = "qa-media-performance"))]
impl PreparationRegistry {
    pub(super) fn begin(&mut self, owner: RequestOwner) -> bool {
        if owner.window.is_empty() || owner.generation == 0 || owner.request == 0 {
            return false;
        }
        if let Some(previous) = self.requests.get(&owner.window) {
            if owner.generation < previous.generation
                || (owner.generation == previous.generation && owner.request <= previous.request)
            {
                return false;
            }
            self.proofs
                .invalidate(&previous.window, previous.generation);
        } else if self.requests.len() >= 64 {
            return false;
        }
        self.requests.insert(owner.window.clone(), owner);
        true
    }
    fn current(&self, owner: &RequestOwner) -> bool {
        self.requests.get(&owner.window) == Some(owner) && owner.anonymous
    }
    pub(super) fn issue(
        &mut self,
        owner: &RequestOwner,
        scope: Scope,
        token: Token,
        choice: ExactVideo,
        now: u64,
        expires: u64,
    ) -> Option<Token> {
        if !self.current(owner)
            || scope.window != owner.window
            || scope.generation != owner.generation
            || scope.request != owner.request
            || scope.source_digest != owner.source_digest
            || !scope.anonymous
            || !self.proofs.activate(scope.clone())
        {
            return None;
        }
        self.proofs.issue(token, scope, choice, now, expires)
    }
    #[cfg(feature = "qa-media-exact-desktop-test")]
    pub(super) fn rejection_stage(
        &self,
        owner: &RequestOwner,
        token: &Token,
        runtime_digest: [u8; 32],
        now: u64,
    ) -> crate::qa_exact_desktop::SubmitStage {
        use crate::qa_exact_desktop::SubmitStage::*;
        let Some(current) = self.requests.get(&owner.window) else {
            return RegistryOwnerMissing;
        };
        if current.generation != owner.generation {
            return RegistryGenerationMismatch;
        }
        if current.request != owner.request {
            return RegistryRequestMismatch;
        }
        if current.source_digest != owner.source_digest {
            return RegistrySourceMismatch;
        }
        if !current.anonymous || !owner.anonymous {
            return RegistryAnonymousMismatch;
        }
        let Some(proof) = self.proofs.pending.get(token) else {
            return RegistryTokenMissing;
        };
        let scope = &proof.scope;
        if scope.window != owner.window
            || scope.generation != owner.generation
            || scope.request != owner.request
            || scope.source_digest != owner.source_digest
            || !scope.anonymous
        {
            return RegistryScopeMismatch;
        }
        if scope.runtime_digest != runtime_digest {
            return RegistryRuntimeMismatch;
        }
        if proof.expires <= now || !self.proofs.is_current(scope) {
            return RegistryExpiredOrClosed;
        }
        RegistryOtherFailure
    }
    pub(super) fn redeem(
        &mut self,
        owner: &RequestOwner,
        token: Token,
        runtime_digest: [u8; 32],
        now: u64,
    ) -> Option<DurableChoice> {
        if !self.current(owner) {
            return None;
        }
        let scope = self.proofs.pending.get(&token)?.scope.clone();
        if scope.window != owner.window
            || scope.generation != owner.generation
            || scope.request != owner.request
            || scope.source_digest != owner.source_digest
            || scope.runtime_digest != runtime_digest
            || !scope.anonymous
        {
            return None;
        }
        let choice = self.proofs.redeem(token, &scope, now)?;
        Some(DurableChoice {
            version: 1,
            source_digest: scope.source_digest,
            runtime_digest: scope.runtime_digest,
            media_id: scope.media_id,
            choice,
        })
    }
}
/// Durable job provenance contains no stream URL, headers, cookies, token,
/// window identifier or expiry. The queue redeems a live proof before
/// constructing this record. Resume must revalidate the signed runtime and
/// normalized source, then use only this exact profile and selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DurableChoice {
    pub(super) version: u8,
    pub(super) source_digest: [u8; 32],
    pub(super) runtime_digest: [u8; 32],
    pub(super) media_id: String,
    pub(super) choice: ExactVideo,
}
impl DurableChoice {
    pub(super) fn match_filter(&self) -> Option<String> {
        if self.media_id.is_empty()
            || self.media_id.len() > 128
            || !self
                .media_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return None;
        }
        Some(format!("id='{}'", self.media_id))
    }
    pub(super) fn validated_attempt(
        &self,
        source_digest: [u8; 32],
        runtime_digest: [u8; 32],
        allowed_profiles: &[&str],
        anonymous: bool,
        mode: &str,
        selector: &str,
    ) -> Option<(String, String)> {
        if self.version != 1
            || self.match_filter().is_none()
            || !anonymous
            || self.source_digest != source_digest
            || self.runtime_digest != runtime_digest
            || self.choice.mode != mode
            || !allowed_profiles.contains(&self.choice.profile.as_str())
            || self.choice.selector().as_deref() != Some(selector)
        {
            return None;
        }
        Some((self.choice.profile.clone(), selector.to_string()))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn choice() -> ExactVideo {
        ExactVideo {
            video_id: "136".into(),
            audio_id: Some("140".into()),
            height: 720,
            fps: Some(30),
            mode: "video_mp4".into(),
            profile: "youtube:player_client=web".into(),
        }
    }
    #[test]
    fn pair_pins_ids_height_rate_and_never_has_alternatives() {
        assert_eq!(
            choice().selector().as_deref(),
            Some("bv[format_id='136'][ext=mp4][height=720][fps>=29][fps<=31]+ba[format_id='140'][ext=m4a]")
        );
    }
    #[test]
    fn muxed_stream_pins_only_that_id_and_height() {
        let mut value = choice();
        value.audio_id = None;
        value.fps = None;
        assert_eq!(
            value.selector().as_deref(),
            Some("b[format_id='136'][ext=mp4][height=720]")
        );
    }
    #[test]
    fn no_selector_injection_or_unvalidated_modes() {
        for invalid in ["best", "136/137", "136] / best", "136+140", "", "-1"] {
            let mut value = choice();
            value.video_id = invalid.into();
            assert!(value.selector().is_none());
        }
        let mut value = choice();
        value.audio_id = Some("best".into());
        assert!(value.selector().is_none());
        let mut value = choice();
        value.mode = "audio_mp3".into();
        assert!(value.selector().is_none());
        let mut value = choice();
        value.height = 0;
        assert!(value.selector().is_none());
        let mut value = choice();
        value.fps = Some(24);
        assert!(value.selector().is_none());
    }
    fn scope() -> Scope {
        Scope {
            window: "prepare-1".into(),
            generation: 5,
            request: 12,
            source_digest: [7; 32],
            anonymous: true,
            runtime_digest: [8; 32],
            media_id: "fixture-123".into(),
        }
    }
    fn active_proofs() -> ChoiceProofs {
        let mut registry = ChoiceProofs::default();
        assert!(registry.activate(scope()));
        registry
    }
    #[test]
    fn stable_identity_survives_enrichment_and_cannot_be_redeemed_twice() {
        let mut registry = active_proofs();
        let ctx = scope();
        let first = registry
            .issue([1; 32], ctx.clone(), choice(), 10, 100)
            .unwrap();
        let mut richer = choice();
        richer.height = 1080;
        let later = registry
            .issue([2; 32], ctx.clone(), richer, 11, 100)
            .unwrap();
        assert_ne!(first, later);
        assert_eq!(
            registry.issue([3; 32], ctx.clone(), choice(), 12, 100),
            Some(first)
        );
        assert_eq!(registry.redeem(first, &ctx, 20), Some(choice()));
        assert!(registry.redeem(first, &ctx, 20).is_none());
    }
    #[test]
    fn proof_scope_rejects_other_window_generation_request_source_and_runtime() {
        let mut registry = active_proofs();
        let ctx = scope();
        let token = registry
            .issue([1; 32], ctx.clone(), choice(), 10, 100)
            .unwrap();
        for other in [
            Scope {
                window: "other".into(),
                ..ctx.clone()
            },
            Scope {
                generation: 6,
                ..ctx.clone()
            },
            Scope {
                request: 13,
                ..ctx.clone()
            },
            Scope {
                source_digest: [9; 32],
                ..ctx.clone()
            },
            Scope {
                runtime_digest: [9; 32],
                ..ctx.clone()
            },
            Scope {
                anonymous: false,
                ..ctx.clone()
            },
        ] {
            assert!(registry.redeem(token, &other, 20).is_none());
        }
        assert_eq!(registry.redeem(token, &ctx, 20), Some(choice()));
    }
    #[test]
    fn expiration_and_invalidation_fail_closed() {
        let mut registry = active_proofs();
        let ctx = scope();
        assert!(registry
            .issue([0; 32], ctx.clone(), choice(), 10, 100)
            .is_none());
        assert!(registry
            .issue([1; 32], ctx.clone(), choice(), 10, 10)
            .is_none());
        let token = registry
            .issue([1; 32], ctx.clone(), choice(), 10, 12)
            .unwrap();
        assert!(registry.redeem(token, &ctx, 12).is_none());
        let token = registry
            .issue([2; 32], ctx.clone(), choice(), 10, 100)
            .unwrap();
        registry.invalidate(&ctx.window, ctx.generation);
        assert!(registry.redeem(token, &ctx, 11).is_none());
    }
    #[test]
    fn token_collision_does_not_replace_existing_proof() {
        let mut registry = active_proofs();
        let ctx = scope();
        let token = registry
            .issue([1; 32], ctx.clone(), choice(), 10, 100)
            .unwrap();
        let mut richer = choice();
        richer.height = 1080;
        assert!(registry
            .issue(token, ctx.clone(), richer, 11, 100)
            .is_none());
        assert_eq!(registry.redeem(token, &ctx, 11), Some(choice()));
    }
    fn track(id: &str, ext: &str, video: bool, audio: bool) -> Track {
        Track {
            id: id.into(),
            public_http: true,
            drm: false,
            extension: ext.into(),
            video,
            audio,
            height: video.then_some(720),
            fps: video.then_some(30),
        }
    }
    #[test]
    fn only_pairs_proven_within_one_artifact_have_exact_choices() {
        let video = track("136", "mp4", true, false);
        let audio = track("140", "m4a", false, true);
        assert!(choices_from_artifact("profile-a", &[video]).is_empty());
        assert!(choices_from_artifact("profile-b", &[audio]).is_empty());
        let pairs = choices_from_artifact(
            "profile-a",
            &[
                track("136", "mp4", true, false),
                track("140", "m4a", false, true),
            ],
        );
        assert!(pairs.iter().any(|c| c.video_id == "136"
            && c.audio_id.as_deref() == Some("140")
            && c.mode == "video_mp4"
            && c.profile == "profile-a"));
        assert!(!pairs.iter().any(|c| c.mode == "video_webm"));
    }
    #[test]
    fn private_drm_duplicate_or_unknown_streams_do_not_issue_choices() {
        let mut private = track("136", "mp4", true, false);
        private.public_http = false;
        let mut drm = track("137", "mp4", true, true);
        drm.drm = true;
        let unknown = track("138", "mp4", false, false);
        let tracks = [private, drm, unknown, track("140", "m4a", false, true)];
        assert!(choices_from_artifact("", &tracks).is_empty());
        let dup = [
            track("18", "mp4", true, true),
            track("18", "mp4", true, true),
        ];
        assert!(choices_from_artifact("", &dup).is_empty());
    }
    #[test]
    fn same_format_id_from_other_profile_is_not_same_provenance() {
        let a = choices_from_artifact("a", &[track("18", "mp4", true, true)]);
        let b = choices_from_artifact("b", &[track("18", "mp4", true, true)]);
        assert!(!a.is_empty() && !b.is_empty());
        assert_ne!(a[0], b[0]);
    }
    #[test]
    fn authenticated_scope_never_issues_provisional_proofs() {
        let mut registry = active_proofs();
        let authenticated = Scope {
            anonymous: false,
            ..scope()
        };
        assert!(registry
            .issue([1; 32], authenticated, choice(), 10, 100)
            .is_none());
    }
    #[test]
    fn ttl_cap_and_duplicate_delivery_do_not_extend_original_expiry() {
        let mut registry = active_proofs();
        let context = scope();
        let token = registry
            .issue([1; 32], context.clone(), choice(), 10, u64::MAX)
            .unwrap();
        assert_eq!(
            registry.issue([2; 32], context.clone(), choice(), 11, u64::MAX),
            Some(token)
        );
        assert!(registry.redeem(token, &context, 130).is_none());
    }
    #[test]
    fn durable_job_restarts_with_only_exact_profile_and_selector() {
        let context = scope();
        let record = DurableChoice {
            version: 1,
            source_digest: context.source_digest,
            runtime_digest: context.runtime_digest,
            media_id: context.media_id.clone(),
            choice: choice(),
        };
        let selector = record.choice.selector().unwrap();
        assert_eq!(
            record.validated_attempt(
                context.source_digest,
                context.runtime_digest,
                &["", "youtube:player_client=web"],
                true,
                &record.choice.mode,
                &selector
            ),
            Some((record.choice.profile.clone(), selector.clone()))
        );
        assert!(record
            .validated_attempt(
                context.source_digest,
                context.runtime_digest,
                &[""],
                true,
                &record.choice.mode,
                &selector
            )
            .is_none());
        assert!(record
            .validated_attempt(
                context.source_digest,
                context.runtime_digest,
                &["youtube:player_client=web"],
                true,
                &record.choice.mode,
                "best"
            )
            .is_none());
        assert!(record
            .validated_attempt(
                context.source_digest,
                [9; 32],
                &["youtube:player_client=web"],
                true,
                &record.choice.mode,
                &selector
            )
            .is_none());
        assert!(record
            .validated_attempt(
                [9; 32],
                context.runtime_digest,
                &["youtube:player_client=web"],
                true,
                &record.choice.mode,
                &selector
            )
            .is_none());
        assert!(record
            .validated_attempt(
                context.source_digest,
                context.runtime_digest,
                &["youtube:player_client=web"],
                false,
                &record.choice.mode,
                &selector
            )
            .is_none());
        assert!(record
            .validated_attempt(
                context.source_digest,
                context.runtime_digest,
                &["youtube:player_client=web"],
                true,
                "video_webm",
                &selector
            )
            .is_none());
    }
    #[test]
    fn two_different_options_cannot_both_confirm_same_preparation() {
        use std::sync::{Arc, Mutex};
        let ctx = scope();
        let mut proofs = active_proofs();
        let first = proofs
            .issue([1; 32], ctx.clone(), choice(), 10, 100)
            .unwrap();
        let mut second_choice = choice();
        second_choice.height = 1080;
        let second = proofs
            .issue([2; 32], ctx.clone(), second_choice, 10, 100)
            .unwrap();
        let shared = Arc::new(Mutex::new(proofs));
        let handles = [first, second]
            .into_iter()
            .map(|token| {
                let registry = shared.clone();
                let scope = ctx.clone();
                std::thread::spawn(move || {
                    registry.lock().unwrap().redeem(token, &scope, 20).is_some()
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .filter(|v| *v)
                .count(),
            1
        );
    }
    #[test]
    fn stale_enrichment_cannot_reopen_confirmed_cancelled_or_superseded_request() {
        let mut registry = active_proofs();
        let previous = scope();
        let next = Scope {
            request: previous.request + 1,
            ..previous.clone()
        };
        let first = registry
            .issue([1; 32], previous.clone(), choice(), 10, 100)
            .unwrap();
        assert!(registry.activate(next.clone()));
        assert!(!registry.activate(previous.clone()));
        assert!(registry.redeem(first, &previous, 11).is_none());
        assert!(registry
            .issue([2; 32], previous, choice(), 11, 100)
            .is_none());
        let token = registry
            .issue([3; 32], next.clone(), choice(), 11, 100)
            .unwrap();
        assert!(registry.redeem(token, &next, 12).is_some());
        assert!(!registry.activate(next.clone()));
        assert!(registry
            .issue([4; 32], next.clone(), choice(), 13, 100)
            .is_none());
        let new_window = Scope {
            generation: next.generation + 1,
            request: 1,
            ..next
        };
        assert!(registry.activate(new_window.clone()));
        registry.invalidate(&new_window.window, new_window.generation);
        assert!(!registry.activate(new_window));
    }
    #[test]
    fn durable_content_identity_filter_rejects_arbitrary_expressions() {
        let ctx = scope();
        let mut record = DurableChoice {
            version: 1,
            source_digest: ctx.source_digest,
            runtime_digest: ctx.runtime_digest,
            media_id: ctx.media_id,
            choice: choice(),
        };
        assert_eq!(record.match_filter().as_deref(), Some("id='fixture-123'"));
        for invalid in ["", "other | id=anything", "'foo'", "foo&bar", "foo bar"] {
            record.media_id = invalid.into();
            assert!(record.match_filter().is_none());
        }
    }
    #[test]
    fn newer_request_invalidates_previous_before_new_metadata_exists() {
        let ctx = scope();
        let owner = RequestOwner {
            window: ctx.window.clone(),
            generation: ctx.generation,
            request: ctx.request,
            source_digest: ctx.source_digest,
            anonymous: true,
        };
        let mut preparations = PreparationRegistry::default();
        assert!(preparations.begin(owner.clone()));
        let token = preparations
            .issue(&owner, ctx.clone(), [1; 32], choice(), 10, 100)
            .unwrap();
        let next = RequestOwner {
            request: owner.request + 1,
            ..owner.clone()
        };
        assert!(preparations.begin(next));
        assert!(preparations
            .redeem(&owner, token, ctx.runtime_digest, 11)
            .is_none());
        assert!(preparations
            .issue(&owner, ctx, [2; 32], choice(), 11, 100)
            .is_none());
    }
    #[test]
    fn previous_document_duplicate_and_wrong_token_preserve_current_generation_proof() {
        let former_scope = scope();
        let former = RequestOwner {
            window: former_scope.window.clone(),
            generation: former_scope.generation,
            request: 1,
            source_digest: former_scope.source_digest,
            anonymous: true,
        };
        let former_scope = Scope {
            request: former.request,
            ..former_scope
        };
        let mut registry = PreparationRegistry::default();
        assert!(registry.begin(former.clone()));
        let old_token = registry
            .issue(&former, former_scope.clone(), [1; 32], choice(), 10, 100)
            .unwrap();
        let current = RequestOwner {
            generation: former.generation + 1,
            source_digest: [42; 32],
            ..former.clone()
        };
        let current_scope = Scope {
            generation: current.generation,
            source_digest: current.source_digest,
            ..former_scope.clone()
        };
        assert!(registry.begin(current.clone()));
        let token = registry
            .issue(&current, current_scope.clone(), [2; 32], choice(), 11, 100)
            .unwrap();
        // A late old-page request may have a larger JS request counter, but
        // its native generation is older and cannot invalidate the new proof.
        let old_duplicate = RequestOwner {
            request: former.request + 1,
            ..former.clone()
        };
        assert!(!registry.begin(old_duplicate));
        assert!(registry
            .issue(&former, former_scope, [3; 32], choice(), 12, 100)
            .is_none());
        assert!(registry
            .redeem(&current, old_token, current_scope.runtime_digest, 12)
            .is_none());
        assert!(registry
            .redeem(&former, token, current_scope.runtime_digest, 12)
            .is_none());
        assert!(registry
            .redeem(&current, token, current_scope.runtime_digest, 12)
            .is_some());
    }

    #[test]
    fn redemption_derives_durable_identity_from_native_scope_not_caller() {
        let ctx = scope();
        let owner = RequestOwner {
            window: ctx.window.clone(),
            generation: ctx.generation,
            request: ctx.request,
            source_digest: ctx.source_digest,
            anonymous: true,
        };
        let mut preparations = PreparationRegistry::default();
        assert!(preparations.begin(owner.clone()));
        let token = preparations
            .issue(&owner, ctx.clone(), [1; 32], choice(), 10, 100)
            .unwrap();
        assert!(preparations.redeem(&owner, token, [9; 32], 11).is_none());
        let record = preparations
            .redeem(&owner, token, ctx.runtime_digest, 11)
            .unwrap();
        assert_eq!(record.media_id, ctx.media_id);
        assert_eq!(record.choice, choice());
        assert!(preparations
            .redeem(&owner, token, ctx.runtime_digest, 11)
            .is_none());
    }
}
