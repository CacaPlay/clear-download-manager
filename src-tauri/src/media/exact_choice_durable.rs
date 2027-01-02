//! Strict, versioned job record. No raw session or provider stream data.
use super::exact_choice::{DurableChoice, ExactVideo};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireChoice {
    version: u8,
    source_digest: [u8; 32],
    runtime_digest: [u8; 32],
    media_id: String,
    profile: String,
    video_id: String,
    audio_id: Option<String>,
    height: u32,
    fps: Option<u32>,
    mode: String,
}

pub(super) fn decode_exact_job(raw: &str) -> Result<DurableChoice, String> {
    if raw.len() > 4096 {
        return Err("Selección multimedia inválida; vuelve a analizar el enlace".into());
    }
    let value: WireChoice = serde_json::from_str(raw)
        .map_err(|_| "Selección multimedia inválida; vuelve a analizar el enlace".to_string())?;
    let choice = ExactVideo {
        profile: value.profile,
        video_id: value.video_id,
        audio_id: value.audio_id,
        height: value.height,
        fps: value.fps,
        mode: value.mode,
    };
    if value.version != 1 || choice.selector().is_none() {
        return Err("Selección multimedia inválida; vuelve a analizar el enlace".into());
    }
    let record = DurableChoice {
        version: value.version,
        source_digest: value.source_digest,
        runtime_digest: value.runtime_digest,
        media_id: value.media_id,
        choice,
    };
    if record.match_filter().is_none() {
        return Err("Identidad multimedia inválida; vuelve a analizar el enlace".into());
    }
    Ok(record)
}

pub(super) fn encode_exact_job(record: &DurableChoice) -> Result<String, String> {
    let raw = serde_json::json!({
        "version": record.version,
        "source_digest": record.source_digest,
        "runtime_digest": record.runtime_digest,
        "media_id": record.media_id,
        "profile": record.choice.profile,
        "video_id": record.choice.video_id,
        "audio_id": record.choice.audio_id,
        "height": record.choice.height,
        "fps": record.choice.fps,
        "mode": record.choice.mode,
    })
    .to_string();
    if decode_exact_job(&raw)? != *record {
        return Err("Selección multimedia inválida; vuelve a analizar el enlace".into());
    }
    Ok(raw)
}
pub(super) fn source_digest(normalized_url: &str) -> [u8; 32] {
    Sha256::digest(normalized_url.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn strict_job_decodes_only_exact_versioned_provenance() {
        let source = source_digest("https://example.com/video");
        let runtime = [8; 32];
        let record = json!({"version":1,"source_digest":source,"runtime_digest":runtime,
          "media_id":"fixture-123","profile":"", "video_id":"18","audio_id":null,"height":720,"fps":30,"mode":"video_mp4"});
        let decoded = decode_exact_job(&record.to_string()).unwrap();
        let selector = decoded.choice.selector().unwrap();
        assert_eq!(
            decoded.validated_attempt(source, runtime, &[""], true, "video_mp4", &selector),
            Some(("".into(), selector))
        );
        let mut bad = record.clone();
        bad["stream_url"] = json!("https://example.com/part");
        assert!(decode_exact_job(&bad.to_string()).is_err());
        let mut bad = record.clone();
        bad["version"] = json!(2);
        assert!(decode_exact_job(&bad.to_string()).is_err());
        let mut bad = record.clone();
        bad["video_id"] = json!("18/best");
        assert!(decode_exact_job(&bad.to_string()).is_err());
        assert!(decode_exact_job("").is_err());
    }
    #[test]
    fn durable_record_roundtrip_excludes_provisional_token_or_session() {
        let record = DurableChoice {
            version: 1,
            source_digest: [4; 32],
            runtime_digest: [5; 32],
            media_id: "synthetic-id".into(),
            choice: ExactVideo {
                profile: "".into(),
                video_id: "18".into(),
                audio_id: None,
                height: 720,
                fps: Some(30),
                mode: "video_mp4".into(),
            },
        };
        let encoded = encode_exact_job(&record).unwrap();
        assert_eq!(decode_exact_job(&encoded).unwrap(), record);
        for forbidden in [
            "token",
            "cookies",
            "window",
            "stream_url",
            "headers",
            "expires",
        ] {
            assert!(!encoded.contains(forbidden));
        }
    }
}
