//! Explicitly enabled local QA timings, not user telemetry.
//! Never serialize URL, title, raw format IDs, cookies or provider output.
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_TRACE_BYTES: u64 = 1024 * 1024;
const MAX_FORMATS_PER_ATTEMPT: usize = 4096;
static WRITE_LOCK: Mutex<()> = Mutex::new(());

pub(super) struct AnalysisTrace {
    path: Option<PathBuf>,
    provider: &'static str,
    playlist: bool,
    started: Instant,
    first_usable_ms: Option<u64>,
    first_preview_published_ms: Option<u64>,
    runtime_verifications: Vec<Value>,
    attempts: Vec<Value>,
    seen: HashSet<String>,
    finish: &'static str,
    returned_result: bool,
}

fn ms(value: Duration) -> u64 {
    value.as_millis().min(u64::MAX as u128) as u64
}

fn format_counts(seen: &mut HashSet<String>, value: Option<&Value>) -> (usize, usize) {
    let Some(formats) = value
        .and_then(|v| v.get("formats"))
        .and_then(Value::as_array)
    else {
        return (0, 0);
    };
    let mut distinct = HashSet::new();
    for f in formats.iter().take(MAX_FORMATS_PER_ATTEMPT) {
        if f.get("has_drm").and_then(Value::as_bool) == Some(true)
            || !f
                .get("url")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
        {
            continue;
        }
        // Internal identity combines format attributes, not signed resource URLs.
        // Only the aggregate count leaves this function.
        let identity = json!([
            f.get("format_id"),
            f.get("height"),
            f.get("width"),
            f.get("fps"),
            f.get("vcodec"),
            f.get("acodec"),
            f.get("ext"),
            f.get("protocol"),
        ])
        .to_string();
        distinct.insert(identity);
    }
    let count = distinct.len();
    let mut new = 0;
    for key in distinct {
        if seen.insert(key) {
            new += 1;
        }
    }
    (count, new)
}

impl AnalysisTrace {
    pub(super) fn new(provider: &'static str, playlist: bool) -> Self {
        #[cfg(feature = "qa-media-speed-demo")]
        if let Some(path) = crate::speed_demo::analysis_trace_path() {
            return Self::with_path(Some(path), provider, playlist);
        }
        // Only explicit developer/QA opt-in. Default stable builds cannot emit traces.
        let path = if cfg!(any(debug_assertions, feature = "qa-media-performance")) {
            std::env::var_os("CDM_MEDIA_ANALYSIS_TRACE_FILE")
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
        } else {
            None
        };
        Self::with_path(path, provider, playlist)
    }

