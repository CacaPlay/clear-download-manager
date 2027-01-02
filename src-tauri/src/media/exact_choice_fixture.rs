//! Actual signed-runtime worker integration on authored synthetic media.
//! Built only in the isolated Windows QA test process; no production path.
use super::{
    exact_choice::{PreparationRegistry, RequestOwner, Scope},
    exact_choice_artifact::early_evidence,
    exact_choice_durable::{encode_exact_job, source_digest},
    MediaSessionOptions,
};
use rusqlite::Connection;
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, SystemTime},
};
use url::Url;

pub(crate) fn qa_exact_media_worker_fixture(
    root: &Path,
    fixture: &Path,
    manager: Arc<crate::components::ComponentManager>,
) {
    let data = Arc::new(HashMap::from([
        (
            "/fixture.mpd",
            (
                "application/dash+xml",
                fs::read(fixture.join("fixture.mpd")).unwrap(),
            ),
        ),
        (
            "/v.mp4",
            ("video/mp4", fs::read(fixture.join("v.mp4")).unwrap()),
        ),
        (
            "/a.m4a",
            ("audio/mp4", fs::read(fixture.join("a.m4a")).unwrap()),
        ),
    ]));
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let source = format!("http://{address}/fixture.mpd");
    // Existing debug-only acceptance allowlist; no raw runtime override,
    // and the real verified component manager is still required.
    std::env::set_var("CDM_MEDIA_E2E_ACCEPTANCE", "1");
    std::env::set_var(
        "CDM_MEDIA_E2E_URLS",
        format!("{source}|http://{address}/v.mp4|http://{address}/a.m4a"),
    );
    let running = Arc::new(AtomicBool::new(true));
    let requests = Arc::new(AtomicUsize::new(0));
    let thread_running = running.clone();
    let thread_requests = requests.clone();
    let server = thread::spawn(move || {
        while thread_running.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut socket, _)) => {
                    let _ = socket.set_read_timeout(Some(Duration::from_secs(3)));
                    let _ = socket.set_write_timeout(Some(Duration::from_secs(3)));
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while request.len() < 8192 && !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        match socket.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => request.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let request = String::from_utf8_lossy(&request);
                    let mut fields = request.split_whitespace();
                    let method = fields.next().unwrap_or("");
                    let target = fields.next().unwrap_or("");
                    if let Some((kind, bytes)) = data.get(target) {
                        thread_requests.fetch_add(1, Ordering::SeqCst);
                        let header=format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",bytes.len());
                        let _ = socket.write_all(header.as_bytes());
                        if method != "HEAD" {
                            let _ = socket.write_all(bytes);
                        }
                    } else {
                        let _=socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(_) => break,
            }
        }
    });
    let snapshot = manager.resolve_media_choice_snapshot().unwrap();
    crate::components::install_global(manager);
    let parsed = Url::parse(&source).unwrap();
    let session = MediaSessionOptions::default();
    let output = super::extraction::run_analysis_attempt(
        &snapshot.runtime.yt_dlp,
        &parsed,
        "",
        &session,
        false,
        "3",
        Duration::from_secs(20),
        snapshot.deno.as_deref(),
        snapshot.deno.as_deref(),
        || false,
    )
    .unwrap();
    assert!(
        output.status.success(),
        "synthetic metadata extraction failed"
    );
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    let evidence = early_evidence(
        &source,
        "",
        &json,
        snapshot.identity,
        SystemTime::now(),
        None,
    )
    .expect("exact pair in real synthetic metadata");
    assert_eq!(evidence.media_id, "fixture");
    let choice = evidence
        .choices
        .iter()
        .find(|choice| choice.mode == "video_mp4" && choice.height == 720 && choice.fps == Some(30))
        .unwrap()
        .clone();
    let owner = RequestOwner {
        window: "qa-fixture".into(),
        generation: 1,
        request: 1,
        source_digest: source_digest(&source),
        anonymous: true,
    };
    let scope = Scope {
        window: owner.window.clone(),
        generation: 1,
        request: 1,
        source_digest: owner.source_digest,
        runtime_digest: snapshot.identity,
        anonymous: true,
        media_id: evidence.media_id,
    };
    let mut registry = PreparationRegistry::default();
    assert!(registry.begin(owner.clone()));
    let token = registry
        .issue(&owner, scope, [42; 32], choice, 10, 100)
        .unwrap();
    let record = registry
        .redeem(&owner, token, snapshot.identity, 11)
        .unwrap();
    assert!(registry
        .redeem(&owner, token, snapshot.identity, 11)
        .is_none());
    let db_path = root.join("exact-jobs.sqlite");
    let connection = Connection::open(&db_path).unwrap();
    crate::db::migrate(&connection).unwrap();
    let destination = root.join("downloads");
    fs::create_dir_all(&destination).unwrap();
    let insert = |record: &super::exact_choice::DurableChoice, name: &str| {
        let encoded = encode_exact_job(record).unwrap();
        let selector = record.choice.selector().unwrap();
        super::queue::insert_media_job_rows(
            &connection,
            name,
            &source,
            "",
            &selector,
            &record.choice.mode,
            &destination,
            name.into(),
            true,
            Some(1.0),
            Some(&encoded),
        )
        .unwrap()
    };
    let run = |job_id| {
        super::download::worker::run_media_worker_inner(
            &db_path,
            &snapshot.runtime,
            Arc::new(Mutex::new(HashMap::new())),
            Arc::new(Mutex::new(HashMap::new())),
            job_id,
            // Strict job must not inherit this later global cookie preference.
            MediaSessionOptions {
                use_brave_cookies: true,
                cookies_path: None,
            },
        )
    };
    let job = insert(&record, "exact-success");
    run(job).expect("real strict worker must download and validate exact synthetic selection");
    let (status,progress,path):(String,f64,String)=connection.query_row(
        "SELECT j.status,j.progress,m.output_path FROM jobs j JOIN media_jobs m ON m.job_id=j.id WHERE j.id=?1",[job],
        |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
    assert_eq!(status, "completed");
    assert_eq!(progress, 100.0);
    assert!(Path::new(&path).is_file());
    let probe = crate::background_command(snapshot.runtime.ffmpeg_dir.join("ffprobe.exe"))
        .args(["-v", "error", "-show_streams", "-of", "json"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(probe.status.success());
    let probe: Value = serde_json::from_slice(&probe.stdout).unwrap();
    let streams = probe["streams"].as_array().unwrap();
    assert!(streams
        .iter()
        .any(|s| s["codec_type"] == "video" && s["height"] == 720 && s["r_frame_rate"] == "30/1"));
    assert!(streams.iter().any(|s| s["codec_type"] == "audio"));
    let mut changed = record.clone();
    changed.media_id = "different-fixture".into();
    let wrong = insert(&changed, "wrong-identity");
    assert!(run(wrong).is_err());
    changed = record.clone();
    changed.choice.video_id = "137".into();
    let wrong = insert(&changed, "wrong-format");
    assert!(run(wrong).is_err());
    changed = record.clone();
    changed.runtime_digest[0] ^= 1;
    let wrong = insert(&changed, "wrong-runtime");
    let before = requests.load(Ordering::SeqCst);
    assert!(run(wrong).is_err());
    assert_eq!(
        before,
        requests.load(Ordering::SeqCst),
        "runtime mismatch must never reach provider"
    );
    let completed: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM jobs WHERE status='completed'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(completed, 1);
    running.store(false, Ordering::SeqCst);
    server.join().unwrap();
    std::env::remove_var("CDM_MEDIA_E2E_ACCEPTANCE");
    std::env::remove_var("CDM_MEDIA_E2E_URLS");
    println!("REAL_QA_EXACT_WORKER_VERIFIED: native metadata->proof->durable job->worker->100%; 720p/30fps/A-V; wrong ID/format/runtime rejected");
}
