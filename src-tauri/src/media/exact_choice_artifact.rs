//! Conservative JSON-to-exact-choice adapter. No IPC inputs or raw session data.
use super::exact_choice::{choices_from_artifact, ExactVideo, Track};
use serde_json::Value;

fn known_codec(codec: &str) -> bool {
    !matches!(codec, "" | "none" | "unknown" | "NA")
}

pub(super) fn observed_exact_choices(profile: &str, value: &Value) -> Vec<ExactVideo> {
    if value.get("entries").is_some()
        || value.get("_type").and_then(Value::as_str) == Some("playlist")
        || value.get("has_drm").and_then(Value::as_bool) == Some(true)
    {
        return Vec::new();
    }
    let Some(formats) = value.get("formats").and_then(Value::as_array) else {
        return Vec::new();
    };
    // A malformed/unsupported row still carries its ID so duplicate IDs
    // cannot be used to choose an ambiguous otherwise eligible track.
    let tracks = formats
        .iter()
        .map(|format| {
            let vcodec = format.get("vcodec").and_then(Value::as_str).unwrap_or("");
            let acodec = format.get("acodec").and_then(Value::as_str).unwrap_or("");
            let protocol = format.get("protocol").and_then(Value::as_str).unwrap_or("");
            let fps = match format.get("fps").and_then(Value::as_f64) {
                Some(rate) if (29.0..=31.0).contains(&rate) => Some(30),
                Some(rate) if (59.0..=61.0).contains(&rate) => Some(60),
                _ => None,
            };
            Track {
                id: format
                    .get("format_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                public_http: matches!(protocol, "http" | "https")
                    && (known_codec(vcodec) || vcodec == "none")
                    && (known_codec(acodec) || acodec == "none")
                    && format
                        .get("url")
                        .and_then(Value::as_str)
                        .and_then(|url| url::Url::parse(url).ok())
                        .is_some_and(|url| crate::url_has_public_http_target(&url)),
                drm: format.get("has_drm").and_then(Value::as_bool) == Some(true),
                extension: format
                    .get("ext")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                video: known_codec(vcodec),
                audio: known_codec(acodec),
                height: format
                    .get("height")
                    .and_then(Value::as_u64)
                    .and_then(|height| u32::try_from(height).ok()),
                fps,
            }
        })
        .collect::<Vec<_>>();
    choices_from_artifact(profile, &tracks)
}

#[cfg(feature = "qa-media-performance")]
#[derive(Clone)]
pub(super) struct EarlyEvidence {
    pub(super) source_digest: [u8; 32],
    pub(super) runtime_digest: [u8; 32],
    pub(super) media_id: String,
    pub(super) captured_at: std::time::SystemTime,
    pub(super) expires_at: Option<std::time::SystemTime>,
    pub(super) choices: Vec<ExactVideo>,
}

#[cfg(feature = "qa-media-performance")]
pub(super) fn early_evidence(
    source: &str,
    profile: &str,
    value: &Value,
    runtime_digest: [u8; 32],
    captured_at: std::time::SystemTime,
    expires_at: Option<std::time::SystemTime>,
) -> Option<EarlyEvidence> {
    let media_id = value.get("id").and_then(Value::as_str)?;
    if media_id.is_empty()
        || media_id.len() > 128
        || !media_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return None;
    }
    let choices = observed_exact_choices(profile, value);
    if choices.is_empty() {
        return None;
    }
    Some(EarlyEvidence {
        source_digest: super::exact_choice_durable::source_digest(source),
        runtime_digest,
        media_id: media_id.to_owned(),
        captured_at,
        expires_at,
        choices,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn current_artifact_preserves_exact_pair_and_profile_without_raw_urls() {
        let data = json!({"formats":[
          {"format_id":"136","protocol":"https","url":"https://example.com/v","ext":"mp4","vcodec":"avc1","acodec":"none","height":720,"fps":29.97},
          {"format_id":"140","protocol":"https","url":"https://example.com/a","ext":"m4a","vcodec":"none","acodec":"mp4a"}
        ]});
        let choices = observed_exact_choices("allowed-profile", &data);
        assert!(choices.iter().any(|choice| choice.mode == "video_mp4"
            && choice.profile == "allowed-profile"
            && choice.selector().as_deref()
                == Some("bv[format_id='136'][ext=mp4][height=720][fps>=29][fps<=31]+ba[format_id='140'][ext=m4a]")));
        let mut unrelated = data.clone();
        unrelated["formats"][1]["url"] = json!("http://127.0.0.1/a");
        assert!(observed_exact_choices("allowed-profile", &unrelated).is_empty());
        let mut drm = data.clone();
        drm["has_drm"] = json!(true);
        assert!(observed_exact_choices("allowed-profile", &drm).is_empty());
        let mut playlist = data.clone();
        playlist["entries"] = json!([]);
        assert!(observed_exact_choices("allowed-profile", &playlist).is_empty());
        let mut hls = data.clone();
        hls["formats"][0]["protocol"] = json!("m3u8_native");
        assert!(observed_exact_choices("allowed-profile", &hls).is_empty());
    }
    #[cfg(feature = "qa-media-performance")]
    #[test]
    fn early_evidence_binds_actual_profile_source_generation_and_media_identity() {
        let data = json!({"id":"fixture-123","formats":[
          {"format_id":"18","protocol":"https","url":"https://example.com/fixture","ext":"mp4","vcodec":"avc1","acodec":"mp4a","height":720,"fps":30}
        ]});
        let now = std::time::SystemTime::now();
        let evidence = early_evidence(
            "https://example.com/source",
            "profile-a",
            &data,
            [7; 32],
            now,
            None,
        )
        .unwrap();
        assert_eq!(
            evidence.source_digest,
            super::super::exact_choice_durable::source_digest("https://example.com/source")
        );
        assert_eq!(evidence.runtime_digest, [7; 32]);
        assert_eq!(evidence.media_id, "fixture-123");
        assert_eq!(evidence.captured_at, now);
        assert!(evidence.expires_at.is_none());
        assert!(evidence.choices.iter().all(|c| c.profile == "profile-a"));
        let mut invalid = data.clone();
        invalid["id"] = json!("fixture' OR ANY");
        assert!(early_evidence(
            "https://example.com/source",
            "profile-a",
            &invalid,
            [7; 32],
            now,
            None
        )
        .is_none());
    }
}