    pub(super) fn with_path(path: Option<PathBuf>, provider: &'static str, playlist: bool) -> Self {
        Self {
            path,
            provider,
            playlist,
            started: Instant::now(),
            first_usable_ms: None,
            first_preview_published_ms: None,
            runtime_verifications: Vec::new(),
            attempts: Vec::new(),
            seen: HashSet::new(),
            finish: "profiles_exhausted",
            returned_result: false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn record(
        &mut self,
        index: usize,
        profile: &'static str,
        elapsed: Duration,
        budget: Duration,
        reason: &'static str,
        raw: Option<&Value>,
        usable: bool,
        selected: bool,
    ) {
        if self.path.is_none() {
            return;
        }
        if usable && self.first_usable_ms.is_none() {
            self.first_usable_ms = Some(ms(self.started.elapsed()));
        }
        let (count, new) = format_counts(&mut self.seen, raw);
        self.attempts.push(json!({
            "index": index,
            "profile": if profile.is_empty() { "default" } else { profile },
            "elapsedMs": ms(elapsed), "budgetMs": ms(budget),
            "observedFormats": count, "newFormats": new,
            "usableResultAvailable": self.first_usable_ms.is_some(), "selected": selected, "reason": reason
        }));
    }

    pub(super) fn runtime_verification(&mut self, index: usize, elapsed: Duration, valid: bool) {
        if self.path.is_some() {
            self.runtime_verifications
                .push(json!({"index":index,"elapsedMs":ms(elapsed),"valid":valid}));
        }
    }

    pub(super) fn first_preview_published(&mut self) {
        if self.path.is_some() && self.first_preview_published_ms.is_none() {
            self.first_preview_published_ms = Some(ms(self.started.elapsed()));
        }
    }

    pub(super) fn finish(&mut self, reason: &'static str) {
        self.finish = reason;
    }

    pub(super) fn returned_result(&mut self, value: bool) {
        self.returned_result = value;
    }

    fn report(&self) -> Value {
        json!({
            "schemaVersion": 1, "provider": self.provider, "playlist": self.playlist,
            "totalMs": ms(self.started.elapsed()), "firstUsableMs": self.first_usable_ms,
            "firstPreviewPublishedMs": self.first_preview_published_ms,
            "runtimeVerifications": self.runtime_verifications,
            "finishReason": self.finish, "returnedResult": self.returned_result, "attempts": self.attempts
        })
    }
}

impl Drop for AnalysisTrace {
    fn drop(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        let Ok(mut line) = serde_json::to_vec(&self.report()) else {
            return;
        };
        line.push(b'\n');
        let Ok(_lock) = WRITE_LOCK.lock() else {
            return;
        };
        // Append only; cap the diagnostic file. Errors must never affect resolver behavior.
        let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        else {
            return;
        };
        let Ok(metadata) = file.metadata() else {
            return;
        };
        if metadata.len().saturating_add(line.len() as u64) <= MAX_TRACE_BYTES {
            let _ = file.write_all(&line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn format_gains_distinguish_new_codec_and_ignore_signed_url_changes() {
        let mut seen = std::collections::HashSet::new();
        let first = json!({"formats":[{"format_id":"a","url":"https://example.invalid/secret1","height":720,"vcodec":"avc1"},{"format_id":"x","url":"https://example.invalid/drm","has_drm":true}]});
        let later = json!({"formats":[{"format_id":"a","url":"https://example.invalid/secret2","height":720,"vcodec":"avc1"},{"format_id":"a","url":"https://example.invalid/new","height":1080,"vcodec":"vp9"}]});
        assert_eq!(format_counts(&mut seen, Some(&first)), (1, 1));
        assert_eq!(format_counts(&mut seen, Some(&later)), (2, 1));
    }

    #[test]
    fn trace_contains_only_diagnostic_values_not_metadata_or_urls() {
        let mut trace =
            AnalysisTrace::with_path(Some(std::path::PathBuf::from("unused")), "youtube", false);
        let value = json!({"title":"PRIVATE_TITLE","webpage_url":"https://example.invalid/PRIVATE_URL","formats":[{"format_id":"PRIVATE_ID","url":"https://example.invalid/PRIVATE_STREAM","height":720}]});
        trace.record(
            0,
            "",
            std::time::Duration::from_millis(123),
            std::time::Duration::from_secs(5),
            "continue_more_quality",
            Some(&value),
            true,
            true,
        );
        trace.runtime_verification(0, Duration::from_millis(17), true);
        trace.first_preview_published();
        let captured = trace.report();
        assert_eq!(captured["runtimeVerifications"][0]["elapsedMs"], 17);
        assert_eq!(captured["runtimeVerifications"][0]["valid"], true);
        assert!(captured["firstPreviewPublishedMs"].is_number());
        assert_eq!(captured["attempts"][0]["elapsedMs"], 123);
        assert_eq!(captured["attempts"][0]["newFormats"], 1);
        assert_eq!(captured["attempts"][0]["reason"], "continue_more_quality");
        assert_eq!(captured["attempts"][0]["profile"], "default");
        assert!(!captured.to_string().contains("PRIVATE_"));
        trace.path = None; // prevent writes by this fixture
    }

    #[test]
    fn disabled_trace_keeps_no_attempts() {
        let mut trace = AnalysisTrace::with_path(None, "generic", false);
        trace.record(
            0,
            "",
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
            "cancelled",
            None,
            false,
            false,
        );
        assert!(trace.attempts.is_empty());
    }
    #[test]
    fn trace_writes_one_bounded_json_line_without_raw_input() {
        let path = std::env::temp_dir().join(format!(
            "cdm-analysis-trace-{}-{}.jsonl",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        {
            let mut trace = AnalysisTrace::with_path(Some(path.clone()), "generic", false);
            trace.record(
                0,
                "",
                Duration::from_millis(5),
                Duration::from_secs(5),
                "stop_quality_complete",
                Some(&json!({"title":"private"})),
                true,
                true,
            );
            trace.finish("quality_complete");
        }
        let content = std::fs::read_to_string(&path).unwrap();
        let value: Value = serde_json::from_str(content.trim()).unwrap();
        assert_eq!(value["finishReason"], "quality_complete");
        assert!(!content.contains("private"));
        assert_eq!(content.lines().count(), 1);
        std::fs::write(&path, vec![b'x'; MAX_TRACE_BYTES as usize]).unwrap();
        drop(AnalysisTrace::with_path(
            Some(path.clone()),
            "generic",
            false,
        ));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), MAX_TRACE_BYTES);
        std::fs::remove_file(path).unwrap();
    }
}
