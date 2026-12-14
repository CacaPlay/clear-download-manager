use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AnalysisProvider {
    Generic,
    TikTok,
    Pinterest,
}

impl AnalysisProvider {
    pub(super) fn stops_on_error(self, error: &str) -> bool {
        if self == Self::Generic {
            return false;
        }
        // Do not try a different client or route after the source explicitly
        // indicates private/protected media, a challenge, or a rate limit.
        let lower = error.to_ascii_lowercase();
        [
            "http error 401",
            "http error 403",
            "http error 429",
            "drm protected",
            "drm-protected",
            "login required",
            "log in to",
            "sign in to",
            "authentication required",
            "private video",
            "video is private",
            "private pin",
            "pin is private",
            "not available in your country",
            "unavailable in your country",
            "not available in your region",
            "captcha",
            "verify you are human",
            "challenge required",
            "too many requests",
            "rate limit",
        ]
        .iter()
        .any(|reason| lower.contains(reason))
    }
}

pub(super) struct AnalysisPolicy {
    started: Instant,
    first_usable: Option<Instant>,
    likely_playlist: bool,
    provider: AnalysisProvider,
}

impl AnalysisPolicy {
    pub(super) fn new(likely_playlist: bool, provider: AnalysisProvider) -> Self {
        Self {
            started: Instant::now(),
            first_usable: None,
            likely_playlist,
            provider,
        }
    }

    pub(super) fn mark_usable(&mut self, now: Instant) {
        self.first_usable.get_or_insert(now);
    }

    pub(super) fn profile_budget(&self, now: Instant, index: usize) -> Option<Duration> {
        let attempt = match self.provider {
            AnalysisProvider::TikTok if index == 0 => 14,
            AnalysisProvider::TikTok => 9,
            AnalysisProvider::Pinterest => 15,
            AnalysisProvider::Generic if self.likely_playlist => 45,
            AnalysisProvider::Generic => 28,
        };
        self.budget(now, attempt)
    }

    pub(super) fn embed_budget(&self, now: Instant) -> Option<Duration> {
        if self.provider == AnalysisProvider::TikTok {
            self.budget(now, 10)
        } else {
            None
        }
    }

    pub(super) fn socket_timeout(&self) -> &'static str {
        match self.provider {
            AnalysisProvider::TikTok | AnalysisProvider::Pinterest => "8",
            AnalysisProvider::Generic => "10",
        }
    }

    fn budget(&self, now: Instant, attempt: u64) -> Option<Duration> {
        let total = match self.provider {
            AnalysisProvider::TikTok => 42,
            AnalysisProvider::Pinterest => 15,
            AnalysisProvider::Generic if self.likely_playlist => 65,
            AnalysisProvider::Generic => 50,
        };
        let remaining =
            Duration::from_secs(total).saturating_sub(now.saturating_duration_since(self.started));
        // Once results are usable, bound optional format discovery separately
        // from the longer budget for recovery from primary failures.
        let optional = self.first_usable.map_or(remaining, |at| {
            Duration::from_secs(4).saturating_sub(now.saturating_duration_since(at))
        });
        let budget = Duration::from_secs(attempt).min(remaining).min(optional);
        (!budget.is_zero()).then_some(budget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_tiktok_profiles_leave_one_short_embed_attempt_inside_the_same_deadline() {
        let policy = AnalysisPolicy::new(false, AnalysisProvider::TikTok);
        let t = policy.started;
        assert_eq!(policy.profile_budget(t, 0), Some(Duration::from_secs(14)));
        assert_eq!(
            policy.profile_budget(t + Duration::from_secs(14), 1),
            Some(Duration::from_secs(9))
        );
        assert_eq!(
            policy.profile_budget(t + Duration::from_secs(23), 2),
            Some(Duration::from_secs(9))
        );
        assert_eq!(
            policy.embed_budget(t + Duration::from_secs(32)),
            Some(Duration::from_secs(10))
        );
        assert_eq!(
            policy.embed_budget(t + Duration::from_secs(41)),
            Some(Duration::from_secs(1))
        );
        assert_eq!(policy.embed_budget(t + Duration::from_secs(42)), None);
    }

    #[test]
    fn successful_tiktok_results_keep_four_seconds_for_optional_quality() {
        let mut policy = AnalysisPolicy::new(false, AnalysisProvider::TikTok);
        let t = policy.started;
        policy.mark_usable(t + Duration::from_secs(9));
        assert_eq!(
            policy.profile_budget(t + Duration::from_secs(12), 1),
            Some(Duration::from_secs(1))
        );
        assert_eq!(policy.profile_budget(t + Duration::from_secs(13), 2), None);
    }

    #[test]
    fn pinterest_limits_a_stalled_pin_without_shrinking_a_generic_playlist() {
        let pinterest = AnalysisPolicy::new(true, AnalysisProvider::Pinterest);
        assert_eq!(
            pinterest.profile_budget(pinterest.started, 0),
            Some(Duration::from_secs(15))
        );
        assert_eq!(
            pinterest.profile_budget(pinterest.started + Duration::from_secs(15), 0),
            None
        );
        assert_eq!(pinterest.socket_timeout(), "8");
        let generic = AnalysisPolicy::new(true, AnalysisProvider::Generic);
        assert_eq!(
            generic.profile_budget(generic.started, 0),
            Some(Duration::from_secs(45))
        );
        assert_eq!(generic.socket_timeout(), "10");
    }

    #[test]
    fn focused_providers_do_not_try_compatibility_profiles_after_access_denial() {
        for error in [
            "ERROR: This video is DRM protected",
            "Login required to watch this private video",
            "HTTP Error 403: Forbidden",
            "HTTP Error 429: Too Many Requests",
            "CAPTCHA challenge required",
            "ERROR: This pin is unavailable in your country",
        ] {
            assert!(AnalysisProvider::TikTok.stops_on_error(error), "{error}");
            assert!(AnalysisProvider::Pinterest.stops_on_error(error), "{error}");
            assert!(!AnalysisProvider::Generic.stops_on_error(error), "{error}");
        }
        assert!(
            !AnalysisProvider::TikTok.stops_on_error("Unable to download webpage: Read timed out")
        );
        assert!(!AnalysisProvider::TikTok
            .stops_on_error("Unable to extract universal data for rehydration"));
    }
}
