use super::models::{SourceAudioChoice, SourceVideoChoice};
use crate::{first_string, json_number, json_number_as_u64, MediaFormatSnapshot};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy)]
pub(crate) struct MediaFormatSize {
    pub(crate) bytes: u64,
    pub(crate) estimated: bool,
}

fn media_format_size(value: &Value) -> Option<MediaFormatSize> {
    if let Some(bytes) = json_number_as_u64(value.get("filesize")).filter(|bytes| *bytes > 0) {
        return Some(MediaFormatSize {
            bytes,
            estimated: false,
        });
    }
    json_number_as_u64(value.get("filesize_approx"))
        .filter(|bytes| *bytes > 0)
        .map(|bytes| MediaFormatSize {
            bytes,
            estimated: true,
        })
}

fn media_duration(value: &Value) -> Option<f64> {
    if value.get("is_live").and_then(Value::as_bool) == Some(true)
        || matches!(
            value.get("live_status").and_then(Value::as_str),
            Some("is_live" | "is_upcoming" | "post_live")
        )
    {
        return None;
    }
    positive_number(value.get("duration")).filter(|seconds| *seconds <= 7.0 * 86_400.0)
}

/// The 320 kb/s audio payload, excluding small encoder/container/tag overhead.
/// This is not an estimate of the downloaded source bytes.
pub(super) fn mp3_320_estimated_output_bytes(value: &Value) -> Option<u64> {
    media_duration(value).map(|seconds| (seconds * 40_000.0).ceil() as u64)
}

fn estimated_source_size(value: &Value, item_duration: Option<f64>) -> Option<MediaFormatSize> {
    media_format_size(value).or_else(|| {
        let duration = media_duration(value).or(item_duration)?;
        let video_codec = first_string(value, &["vcodec"]);
        let audio_codec = first_string(value, &["acodec"]);
        let total = positive_number(value.get("tbr"));
        let video = positive_number(value.get("vbr"));
        let audio = positive_number(value.get("abr"));
        let bitrate = match (video_codec.as_str(), audio_codec.as_str()) {
            ("none", codec) if known_codec(codec) => audio.or(total),
            (codec, "none") if known_codec(codec) => video.or(total),
            (video_codec, audio_codec) if known_codec(video_codec) && known_codec(audio_codec) => {
                total.or_else(|| Some(video? + audio?))
            }
            _ => None,
        }
        .filter(|rate| *rate <= 1_000_000.0)?;
        Some(MediaFormatSize {
            bytes: (duration * bitrate * 125.0).ceil() as u64,
            estimated: true,
        })
    })
}

fn merge_media_format_sizes(
    first: Option<MediaFormatSize>,
    second: Option<MediaFormatSize>,
) -> Option<MediaFormatSize> {
    let first = first?;
    let second = second?;
    Some(MediaFormatSize {
        bytes: first.bytes.checked_add(second.bytes)?,
        estimated: first.estimated || second.estimated,
    })
}

fn media_format_bitrate(value: &Value) -> f64 {
    json_number(value.get("tbr"))
        .or_else(|| json_number(value.get("abr")))
        .unwrap_or(0.0)
}

