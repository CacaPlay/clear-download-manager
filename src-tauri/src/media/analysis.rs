use std::sync::Arc;

use serde_json::Value;
use tauri::AppHandle;

use super::formats::mp3_320_estimated_output_bytes;
use super::{
    duration_label, first_string, media_formats, resolver, thumbnail_from,
    validate_media_session_options, MediaAnalysisPreview, MediaAnalysisSnapshot, MediaItemSnapshot,
    MediaSessionOptions, MAX_PLAYLIST_ITEMS,
};
use crate::{json_number_as_u64, WindowOperation};

pub(super) fn snapshot_from_json(json: Value) -> MediaAnalysisSnapshot {
    let entries = json.get("entries").and_then(Value::as_array);
    let kind = if entries.is_some() || json.get("_type").and_then(Value::as_str) == Some("playlist")
    {
        "playlist"
    } else {
        "video"
    };
    let items = entries
        .map(|values| {
            values
                .iter()
                .take(MAX_PLAYLIST_ITEMS)
                .enumerate()
                .map(|(index, item)| {
                    let source_id = {
                        let value = first_string(item, &["id", "url", "webpage_url"]);
                        if value.is_empty() {
                            format!("item-{}", index + 1)
                        } else {
                            value
                        }
                    };
                    let raw_url = first_string(item, &["webpage_url", "url"]);
                    let extractor = first_string(item, &["ie_key", "extractor_key", "extractor"])
                        .to_ascii_lowercase();
                    let source_url =
                        if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
                            raw_url
                        } else if extractor.contains("youtube")
                            || (source_id.len() == 11
                                && source_id
                                    .chars()
                                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                        {
                            format!("https://www.youtube.com/watch?v={source_id}")
                        } else {
                            raw_url
                        };
                    MediaItemSnapshot {
                        source_id,
                        source_url: source_url.clone(),
                        metadata_url: String::new(),
                        selected_source_url: String::new(),
                        title: {
                            let value = first_string(item, &["title", "fulltitle"]);
                            if value.is_empty() {
                                format!("Elemento {}", index + 1)
                            } else {
                                value
                            }
                        },
                        creator: first_string(item, &["uploader", "channel", "creator", "artist"]),
                        duration_label: duration_label(
                            item.get("duration").and_then(Value::as_f64),
                        ),
                        duration_seconds: item.get("duration").and_then(Value::as_f64),
                        mp3_320_estimated_output_bytes: mp3_320_estimated_output_bytes(item),
                        thumbnail: thumbnail_from(item),
                        provider: String::new(),
                        playlist_position: Some(index as u32 + 1),
                        resolution_state: if source_url.is_empty() {
                            "not_found"
                        } else {
                            "ready"
                        }
                        .into(),
                        resolution_message: String::new(),
                    }
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let playlist_total_count = entries.and_then(|values| {
        json_number_as_u64(json.get("playlist_count")).filter(|count| *count >= values.len() as u64)
    });
    let playlist_truncated = entries.is_some_and(|values| values.len() > MAX_PLAYLIST_ITEMS)
        || playlist_total_count.is_some_and(|count| count > MAX_PLAYLIST_ITEMS as u64);
    let (video_choices, source_audio) = super::formats::source_download_choices(&json);
    MediaAnalysisSnapshot {
        kind: kind.into(),
        title: first_string(&json, &["title", "fulltitle"]),
        creator: first_string(&json, &["uploader", "channel", "creator", "artist"]),
        thumbnail: thumbnail_from(&json),
        duration_label: duration_label(json.get("duration").and_then(Value::as_f64)),
        duration_seconds: json.get("duration").and_then(Value::as_f64),
        mp3_320_estimated_output_bytes: if kind == "video" {
            mp3_320_estimated_output_bytes(&json)
        } else {
            None
        },
        formats: media_formats(&json),
        video_choices,
        source_audio,
        items,
        playlist_total_count,
        playlist_truncated,
        resolver: "yt-dlp local".into(),
    }
}
pub(crate) type AnalysisProgressCallback = Box<dyn FnMut(MediaAnalysisPreview) + Send>;

pub(super) fn first_usable_preview(json: &Value) -> Option<MediaAnalysisPreview> {
    // Never produce a provisional playlist or raw extractor payload.
    if json.get("entries").is_some() || json.get("has_drm").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let title = first_string(json, &["title", "fulltitle"]);
    if title.trim().is_empty() {
        return None;
    }
    // The projection is even more conservative than the ordinary final
    // metadata view: do not announce non-HTTP/private or DRM stream options.
    let valid_formats = json
        .get("formats")
        .and_then(Value::as_array)?
        .iter()
        .filter(|format| {
            format
                .get("url")
                .and_then(Value::as_str)
                .and_then(|url| url::Url::parse(url).ok())
                .is_some_and(|url| crate::url_has_public_http_target(&url))
                && format.get("has_drm").and_then(Value::as_bool) != Some(true)
        })
        .cloned()
        .collect::<Vec<_>>();
    let observed = serde_json::json!({"duration": json.get("duration"), "formats": valid_formats});
    let (choices, audio) = super::formats::source_download_choices(&observed);
    if choices.is_empty() && audio.is_none() {
        return None;
    }
    let mut heights = choices
        .iter()
        .map(|choice| choice.height)
        .collect::<Vec<_>>();
    heights.sort_unstable_by(|a, b| b.cmp(a));
    heights.dedup();
    heights.truncate(16);
    Some(MediaAnalysisPreview {
        title,
        creator: first_string(json, &["uploader", "channel", "creator", "artist"]),
        thumbnail: super::safe_remote_thumbnail_url(&thumbnail_from(json)),
        duration_label: duration_label(json.get("duration").and_then(Value::as_f64)),
        available_video_heights: heights,
        audio_available: audio.is_some(),
        #[cfg(feature = "qa-media-performance")]
        exact_evidence: None,
    })
}

pub(crate) fn analyze_media_url(
    url: String,
    app: AppHandle,
) -> Result<MediaAnalysisSnapshot, String> {
    analyze_media_url_with_session_options(url, app, MediaSessionOptions::default(), None)
}

pub(crate) fn analyze_media_url_with_session(
    url: String,
    use_brave_cookies: bool,
    cookies_path: Option<String>,
    app: AppHandle,
) -> Result<MediaAnalysisSnapshot, String> {
    let session = validate_media_session_options(use_brave_cookies, cookies_path)?;
    analyze_media_url_with_session_options(url, app, session, None)
}

pub(crate) fn analyze_media_url_with_session_for_window(
    url: String,
    use_brave_cookies: bool,
    cookies_path: Option<String>,
    app: AppHandle,
    operation: Arc<WindowOperation>,
    progress: Option<AnalysisProgressCallback>,
) -> Result<MediaAnalysisSnapshot, String> {
    let session = validate_media_session_options(use_brave_cookies, cookies_path)?;
    let observer = progress.map(|mut callback| -> resolver::AnalysisObserver {
        Box::new(move |preview| callback(preview.clone()))
    });
    let resolved = resolver::resolve_analysis(url, app, session, Some(operation), observer)?;
    Ok(snapshot_from_json(resolved.json))
}

pub(crate) fn analyze_media_url_with_session_options(
    url: String,
    app: AppHandle,
    session: MediaSessionOptions,
    operation: Option<Arc<WindowOperation>>,
) -> Result<MediaAnalysisSnapshot, String> {
    let resolved = resolver::resolve_analysis(url, app, session, operation, None)?;
    Ok(snapshot_from_json(resolved.json))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_usable_preview_serializes_only_observed_metadata_not_raw_stream_or_session() {
        let json = serde_json::json!({
            "title":"Fixture", "duration":12, "thumbnail":"https://images.example.test/poster.jpg",
            "webpage_url":"https://example.test/private-source", "http_headers":{"Cookie":"secret"},
            "formats":[
              {"format_id":"private-selector","height":720,"vcodec":"avc1","acodec":"none","ext":"mp4","url":"https://cdn.example.test/private-video"},
              {"format_id":"private-audio","vcodec":"none","acodec":"mp4a","ext":"m4a","url":"https://cdn.example.test/private-audio"}
            ]
        });
        let preview = first_usable_preview(&json).unwrap();
        assert_eq!(preview.available_video_heights, vec![720]);
        assert!(preview.audio_available);
        let serialized = serde_json::to_string(&preview).unwrap();
        for private in [
            "private-selector",
            "private-audio",
            "private-video",
            "private-source",
            "secret",
            "http_headers",
        ] {
            assert!(!serialized.contains(private));
        }
        let mut private = json.clone();
        private["formats"][0]["url"] = serde_json::json!("http://127.0.0.1/video");
        let private_preview = first_usable_preview(&private).unwrap();
        assert!(private_preview.available_video_heights.is_empty());
        let mut drm = json.clone();
        drm["has_drm"] = serde_json::json!(true);
        assert!(first_usable_preview(&drm).is_none());
        let mut playlist = json;
        playlist["entries"] = serde_json::json!([]);
        assert!(first_usable_preview(&playlist).is_none());
    }

    #[test]
    fn snapshot_retains_thousand_tracks_and_reports_real_truncation() {
        let entries = (0..=MAX_PLAYLIST_ITEMS)
            .map(|index| serde_json::json!({"id":format!("item-{index}"),"url":"https://video.example.test/watch","duration":3.0}))
            .collect::<Vec<_>>();
        let snapshot =
            snapshot_from_json(serde_json::json!({"title":"Local test","entries":entries}));
        assert_eq!(snapshot.items.len(), 1000);
        assert_eq!(snapshot.items[999].playlist_position, Some(1000));
        assert_eq!(
            snapshot.items[0].mp3_320_estimated_output_bytes,
            Some(120_000)
        );
        assert!(snapshot.playlist_truncated);
        // 1001 is the extraction sentinel, not a declared provider total.
        assert!(snapshot.playlist_total_count.is_none());
    }
}
