//! A single revocable, loopback-only lease for an approved local player file.
use ring::rand::{SecureRandom, SystemRandom};
use rustix::fs::{openat2, Mode, OFlags, ResolveFlags, CWD};
use std::{
    fs::File,
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    os::unix::fs::FileExt,
    path::{Component, Path},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const HEADER_LIMIT: usize = 8192;
const BUFFER_SIZE: usize = 32 * 1024;
const CLIENT_LIMIT: usize = 4;
static CLIENTS: AtomicUsize = AtomicUsize::new(0);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
pub(crate) enum PlayerScope {
    Job(i64),
    Playlist(i64),
}

static SESSION: Mutex<Session> = Mutex::new(Session {
    scope: None,
    serial: 0,
    lease: None,
});

struct Session {
    scope: Option<PlayerScope>,
    serial: u64,
    lease: Option<Lease>,
}

struct Lease(Arc<AtomicBool>);

impl Drop for Lease {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub(crate) fn set_scope(scope: Option<PlayerScope>) {
    if let Ok(mut state) = SESSION.lock() {
        state.scope = scope;
        state.serial = state.serial.wrapping_add(1);
        state.lease.take();
    }
}

pub(crate) struct Request {
    serial: u64,
    pub(crate) batch_id: Option<i64>,
}

// Isolated acceptance only: record classes, never file paths, addresses or tokens.
fn diagnostic(stage: &'static str, errno: Option<i32>) {
    #[cfg(debug_assertions)]
    if crate::is_test_edition() && std::env::var_os("CDM_MEDIA_E2E_NATIVE_DRIVER").is_some() {
        if let Some(errno) = errno {
            eprintln!("cdm-playback-ci stage={stage} errno={errno}");
        } else {
            eprintln!("cdm-playback-ci stage={stage}");
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = (stage, errno);
}

pub(crate) fn begin_request(job: i64) -> Result<Request, String> {
    let mut state = SESSION
        .lock()
        .map_err(|_| "No se pudo acceder al reproductor")?;
    let batch_id = match state.scope {
        Some(PlayerScope::Job(approved)) if approved == job => None,
        Some(PlayerScope::Playlist(batch)) => Some(batch),
        _ => {
            diagnostic("scope-denied", None);
            return Err("El archivo no pertenece a la selección del reproductor".into());
        }
    };
    state.serial = state.serial.wrapping_add(1);
    state.lease.take();
    Ok(Request {
        serial: state.serial,
        batch_id,
    })
}

struct Media {
    file: File,
    size: u64,
    mime: &'static str,
}

fn mime_for(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "mp3" => "audio/mpeg",
            "m4a" => "audio/mp4",
            "aac" => "audio/aac",
            "wav" => "audio/wav",
            "flac" => "audio/flac",
            "oga" | "ogg" => "audio/ogg",
            "opus" => "audio/ogg",
            "mp4" | "m4v" => "video/mp4",
            "webm" => "video/webm",
            "mkv" => "video/x-matroska",
            "ogv" => "video/ogg",
            "mov" => "video/quicktime",
            _ => return None,
        },
    )
}

fn open_media(path: &Path, destination: &Path) -> io::Result<Media> {
    let deny = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Archivo local no disponible",
        )
    };
    let mime = mime_for(path).ok_or_else(deny)?;
    if !destination.is_absolute()
        || !path.is_absolute()
        || destination == Path::new("/")
        || destination
            .components()
            .any(|part| part == Component::ParentDir)
    {
        return Err(deny());
    }
    let relative = path.strip_prefix(destination).map_err(|_| deny())?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(deny());
    }
    let root = openat2(
        CWD,
        destination,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
    )?;
    let handle = openat2(
        &root,
        relative,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
    )?;
    let file = File::from(handle);
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(deny());
    }
    Ok(Media {
        file,
        size: metadata.len(),
        mime,
    })
}

impl Request {
    pub(crate) fn publish(self, path: &Path, destination: &Path) -> Result<String, String> {
        let media = open_media(path, destination).map_err(|error| {
            diagnostic("file-open-denied", error.raw_os_error());
            "Archivo local no disponible"
        })?;
        let mut state = SESSION
            .lock()
            .map_err(|_| "No se pudo acceder al reproductor")?;
        if state.scope.is_none() || state.serial != self.serial {
            diagnostic("selection-replaced", None);
            return Err("La selección del reproductor cambió".into());
        }
        let (lease, url) = start_server(media).map_err(|error| {
            diagnostic("listener-failed", error.raw_os_error());
            "No se pudo iniciar el reproductor local"
        })?;
        state.lease = Some(lease);
        diagnostic("lease-ready", None);
        Ok(url)
    }
}