fn best_audio_format<'a>(entries: &'a [Value], requested_ext: Option<&str>) -> Option<&'a Value> {
    entries
        .iter()
        .filter(|entry| {
            let acodec = first_string(entry, &["acodec"]);
            let vcodec = first_string(entry, &["vcodec"]);
            let extension = first_string(entry, &["ext"]);
            acodec != "none"
                && vcodec == "none"
                && requested_ext.is_none_or(|requested| extension == requested)
        })
        .max_by(|left, right| {
            media_format_bitrate(left)
                .partial_cmp(&media_format_bitrate(right))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

fn best_video_format(entries: &[Value], max_height: u64) -> Option<&Value> {
    entries
        .iter()
        .filter(|entry| {
            let vcodec = first_string(entry, &["vcodec"]);
            let acodec = first_string(entry, &["acodec"]);
            let height = entry.get("height").and_then(Value::as_u64).unwrap_or(0);
            vcodec != "none" && acodec == "none" && height > 0 && height <= max_height
        })
        .max_by(|left, right| {
            let left_height = left.get("height").and_then(Value::as_u64).unwrap_or(0);
            let right_height = right.get("height").and_then(Value::as_u64).unwrap_or(0);
            left_height.cmp(&right_height).then_with(|| {
                media_format_bitrate(left)
                    .partial_cmp(&media_format_bitrate(right))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        })
}

fn best_combined_format(entries: &[Value], max_height: u64) -> Option<&Value> {
    entries
        .iter()
        .filter(|entry| {
            let vcodec = first_string(entry, &["vcodec"]);
            let acodec = first_string(entry, &["acodec"]);
            let height = entry.get("height").and_then(Value::as_u64).unwrap_or(0);
            vcodec != "none" && acodec != "none" && height > 0 && height <= max_height
        })
        .max_by(|left, right| {
            let left_height = left.get("height").and_then(Value::as_u64).unwrap_or(0);
            let right_height = right.get("height").and_then(Value::as_u64).unwrap_or(0);
            left_height.cmp(&right_height).then_with(|| {
                media_format_bitrate(left)
                    .partial_cmp(&media_format_bitrate(right))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        })
}

pub(crate) fn video_selection_size(entries: &[Value], max_height: u64) -> Option<MediaFormatSize> {
    video_selection_size_with_duration(entries, max_height, None)
}

fn video_selection_size_with_duration(
    entries: &[Value],
    max_height: u64,
    duration: Option<f64>,
) -> Option<MediaFormatSize> {
    if let (Some(video), Some(audio)) = (
        best_video_format(entries, max_height).filter(|track| media_format_id(track).is_some()),
        best_audio_format(entries, None).filter(|track| media_format_id(track).is_some()),
    ) {
        // Same first branch as video_selection_selector. An unrelated muxed
        // fallback has a different size and must not stand in for this pair.
        return merge_media_format_sizes(
            estimated_source_size(video, duration),
            estimated_source_size(audio, duration),
        );
    }
    best_combined_format(entries, max_height)
        .filter(|track| media_format_id(track).is_some())
        .and_then(|track| estimated_source_size(track, duration))
}

fn media_format_id(value: &Value) -> Option<String> {
    let id = first_string(value, &["format_id"]);
    (!id.trim().is_empty()).then_some(id)
}

fn bounded_video_selector(max_height: u64) -> String {
    format!(
        "bestvideo[height<={max_height}]+bestaudio/best[height<={max_height}]/best[height<={max_height}]"
    )
}

pub(crate) fn video_selection_selector(entries: &[Value], max_height: u64) -> Option<String> {
    let video = best_video_format(entries, max_height);
    let audio = best_audio_format(entries, None);
    if let (Some(video_id), Some(audio_id)) = (
        video.and_then(media_format_id),
        audio.and_then(media_format_id),
    ) {
        return Some(format!(
            "{video_id}+{audio_id}/best[height<={max_height}]/best[height<={max_height}]"
        ));
    }
    best_combined_format(entries, max_height)
        .and_then(media_format_id)
        .map(|format_id| {
            format!("{format_id}/best[height<={max_height}]/best[height<={max_height}]")
        })
}

fn media_format_snapshot(
    id: String,
    label: String,
    ext: String,
    resolution: String,
    audio_only: bool,
    size: Option<MediaFormatSize>,
    technical_source: Option<&Value>,
) -> MediaFormatSnapshot {
    let audio_codec = technical_source
        .map(|value| first_string(value, &["acodec"]))
        .filter(|value| value != "none")
        .unwrap_or_default();
    let bitrate_kbps = technical_source
        .and_then(|value| json_number(value.get("abr")).or_else(|| json_number(value.get("tbr"))))
        .filter(|value| value.is_finite() && *value > 0.0);
    let sample_rate_hz = technical_source
        .and_then(|value| json_number_as_u64(value.get("asr")))
        .filter(|value| *value > 0)
        .and_then(|value| u32::try_from(value).ok());
    let channels = technical_source
        .and_then(|value| json_number_as_u64(value.get("audio_channels")))
        .filter(|value| *value > 0)
        .and_then(|value| u32::try_from(value).ok());
    let detected_container = technical_source
        .map(|value| first_string(value, &["ext", "container"]))
        .unwrap_or_default();
    let container = if ext == "auto" || ext == "audio" {
        detected_container
    } else {
        ext.clone()
    };
    let lossless = matches!(
        audio_codec.to_ascii_lowercase().as_str(),
        "flac" | "alac" | "wavpack" | "ape" | "pcm_s16le" | "pcm_s24le" | "pcm_f32le"
    ) || matches!(
        container.to_ascii_lowercase().as_str(),
        "flac" | "wav" | "alac"
    );
    MediaFormatSnapshot {
        id,
        label,
        ext,
        resolution,
        audio_only,
        filesize: size.map(|value| value.bytes),
        filesize_estimated: size.is_some_and(|value| value.estimated),
        audio_codec,
        bitrate_kbps,
        sample_rate_hz,
        channels,
        container,
        lossless,
    }
}

pub(crate) fn media_formats(value: &Value) -> Vec<MediaFormatSnapshot> {
    let Some(entries) = value.get("formats").and_then(Value::as_array) else {
        return Vec::new();
    };

    let duration = media_duration(value);
    let selected_size = |height| match duration {
        Some(_) => video_selection_size_with_duration(entries, height, duration),
        None => video_selection_size(entries, height),
    };
    let mut video_heights = entries
        .iter()
        .filter_map(|entry| {
            let vcodec = first_string(entry, &["vcodec"]);
            let height = entry.get("height").and_then(Value::as_u64).unwrap_or(0);
            (vcodec != "none" && height > 0).then_some(height)
        })
        .collect::<Vec<_>>();
    video_heights.sort_unstable_by(|left, right| right.cmp(left));
    video_heights.dedup();

    let best_audio = best_audio_format(entries, None);
    let mut formats = Vec::new();
    let progressive_video = entries.iter().find(|entry| {
        let url = first_string(entry, &["url"]).to_ascii_lowercase();
        let ext = first_string(entry, &["ext", "container"]).to_ascii_lowercase();
        url.contains("mime_type=video") || ext == "mp4"
    });
    if video_heights.is_empty() {
        if let Some(entry) = progressive_video {
            formats.push(media_format_snapshot(
                "best".into(),
                "Mejor disponible · vídeo".into(),
                "mp4".into(),
                String::new(),
                false,
                estimated_source_size(entry, duration),
                Some(entry),
            ));
        }
    }
    if let Some(max_height) = video_heights.first().copied() {
        formats.push(media_format_snapshot(
            video_selection_selector(entries, max_height)
                .unwrap_or_else(|| bounded_video_selector(max_height)),
            format!("Mejor disponible · hasta {max_height}p"),
            "auto".into(),
            format!("{max_height}p"),
            false,
            selected_size(max_height),
            best_audio,
        ));
    }

    for height in video_heights.into_iter().take(10) {
        formats.push(media_format_snapshot(
            video_selection_selector(entries, height)
                .unwrap_or_else(|| bounded_video_selector(height)),
            format!("{height}p · vídeo + audio"),
            "auto".into(),
            format!("{height}p"),
            false,
            selected_size(height),
            best_audio,
        ));
    }

    formats.push(media_format_snapshot(
        best_audio
            .and_then(media_format_id)
            .map(|format_id| format!("{format_id}/bestaudio/best"))
            .unwrap_or_else(|| "bestaudio/best".into()),
        "Original / mejor audio disponible".into(),
        "audio".into(),
        String::new(),
        true,
        best_audio.and_then(|track| estimated_source_size(track, duration)),
        best_audio,
    ));
    let m4a_audio = best_audio_format(entries, Some("m4a")).or(best_audio);
    formats.push(media_format_snapshot(
        m4a_audio
            .and_then(media_format_id)
            .map(|format_id| format!("{format_id}/bestaudio[ext=m4a]/bestaudio/best"))
            .unwrap_or_else(|| "bestaudio[ext=m4a]/bestaudio/best".into()),
        "Audio · M4A".into(),
        "m4a".into(),
        String::new(),
        true,
        m4a_audio.and_then(|track| estimated_source_size(track, duration)),
        m4a_audio,
    ));

    // Lossless choices are exposed only when yt-dlp reports an actual
    // lossless source and a real sample rate.  YouTube's usual Opus/AAC
    // streams therefore do not accidentally appear as FLAC or Hi-Res.
    let mut lossless_sources = entries
        .iter()
        .filter(|entry| first_string(entry, &["vcodec"]) == "none")
        .filter(|entry| {
            let codec = first_string(entry, &["acodec"]).to_ascii_lowercase();
            let ext = first_string(entry, &["ext", "container"]).to_ascii_lowercase();
            matches!(
                codec.as_str(),
                "flac" | "alac" | "wavpack" | "ape" | "pcm_s16le" | "pcm_s24le" | "pcm_f32le"
            ) || matches!(ext.as_str(), "flac" | "wav" | "alac")
        })
        .filter_map(|entry| {
            let sample_rate = json_number_as_u64(entry.get("asr"))?;
            (sample_rate >= 44_100).then_some((sample_rate, entry))
        })
        .collect::<Vec<_>>();
    lossless_sources.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    let mut emitted_lossless = HashSet::new();
    for (sample_rate, entry) in lossless_sources {
        let (mode, label) = if sample_rate >= 176_400 {
            ("audio_flac_max", "Hi-Res FLAC Max — Máxima calidad")
        } else if sample_rate > 48_000 {
            ("audio_flac_hires", "Hi-Res FLAC — Alta resolución")
        } else {
            ("audio_flac", "FLAC — Calidad CD")
        };
        if !emitted_lossless.insert(mode) {
            continue;
        }
        let Some(format_id) = media_format_id(entry) else {
            continue;
        };
        formats.push(media_format_snapshot(
            format_id,
            format!("{label} · {} Hz", sample_rate),
            first_string(entry, &["ext", "container"]),
            "audio".into(),
            true,
            estimated_source_size(entry, duration),
            Some(entry),
        ));
    }

    formats
}

/// Observed extractor metadata only. Never return format URLs, headers,
/// cookies, or arbitrary selectors to this UI; the worker builds the request
/// from the chosen mode/height/rate and validates requested FPS after download.
pub(super) fn source_download_choices(
    value: &Value,
) -> (Vec<SourceVideoChoice>, Option<SourceAudioChoice>) {
    let Some(entries) = value.get("formats").and_then(Value::as_array) else {
        return (Vec::new(), None);
    };
    if value.get("entries").is_some_and(Value::is_array) {
        return (Vec::new(), None);
    }
    let duration = media_duration(value);
    let streams = entries.iter().filter(|entry| {
        !first_string(entry, &["url"]).is_empty()
            && !entry
                .get("has_drm")
                .and_then(Value::as_bool)
                .unwrap_or(false)
    });
    let mut separate_audio = [AudioCandidates::default(); 3];
    let mut muxed_audio = None;
    let mut mixed_audio_codecs = false;
    let mut best_audio: Option<&Value> = None;
    for stream in streams.clone() {
        let audio_codec = first_string(stream, &["acodec"]);
        if !known_codec(&audio_codec) {
            continue;
        }
        let video_codec = first_string(stream, &["vcodec"]);
        if video_codec == "none" {
            let extension = first_string(stream, &["ext"]);
            separate_audio[2].add(estimated_source_size(stream, duration));
            if extension == "m4a" {
                separate_audio[0].add(estimated_source_size(stream, duration));
            } else if extension == "webm" {
                separate_audio[1].add(estimated_source_size(stream, duration));
            }
            if best_audio
                .is_none_or(|best| media_format_bitrate(stream) >= media_format_bitrate(best))
            {
                best_audio = Some(stream);
            }
        } else if known_codec(&video_codec) {
            if let Some(previous) = muxed_audio {
                mixed_audio_codecs |= audio_codec != first_string(previous, &["acodec"]);
            } else {
                muxed_audio = Some(stream);
            }
        }
    }
    let source_audio = if let Some(stream) = best_audio {
        Some(source_audio_choice(stream, true, duration))
    } else if mixed_audio_codecs {
        None
    } else {
        muxed_audio.map(|stream| {
            // The eventual quality is not yet selected. Do not inherit even
            // an audio bitrate from an arbitrary muxed stream.
            let mut audio = source_audio_choice(stream, false, duration);
            audio.bitrate_kbps = None;
            audio
        })
    };

    let mut observed: BTreeMap<(usize, Reverse<u32>, Option<u32>), VideoCandidates> =
        BTreeMap::new();
    for stream in streams {
        if !known_codec(&first_string(stream, &["vcodec"])) {
            continue;
        }
        let Some(height) = json_number_as_u64(stream.get("height"))
            .and_then(|height| u32::try_from(height).ok())
            .filter(|height| (1..=16_384).contains(height))
        else {
            continue;
        };
        let fps = positive_number(stream.get("fps"));
        let frame_rate = match fps {
            Some(rate) if (29.0..=31.0).contains(&rate) => Some(30),
            Some(rate) if (59.0..=61.0).contains(&rate) => Some(60),
            _ => None,
        };
        let extension = first_string(stream, &["ext"]);
        let audio_codec = first_string(stream, &["acodec"]);
        for (mode, audio) in separate_audio.iter().enumerate() {
            if (mode == 0 && extension != "mp4") || (mode == 1 && extension != "webm") {
                continue;
            }
            let video_only = audio_codec == "none";
            if video_only && audio.count == 0 || !video_only && !known_codec(&audio_codec) {
                continue;
            }
            let variants = observed
                .entry((mode, Reverse(height), frame_rate))
                .or_default();
            let candidates = if video_only {
                &mut variants.separate
            } else {
                &mut variants.muxed
            };
            candidates.add(fps, estimated_source_size(stream, duration));
        }
    }

    let modes = ["video_mp4", "video_webm", "video_mkv"];
    let mut per_mode = [0usize; 3];
    let video_choices = observed
        .into_iter()
        .filter_map(|((mode, Reverse(height), frame_rate), candidates)| {
            if per_mode[mode] >= 64 {
                return None;
            }
            per_mode[mode] += 1;
            let (choice, size) = if candidates.separate.count > 0 {
                (
                    candidates.separate,
                    merge_media_format_sizes(
                        candidates.separate.selected_size(),
                        separate_audio[mode].selected_size(),
                    ),
                )
            } else {
                (candidates.muxed, candidates.muxed.selected_size())
            };
            // Auto may choose a different codec/rate than the first candidate.
            // For an explicit FPS group, the worker accepts the documented
            // band; do not promise a specific float when multiple tracks differ.
            Some(SourceVideoChoice {
                output_mode: modes[mode],
                height,
                frame_rate,
                fps: choice.fps,
                filesize: size.map(|size| size.bytes),
                filesize_estimated: size.is_some_and(|size| size.estimated),
            })
        })
        .collect();
    (video_choices, source_audio)
}

fn known_codec(codec: &str) -> bool {
    !matches!(codec, "" | "none" | "unknown" | "NA")
}

fn positive_number(value: Option<&Value>) -> Option<f64> {
    json_number(value).filter(|number| number.is_finite() && *number > 0.0)
}

fn source_audio_choice(stream: &Value, separate: bool, duration: Option<f64>) -> SourceAudioChoice {
    let audio_codec = first_string(stream, &["acodec"]);
    let size = separate
        .then(|| estimated_source_size(stream, duration))
        .flatten();
    let bitrate_kbps = positive_number(stream.get("abr")).or_else(|| {
        separate
            .then(|| positive_number(stream.get("tbr")))
            .flatten()
    });
    let lossless = matches!(
        audio_codec.to_ascii_lowercase().as_str(),
        "flac" | "alac" | "wavpack" | "ape" | "truehd"
    ) || audio_codec.starts_with("pcm_");
    SourceAudioChoice {
        audio_codec,
        bitrate_kbps,
        filesize: size.map(|size| size.bytes),
        filesize_estimated: size.is_some_and(|size| size.estimated),
        lossless,
    }
}

#[derive(Clone, Copy, Default)]
struct AudioCandidates {
    count: usize,
    size: Option<MediaFormatSize>,
}

impl AudioCandidates {
    fn add(&mut self, size: Option<MediaFormatSize>) {
        self.count += 1;
        self.size = size;
    }

    fn selected_size(self) -> Option<MediaFormatSize> {
        self.size.map(|size| MediaFormatSize {
            estimated: size.estimated || self.count > 1,
            ..size
        })
    }
}

#[derive(Clone, Copy, Default)]
struct StreamCandidates {
    count: usize,
    size: Option<MediaFormatSize>,
    fps: Option<f64>,
}

impl StreamCandidates {
    fn add(&mut self, fps: Option<f64>, size: Option<MediaFormatSize>) {
        self.count += 1;
        // yt-dlp serializes formats worst-to-best. For multiple matching
        // tracks take the highest ranked estimate, not an arbitrary fallback.
        self.size = size;
        if self.count == 1 {
            self.fps = fps;
        } else if self.fps != fps {
            self.fps = None;
        }
    }

    fn selected_size(self) -> Option<MediaFormatSize> {
        self.size.map(|size| MediaFormatSize {
            estimated: size.estimated || self.count > 1,
            ..size
        })
    }
}

#[derive(Default)]
struct VideoCandidates {
    separate: StreamCandidates,
    muxed: StreamCandidates,
}

#[cfg(test)]
mod source_choice_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reports_only_observed_compatible_video_and_fractional_rates() {
        let input = json!({"formats":[
            {"url":"https://media.example.test/1080.mp4","ext":"mp4","vcodec":"h264","acodec":"none","height":1080,"fps":29.97,"filesize_approx":1000},
            {"url":"https://media.example.test/720.webm","ext":"webm","vcodec":"vp9","acodec":"none","height":720,"fps":59.94},
            {"url":"https://media.example.test/360.mp4","ext":"mp4","vcodec":"h264","acodec":"aac","height":360,"fps":24,"filesize":3000},
            {"url":"https://media.example.test/4k.mp4","ext":"mp4","vcodec":"h264","acodec":"aac","height":2160,"fps":60,"has_drm":true},
            {"ext":"mp4","vcodec":"h264","acodec":"aac","height":480,"fps":60},
            {"url":"https://media.example.test/preview.mp4","ext":"mp4","acodec":"aac","height":240},
            {"url":"https://media.example.test/a.m4a","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","filesize":200,"abr":128}
        ]});
        let (choices, audio) = source_download_choices(&input);
        assert!(!choices
            .iter()
            .any(|choice| matches!(choice.height, 2160 | 480 | 240)));
        assert!(!choices
            .iter()
            .any(|choice| choice.output_mode == "video_webm"));
        assert!(choices
            .iter()
            .any(|choice| choice.output_mode == "video_mkv"
                && choice.height == 720
                && choice.frame_rate == Some(60)));
        let mp4 = choices
            .iter()
            .find(|choice| choice.output_mode == "video_mp4" && choice.height == 1080)
            .unwrap();
        assert_eq!((mp4.frame_rate, mp4.fps), (Some(30), Some(29.97)));
        assert_eq!(mp4.filesize, Some(1200));
        assert!(mp4.filesize_estimated);
        let muxed = choices
            .iter()
            .find(|choice| choice.output_mode == "video_mp4" && choice.height == 360)
            .unwrap();
        assert_eq!((muxed.frame_rate, muxed.fps), (None, Some(24.0)));
        assert_eq!(muxed.filesize, Some(3000));
        let audio = audio.unwrap();
        assert_eq!(audio.audio_codec, "mp4a.40.2");
        assert_eq!(audio.bitrate_kbps, Some(128.0));
        assert!(!audio.lossless);
    }

    #[test]
    fn keeps_unknown_and_unambiguous_size_distinct() {
        let input = json!({"formats":[
            {"url":"https://media.example.test/one","ext":"webm","vcodec":"vp9","acodec":"opus","height":720,"fps":60,"filesize":1000},
            {"url":"https://media.example.test/two","ext":"webm","vcodec":"vp9","acodec":"opus","height":720,"fps":59.94,"filesize":1300},
            {"url":"https://media.example.test/three","ext":"webm","vcodec":"vp9","acodec":"opus","height":360,"tbr":182,"filesize":400}
        ]});
        let (choices, audio) = source_download_choices(&input);
        let sixty = choices
            .iter()
            .find(|choice| choice.output_mode == "video_webm" && choice.height == 720)
            .unwrap();
        assert_eq!(sixty.frame_rate, Some(60));
        assert_eq!(sixty.fps, None);
        assert_eq!(sixty.filesize, Some(1300));
        assert!(sixty.filesize_estimated);
        let unknown = choices
            .iter()
            .find(|choice| choice.output_mode == "video_webm" && choice.height == 360)
            .unwrap();
        assert_eq!(unknown.fps, None);
        assert_eq!(unknown.frame_rate, None);
        let audio = audio.unwrap();
        assert_eq!(audio.audio_codec, "opus");
        assert_eq!(audio.bitrate_kbps, None); // tbr includes video
        assert_eq!(audio.filesize, None); // muxed size is not audio size
    }

    #[test]
    fn output_size_is_estimated_for_fixed_rate_mp3_only_with_finite_duration() {
        assert_eq!(
            mp3_320_estimated_output_bytes(&json!({"duration":2.5})),
            Some(100_000)
        );
        assert_eq!(
            mp3_320_estimated_output_bytes(&json!({"duration":2.5, "is_live":true})),
            None
        );
        assert_eq!(mp3_320_estimated_output_bytes(&json!({"duration":0})), None);
        assert_eq!(
            mp3_320_estimated_output_bytes(&json!({"duration":1e20})),
            None
        );
    }

    #[test]
    fn transfer_estimates_use_track_specific_bitrates_and_keep_reported_bytes() {
        let combined = json!({"vcodec":"h264","acodec":"aac","tbr":1128,"filesize":12345});
        let video = json!({"vcodec":"h264","acodec":"none","vbr":1000});
        let audio = json!({"vcodec":"none","acodec":"aac","abr":128});
        let incomplete = json!({"vcodec":"h264","acodec":"aac","vbr":1000});
        assert_eq!(
            estimated_source_size(&combined, Some(10.0)).unwrap().bytes,
            12_345
        );
        assert_eq!(
            estimated_source_size(&video, Some(10.0)).unwrap().bytes,
            1_250_000
        );
        assert_eq!(
            estimated_source_size(&audio, Some(10.0)).unwrap().bytes,
            160_000
        );
        assert!(estimated_source_size(&incomplete, Some(10.0)).is_none());
    }

    #[test]
    fn estimates_do_not_borrow_the_size_of_an_unselected_fallback() {
        let entries = json!([
            {"format_id":"v","height":1080,"vcodec":"h264","acodec":"none"},
            {"format_id":"a","vcodec":"none","acodec":"aac","filesize":1234},
            {"format_id":"b","height":720,"vcodec":"h264","acodec":"aac","filesize":5678}
        ]);
        assert!(video_selection_size(entries.as_array().unwrap(), 1080).is_none());
    }

    #[test]
    fn preview_without_observed_tracks_does_not_invent_choices() {
        let (choices, audio) = source_download_choices(&json!({"formats":[
            {"url":"https://media.example.test/1080","ext":"mp4","vcodec":"h264","acodec":"none","height":1080,"fps":60}
        ]}));
        assert!(choices.is_empty());
        assert!(audio.is_none());
    }
}
