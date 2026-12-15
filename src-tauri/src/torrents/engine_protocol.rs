use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufRead, Read};

const MAX_EVENT_BYTES: usize = 64 * 1024;
const PROTOCOL_ERROR: &str = "torrent_engine_protocol_error";

#[derive(Serialize)]
pub(super) struct RunRequest<'a> {
    pub(super) protocol: u8,
    pub(super) source: &'a str,
    pub(super) source_kind: &'a str,
    pub(super) destination: &'a str,
    pub(super) resume_path: &'a str,
    pub(super) file_indices: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) file_priorities: Option<&'a BTreeMap<u32, u8>>,
    pub(super) download_limit: Option<u64>,
    pub(super) upload_limit: Option<u32>,
    pub(super) max_peers: Option<u32>,
    pub(super) seed_seconds: u64,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(super) enum EngineEvent {
    Progress {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        download_bps: u64,
        upload_bps: u64,
        peers: Option<u32>,
        seeders: Option<u32>,
        uploaded_bytes: Option<u64>,
        seeding: bool,
        piece_map: Option<String>,
        phase: Option<String>,
    },
    PriorityApplied {
        revision: u64,
    },
    Done,
    Stopped,
    // Do not present raw engine errors to the user; they can include secrets
    // (tracker passkeys) and invalid UTF-8 from filenames.
    Error,
}

pub(super) fn read_line(reader: &mut impl BufRead) -> Result<Option<Vec<u8>>, &'static str> {
    let mut bytes = Vec::new();
    let read = reader
        .take(MAX_EVENT_BYTES as u64 + 1)
        .read_until(b'\n', &mut bytes)
        .map_err(|_| PROTOCOL_ERROR)?;
    if read == 0 {
        return Ok(None);
    }
    if read > MAX_EVENT_BYTES || bytes.last() != Some(&b'\n') {
        return Err(PROTOCOL_ERROR);
    }
    Ok(Some(bytes))
}

pub(super) fn decode_line(bytes: &[u8]) -> Result<EngineEvent, &'static str> {
    let event = serde_json::from_slice(bytes).map_err(|_| PROTOCOL_ERROR)?;
    if let EngineEvent::Progress {
        downloaded_bytes,
        total_bytes,
        ..
    } = &event
    {
        if *downloaded_bytes > i64::MAX as u64
            || total_bytes.is_some_and(|total| total > i64::MAX as u64 || *downloaded_bytes > total)
        {
            return Err(PROTOCOL_ERROR);
        }
    }
    Ok(event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn preserves_unknown_metadata_and_decodes_transfer_metrics() {
        let sample = decode_line(br#"{"event":"progress","downloaded_bytes":0,"total_bytes":null,"download_bps":0,"upload_bps":0,"peers":3,"seeding":false}"#).unwrap();
        let EngineEvent::Progress {
            total_bytes,
            peers,
            uploaded_bytes,
            ..
        } = sample
        else {
            panic!("expected a progress event");
        };
        assert_eq!(total_bytes, None);
        assert_eq!(peers, Some(3));
        assert_eq!(uploaded_bytes, None);
    }

    #[test]
    fn rejects_oversized_unterminated_or_invalid_events() {
        let too_large = vec![b'a'; MAX_EVENT_BYTES + 1];
        assert!(read_line(&mut Cursor::new(too_large)).is_err());
        assert!(read_line(&mut Cursor::new(b"{")).is_err());
        assert!(decode_line(br#"{"event":"unexpected"}"#).is_err());
        assert!(decode_line(br#"{"event":"progress","downloaded_bytes":50,"total_bytes":40,"download_bps":0,"upload_bps":0,"seeding":false}"#).is_err());
    }

    #[test]
    fn detects_terminal_only_with_explicit_event() {
        let mut line = Cursor::new(b"{\"event\":\"done\"}\r\n");
        assert!(matches!(
            decode_line(&read_line(&mut line).unwrap().unwrap()),
            Ok(EngineEvent::Done)
        ));
        assert!(read_line(&mut line).unwrap().is_none());
        assert!(matches!(
            decode_line(br#"{"event":"stopped"}"#),
            Ok(EngineEvent::Stopped)
        ));
    }
}