fn start_server(media: Media) -> io::Result<(Lease, String)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let host = listener.local_addr()?.to_string();
    let mut random = [0u8; 32];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| io::Error::other("entropy"))?;
    let mut target = String::with_capacity(65);
    target.push('/');
    use std::fmt::Write as _;
    for value in random {
        write!(&mut target, "{value:02x}").expect("writing to a String is infallible");
    }
    let url = format!("http://{host}{target}");
    let alive = Arc::new(AtomicBool::new(false));
    let lease = Lease(alive.clone());
    let media = Arc::new(media);
    let host = Arc::new(host);
    let target = Arc::new(target);
    thread::Builder::new()
        .name("cdm-local-media".into())
        .spawn(move || {
            while !alive.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((connection, peer)) if peer.ip().is_loopback() => {
                        if CLIENTS.fetch_add(1, Ordering::AcqRel) >= CLIENT_LIMIT {
                            CLIENTS.fetch_sub(1, Ordering::Release);
                            continue;
                        }
                        let claim = ClientClaim;
                        let revoked = alive.clone();
                        let m = media.clone();
                        let h = host.clone();
                        let t = target.clone();
                        // A failed thread spawn drops the captured claim.
                        let _ = thread::Builder::new()
                            .name("cdm-local-media-client".into())
                            .spawn(move || {
                                let _claim = claim;
                                let _ = serve(connection, &h, &t, &m, &revoked);
                            });
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => break,
                }
            }
        })?;
    Ok((lease, url))
}

struct ClientClaim;

impl Drop for ClientClaim {
    fn drop(&mut self) {
        CLIENTS.fetch_sub(1, Ordering::Release);
    }
}

fn range_bounds(value: &[u8], size: u64) -> Option<(u64, u64)> {
    let valid_integer = |s: &str| {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    let text = std::str::from_utf8(value).ok()?.strip_prefix("bytes=")?;
    let (left, right) = text.split_once('-')?;
    if left.is_empty() {
        let count = valid_integer(right)?.min(size);
        return (count > 0).then(|| (size - count, size - 1));
    }
    let start = valid_integer(left)?;
    let end = if right.is_empty() {
        size - 1
    } else {
        valid_integer(right)?.min(size - 1)
    };
    (start <= end).then_some((start, end))
}

fn reject(out: &mut TcpStream, reason: &str, size: Option<u64>) -> io::Result<()> {
    write!(out, "HTTP/1.1 {reason}\r\nConnection: close\r\nContent-Length: 0\r\nCache-Control: no-store\r\n")?;
    if let Some(size) = size {
        write!(out, "Content-Range: bytes */{size}\r\n")?;
    }
    write!(out, "\r\n")
}

fn serve(
    mut stream: TcpStream,
    host: &str,
    target: &str,
    media: &Media,
    revoked: &AtomicBool,
) -> io::Result<()> {
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let mut buf = [0u8; HEADER_LIMIT];
    let mut used = 0;
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let (head_only, requested) = loop {
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut req = httparse::Request::new(&mut headers);
        match req.parse(&buf[..used]) {
            Ok(httparse::Status::Complete(end)) => {
                if end != used || req.version != Some(1) || req.path != Some(target) {
                    return reject(&mut stream, "404 Not Found", None);
                }
                let mut saw_host = false;
                let mut range = None;
                for header in req.headers {
                    if header.name.eq_ignore_ascii_case("host") {
                        if saw_host || header.value != host.as_bytes() {
                            return reject(&mut stream, "404 Not Found", None);
                        }
                        saw_host = true;
                    } else if header.name.eq_ignore_ascii_case("range") {
                        if range.replace(header.value).is_some() {
                            return reject(
                                &mut stream,
                                "416 Range Not Satisfiable",
                                Some(media.size),
                            );
                        }
                    } else if header.name.eq_ignore_ascii_case("transfer-encoding")
                        || (header.name.eq_ignore_ascii_case("content-length")
                            && header.value != b"0")
                    {
                        return reject(&mut stream, "400 Bad Request", None);
                    }
                }
                if !saw_host || revoked.load(Ordering::Acquire) {
                    return reject(&mut stream, "404 Not Found", None);
                }
                let head = match req.method {
                    Some("GET") => false,
                    Some("HEAD") => true,
                    _ => return reject(&mut stream, "405 Method Not Allowed", None),
                };
                let bounds = match range {
                    Some(value) => match range_bounds(value, media.size) {
                        Some(bounds) => Some(bounds),
                        None => {
                            return reject(
                                &mut stream,
                                "416 Range Not Satisfiable",
                                Some(media.size),
                            )
                        }
                    },
                    None => None,
                };
                break (head, bounds);
            }
            Ok(httparse::Status::Partial) if used < buf.len() => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() || revoked.load(Ordering::Acquire) {
                    return Ok(());
                }
                stream.set_read_timeout(Some(remaining))?;
                let n = stream.read(&mut buf[used..])?;
                if n == 0 {
                    return Ok(());
                }
                used += n;
            }
            _ => return reject(&mut stream, "400 Bad Request", None),
        }
    };
    let (start, end) = requested.unwrap_or((0, media.size - 1));
    let status = if requested.is_some() {
        "206 Partial Content"
    } else {
        "200 OK"
    };
    if revoked.load(Ordering::Acquire) {
        return reject(&mut stream, "404 Not Found", None);
    }
    let length = end - start + 1;
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n",
        media.mime
    )?;
    if requested.is_some() {
        write!(
            stream,
            "Content-Range: bytes {start}-{end}/{}\r\n",
            media.size
        )?;
    }
    write!(stream, "\r\n")?;
    if head_only {
        return Ok(());
    }
    let mut output = [0u8; BUFFER_SIZE];
    let mut offset = start;
    let mut remaining = length;
    while remaining > 0 && !revoked.load(Ordering::Acquire) {
        let limit = (output.len() as u64).min(remaining) as usize;
        let read = media.file.read_at(&mut output[..limit], offset)?;
        if read == 0 || revoked.load(Ordering::Acquire) {
            break;
        }
        let mut sent = 0;
        while sent < read && !revoked.load(Ordering::Acquire) {
            let written = stream.write(&output[sent..read])?;
            if written == 0 {
                return Ok(());
            }
            sent += written;
        }
        offset += read as u64;
        remaining -= read as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_ranges_are_single_and_bounded() {
        assert_eq!(range_bounds(b"bytes=2-99", 7), Some((2, 6)));
        assert_eq!(range_bounds(b"bytes=3-", 7), Some((3, 6)));
        assert_eq!(range_bounds(b"bytes=-4", 7), Some((3, 6)));
        for invalid in [
            b"bytes=7-".as_slice(),
            b"bytes=3-2",
            b"bytes=-0",
            b"bytes=0-1,3-4",
            b"bytes=+1-2",
        ] {
            assert_eq!(range_bounds(invalid, 7), None);
        }
    }

    #[test]
    fn media_descriptor_rejects_symlinks_and_ignores_path_replacement() {
        use std::os::unix::fs::symlink;
        let base = tempfile::tempdir().unwrap();
        let approved = base.path().join("approved");
        std::fs::create_dir(&approved).unwrap();
        let outside = base.path().join("outside.mp3");
        std::fs::write(&outside, b"outside").unwrap();
        let media_path = approved.join("audio.mp3");
        symlink(&outside, &media_path).unwrap();
        assert!(open_media(&media_path, &approved).is_err());
        assert!(open_media(&outside, &approved).is_err());
        std::fs::remove_file(&media_path).unwrap();
        std::fs::write(&media_path, b"first").unwrap();
        let media = open_media(&media_path, &approved).unwrap();
        std::fs::remove_file(&media_path).unwrap();
        symlink(&outside, &media_path).unwrap();
        let mut out = [0; 5];
        assert_eq!(media.file.read_at(&mut out, 0).unwrap(), 5);
        assert_eq!(&out, b"first");
    }

    fn response(host: &str, method: &str, target: &str, host_header: &str, extra: &str) -> String {
        let mut client = TcpStream::connect(host).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write!(
            client,
            "{method} {target} HTTP/1.1\r\nHost: {host_header}\r\n{extra}\r\n"
        )
        .unwrap();
        let mut result = String::new();
        client.read_to_string(&mut result).unwrap();
        result
    }

    #[test]
    fn only_approved_window_job_bytes_are_served_and_revoked() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("audio.mp3");
        std::fs::write(&file, b"123456789").unwrap();
        set_scope(Some(PlayerScope::Job(42)));
        assert!(begin_request(17).is_err());
        let stale = begin_request(42).unwrap();
        let active = begin_request(42).unwrap();
        assert!(stale.publish(&file, base.path()).is_err());
        let url = active.publish(&file, base.path()).unwrap();
        let (host, token) = url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let route = format!("/{token}");
        assert!(response(host, "GET", "/outside", host, "").starts_with("HTTP/1.1 404"));
        assert!(response(host, "GET", &route, "example.invalid", "").starts_with("HTTP/1.1 404"));
        assert!(response(host, "HEAD", &route, host, "").ends_with("\r\n\r\n"));
        let bytes = response(host, "GET", &route, host, "Range: bytes=2-4\r\n");
        assert!(bytes.starts_with("HTTP/1.1 206"));
        assert!(bytes.contains("Content-Range: bytes 2-4/9\r\n"));
        assert!(bytes.ends_with("\r\n\r\n345"));
        set_scope(None);
        assert!(begin_request(42).is_err());
        let until = Instant::now() + Duration::from_secs(2);
        while TcpStream::connect(host).is_ok() {
            assert!(Instant::now() < until, "revoked listener remained open");
            thread::sleep(Duration::from_millis(20));
        }
        set_scope(Some(PlayerScope::Playlist(7)));
        assert_eq!(begin_request(42).unwrap().batch_id, Some(7));
        set_scope(None);
    }
}
