use std::{
    io::{self, Read},
    process::{Child, Command, ExitStatus, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

// These are independent limits for each captured stream. A flat playlist may
// contain up to MAX_PLAYLIST_ITEMS + 1 entries while the resolver detects the
// limit, so its JSON budget is larger than a single media item or search.
#[derive(Clone, Copy)]
pub(crate) struct CaptureLimits {
    stdout: usize,
    stderr: usize,
}

impl CaptureLimits {
    const MIB: usize = 1024 * 1024;
    pub(crate) const PLAYLIST: Self = Self {
        stdout: 64 * Self::MIB,
        stderr: 2 * Self::MIB,
    };
    pub(crate) const MEDIA: Self = Self {
        stdout: 32 * Self::MIB,
        stderr: 2 * Self::MIB,
    };
    pub(crate) const TOOL: Self = Self {
        stdout: 8 * Self::MIB,
        stderr: 2 * Self::MIB,
    };
}

const CAPTURE_CHUNK: usize = 64 * 1024;
const CAPTURE_POLL: Duration = Duration::from_millis(10);
const PIPE_DRAIN_GRACE: Duration = Duration::from_secs(2);
const CAPTURE_REAP_GRACE: Duration = Duration::from_secs(2);

struct CapturedChild {
    child: Child,
    status: Option<ExitStatus>,
    // On Linux the leader stays unreaped while pipe EOF is outstanding. This
    // prevents its process-group ID from being recycled before cancellation.
    identity_valid: bool,
    cleanup_attempted: bool,
    #[cfg(windows)]
    job: CaptureJob,
    #[cfg(windows)]
    assigned: bool,
}

#[cfg(windows)]
struct CaptureJob(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl CaptureJob {
    fn new() -> io::Result<Self> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        // Anonymous, non-inheritable job handle, with a policy limited to this
        // capture. No ambient PID lookup or globally configured job is used.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreateJobObjectW returned a live handle owned by this call.
        let handle = unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(handle) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the handle and initialized, correctly sized limits are live.
        if unsafe {
            SetInformationJobObject(
                handle.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    fn assign(&self, child: &Child) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        // SAFETY: both handles are live and borrowed from owned objects.
        if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn terminate(&self) {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        // SAFETY: this is only the private job for the capture, not a PID or
        // a shared job. Closing the last handle is the second cleanup path.
        let _ = unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }
}

impl CapturedChild {
    fn spawn(command: &mut Command, context: &str) -> Result<Self, String> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        let job = CaptureJob::new()
            .map_err(|_| format!("No se pudo aislar el proceso de {context}"))?;
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = command
            .spawn()
            .map_err(|error| format!("No se pudo iniciar {context}: {error}"))?;
        let capture = Self {
            child,
            status: None,
            identity_valid: true,
            cleanup_attempted: false,
            #[cfg(windows)]
            job,
            #[cfg(windows)]
            assigned: false,
        };
        #[cfg(windows)]
        let mut capture = capture;
        #[cfg(windows)]
        {
            // A trusted tool may exit (e.g. --version) before assignment. If
            // it is still running and assignment fails, do not continue.
            // Assignment is after std::process::Command::spawn; this does not
            // claim isolation of descendants created before assignment.
            if capture.job.assign(&capture.child).is_ok() {
                capture.assigned = true;
            } else if !capture.observe_exit()? {
                return Err(format!("No se pudo aislar el proceso de {context}"));
            }
        }
        Ok(capture)
    }

    // Keep the child identity until both pipes close; observe (but do not
    // reap) Linux exits to distinguish a finished parent from orphaned pipes.
    fn observe_exit(&mut self) -> Result<bool, String> {
        if self.status.is_some() {
            return Ok(true);
        }
        #[cfg(target_os = "linux")]
        {
            // SAFETY: zero-initialized siginfo_t is suitable for waitid;
            // this call only observes our positive, unreaped child PID.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    self.child.id() as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if result == 0 {
                return Ok(unsafe { info.si_pid() } != 0);
            }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok(false);
            }
            // If another waiter has reaped this unexpected child (ECHILD),
            // never send a signal to the numeric PID or its process group.
            if error.raw_os_error() == Some(libc::ECHILD) {
                self.identity_valid = false;
            }
            Err("No se pudo observar el proceso externo".into())
        }
        #[cfg(not(target_os = "linux"))]
        self.poll_status()
    }

    fn poll_status(&mut self) -> Result<bool, String> {
        if self.status.is_some() {
            return Ok(true);
        }
        match self.child.try_wait() {
            Ok(Some(status)) => {
                self.status = Some(status);
                self.identity_valid = false;
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(error) => {
                #[cfg(unix)]
                if error.raw_os_error() == Some(libc::ECHILD) {
                    self.identity_valid = false;
                }
                let _ = error;
                Err("No se pudo esperar el proceso externo".into())
            }
        }
    }

    fn terminate(&mut self) -> bool {
        if self.cleanup_attempted {
            return self.status.is_some();
        }
        self.cleanup_attempted = true;
        #[cfg(windows)]
        if self.assigned {
            self.job.terminate();
        }
        #[cfg(unix)]
        if self.identity_valid {
            // SAFETY: process_group(0) above creates a fresh group whose
            // leader is still our unreaped child; do not signal after reap.
            let pid = self.child.id() as libc::pid_t;
            if pid > 0 {
                let _ = unsafe { libc::kill(-pid, libc::SIGKILL) };
            }
        }
        if self.identity_valid {
            let _ = self.child.kill();
        }
        // Never wait unboundedly after failure. No blocked reader threads
        // survive this return; pipe handles are dropped by the caller.
        let started = Instant::now();
        while self.identity_valid && started.elapsed() < CAPTURE_REAP_GRACE {
            if self.poll_status().unwrap_or(true) {
                break;
            }
            thread::sleep(CAPTURE_POLL);
        }
        self.status.is_some()
    }
}

impl Drop for CapturedChild {
    fn drop(&mut self) {
        if self.status.is_none() && self.identity_valid && !self.cleanup_attempted {
            let _ = self.terminate();
        }
    }
}

#[cfg(windows)]
trait CapturePipe: Read + std::os::windows::io::AsRawHandle {}
#[cfg(windows)]
impl<T: Read + std::os::windows::io::AsRawHandle> CapturePipe for T {}

#[cfg(unix)]
trait CapturePipe: Read + std::os::fd::AsRawFd {}
#[cfg(unix)]
impl<T: Read + std::os::fd::AsRawFd> CapturePipe for T {}

#[cfg(unix)]
fn prepare_capture_pipe<P: CapturePipe>(pipe: &P) -> io::Result<()> {
    // SAFETY: the descriptor belongs to a live pipe; flags are preserved.
    let flags = unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn prepare_capture_pipe<P: CapturePipe>(_pipe: &P) -> io::Result<()> {
    // std's Windows Stdio::piped creates asynchronous parent handles. There
    // is no second reader issuing pending I/O on these handles.
    Ok(())
}

enum PipeRead {
    Pending,
    Eof,
    Bytes(usize),
}

#[cfg(windows)]
fn read_capture_pipe<P: CapturePipe>(pipe: &mut P, buffer: &mut [u8]) -> io::Result<PipeRead> {
    use windows_sys::Win32::Foundation::ERROR_BROKEN_PIPE;
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut available = 0u32;
    // SAFETY: std owns a live, asynchronous read handle. Peek does not
    // consume bytes, and this is its only reader. Do not issue a read of
    // more than is available; an inherited empty pipe cannot block us.
    if unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut available,
            std::ptr::null_mut(),
        )
    } == 0
    {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
            return Ok(PipeRead::Eof);
        }
        return Err(error);
    }
    if available == 0 {
        return Ok(PipeRead::Pending);
    }
    let count = buffer.len().min(available as usize);
    classify_pipe_read(pipe.read(&mut buffer[..count]))
}

#[cfg(unix)]
fn read_capture_pipe<P: CapturePipe>(pipe: &mut P, buffer: &mut [u8]) -> io::Result<PipeRead> {
    classify_pipe_read(pipe.read(buffer))
}

fn classify_pipe_read(result: io::Result<usize>) -> io::Result<PipeRead> {
    match result {
        Ok(0) => Ok(PipeRead::Eof),
        Ok(count) => Ok(PipeRead::Bytes(count)),
        Err(error)
            if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) =>
        {
            Ok(PipeRead::Pending)
        }
        Err(error) => Err(error),
    }
}

fn append_capture_bytes(
    bytes: &mut Vec<u8>,
    chunk: &[u8],
    limit: usize,
    stream: &str,
    context: &str,
) -> Result<(), String> {
    let required = bytes
        .len()
        .checked_add(chunk.len())
        .filter(|required| *required <= limit)
        .ok_or_else(|| format!("{context} superó el límite de {stream} ({limit} bytes)"))?;
    if required > bytes.capacity() {
        // Grow geometrically but never deliberately request more than the
        // stream's budget. Failure is an error, not a partial valid JSON.
        let capacity = required.max(bytes.capacity().saturating_mul(2)).min(limit);
        bytes
            .try_reserve_exact(capacity - bytes.len())
            .map_err(|_| format!("No se pudo reservar memoria para {context}"))?;
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

fn pump_capture_pipe<P: CapturePipe>(
    pipe: &mut Option<P>,
    bytes: &mut Vec<u8>,
    limit: usize,
    stream: &str,
    context: &str,
    buffer: &mut [u8],
) -> Result<bool, String> {
    let Some(reader) = pipe.as_mut() else {
        return Ok(false);
    };
    match read_capture_pipe(reader, buffer)
        .map_err(|_| format!("No se pudo leer {stream} de {context}"))?
    {
        PipeRead::Pending => Ok(false),
        PipeRead::Eof => {
            *pipe = None;
            Ok(true)
        }
        PipeRead::Bytes(count) => {
            append_capture_bytes(bytes, &buffer[..count], limit, stream, context)?;
            Ok(true)
        }
    }
}

/// Finite capture for preparation, search, refresh and short runtime probes.
/// No read_to_end, reader threads, detached waits or partial-success output.
/// The window operation registration stays live through cleanup.
pub(crate) fn capture_finite_command_output<F, R, G>(
    command: &mut Command,
    timeout: Option<Duration>,
    limits: CaptureLimits,
    context: &str,
    cancelled: F,
    register: R,
) -> Result<Output, String>
where
    F: Fn() -> Option<&'static str>,
    R: FnOnce(u32) -> Result<G, String>,
{
    if let Some(reason) = cancelled() {
        return Err(reason.into());
    }
    let started = Instant::now();
    let mut capture = CapturedChild::spawn(command, context)?;
    let _owner = register(capture.child.id())?;
    // Scope pipe handles to the result before terminating the process. A
    // retained writer cannot pin a thread or hold shutdown through join().
    let result = (|| {
        let mut stdout = capture.child.stdout.take();
        let mut stderr = capture.child.stderr.take();
        prepare_capture_pipe(
            stdout
                .as_ref()
                .ok_or_else(|| format!("No se pudo leer la salida de {context}"))?,
        )
        .map_err(|_| format!("No se pudo preparar la salida de {context}"))?;
        prepare_capture_pipe(
            stderr
                .as_ref()
                .ok_or_else(|| format!("No se pudo leer el diagnóstico de {context}"))?,
        )
        .map_err(|_| format!("No se pudo preparar el diagnóstico de {context}"))?;
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut buffer = [0u8; CAPTURE_CHUNK];
        let mut exited = None;
        loop {
            if let Some(reason) = cancelled() {
                return Err(reason.into());
            }
            let out_read = pump_capture_pipe(
                &mut stdout,
                &mut out,
                limits.stdout,
                "salida",
                context,
                &mut buffer,
            )?;
            let err_read = pump_capture_pipe(
                &mut stderr,
                &mut err,
                limits.stderr,
                "diagnóstico",
                context,
                &mut buffer,
            )?;
            if exited.is_none() && capture.observe_exit()? {
                exited = Some(Instant::now());
            }
            if stdout.is_none() && stderr.is_none() && exited.is_some() && capture.poll_status()? {
                return Ok(Output {
                    status: capture.status.expect("poll_status reported exit"),
                    stdout: out,
                    stderr: err,
                });
            }
            if exited.is_some_and(|exit| exit.elapsed() >= PIPE_DRAIN_GRACE) {
                return Err(format!(
                    "{context} terminó sin cerrar sus canales de salida"
                ));
            }
            if timeout.is_some_and(|timeout| started.elapsed() >= timeout) {
                return Err(format!(
                    "{context} tardó demasiado y se canceló para evitar una carga infinita"
                ));
            }
            // Fairness: always poll both streams and the deadline, even
            // when one stream continuously produces bytes.
            if !out_read && !err_read {
                thread::sleep(CAPTURE_POLL);
            }
        }
    })();
    match result {
        Ok(output) => Ok(output),
        Err(error) => {
            let reaped = capture.terminate();
            // Preserve the exact cancellation sentinel expected by the
            // frontend/resolver. Other failures report a reap that could
            // not be confirmed; no successful output can escape here.
            if !reaped
                && !matches!(error.as_str(), "search_cancelled" | "preparation_cancelled")
            {
                return Err(format!(
                    "{error}; no se confirmó la terminación del proceso externo"
                ));
            }
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::background_command;
    use super::*;
    use std::io::Write;

    const FIXTURE_ENV: &str = "CDM_TEST_FINITE_CAPTURE_CHILD";
    const FIXTURE_PATH_ENV: &str = "CDM_TEST_FINITE_CAPTURE_PATH";

    fn fixture_command(mode: &str) -> Command {
        let mut command = background_command(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "app::process::capture::tests::finite_capture_child_fixture",
                "--nocapture",
            ])
            .env(FIXTURE_ENV, mode)
            .stdin(Stdio::null());
        command
    }

    // A subprocess running exactly this test exercises the real OS pipe
    // boundary. No external binary, provider or media is needed.
    #[test]
    fn finite_capture_child_fixture() {
        let Ok(mode) = std::env::var(FIXTURE_ENV) else {
            return;
        };
        match mode.as_str() {
            "normal" => {
                std::io::stdout().write_all(b"CDM_CAPTURE_OK").unwrap();
                std::io::stderr().write_all(b"CDM_DIAGNOSTIC_OK").unwrap();
            }
            "stdout-overflow" | "stderr-overflow" => {
                let block = [b'x'; 64 * 1024];
                for _ in 0..16 {
                    // If the receiver closes the pipe at its budget, stop
                    // without attempting to print a panic onto that pipe.
                    let write = if mode == "stdout-overflow" {
                        std::io::stdout().write_all(&block)
                    } else {
                        std::io::stderr().write_all(&block)
                    };
                    if write.is_err() {
                        std::process::exit(17);
                    }
                }
            }
            "playlist" => {
                let payload = "x".repeat(12 * 1024);
                let json = serde_json::json!({
                    "entries": (0..1000).map(|id| serde_json::json!({
                        "id": id.to_string(),
                        "title": format!("Synthetic title {id}"),
                        "description": &payload,
                    })).collect::<Vec<_>>()
                });
                let mut out = std::io::stdout().lock();
                out.write_all(b"\nCDM_JSON_START\n").unwrap();
                serde_json::to_writer(&mut out, &json).unwrap();
                out.write_all(b"\n").unwrap();
                out.flush().unwrap();
                // Keep harness diagnostics out of the synthetic JSON.
                std::process::exit(0);
            }
            "hold" => {
                thread::sleep(Duration::from_secs(5));
            }
            "inherit" => {
                let path = std::env::var_os(FIXTURE_PATH_ENV).unwrap();
                // Allow the Windows capture to assign the trusted parent
                // to its private job before it spawns a child.
                thread::sleep(Duration::from_millis(300));
                fixture_command("hold-inherited")
                    .env(FIXTURE_PATH_ENV, path)
                    .stdout(Stdio::inherit())
                    .stderr(Stdio::inherit())
                    .spawn()
                    .unwrap();
                // Exit while a descendant still retains the output pipes.
                std::process::exit(0);
            }
            "hold-inherited" => {
                let directory =
                    std::path::PathBuf::from(std::env::var_os(FIXTURE_PATH_ENV).unwrap());
                std::fs::write(directory.join("started"), b"ready").unwrap();
                thread::sleep(Duration::from_secs(8));
                std::fs::write(directory.join("survived"), b"unexpected").unwrap();
            }
            _ => panic!("unexpected capture fixture"),
        }
    }

    fn capture_fixture(
        command: &mut Command,
        limits: CaptureLimits,
        timeout: Duration,
    ) -> Result<Output, String> {
        capture_finite_command_output(
            command,
            Some(timeout),
            limits,
            "captura sintética",
            || None,
            |_| Ok(()),
        )
    }

    #[test]
    fn captured_output_preserves_both_streams() {
        let output = capture_fixture(
            &mut fixture_command("normal"),
            CaptureLimits::TOOL,
            Duration::from_secs(10),
        )
        .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("CDM_CAPTURE_OK"));
        assert!(String::from_utf8_lossy(&output.stderr).contains("CDM_DIAGNOSTIC_OK"));
    }

    #[test]
    fn capture_rejects_stdout_and_stderr_overflow_without_partial_success() {
        let limits = CaptureLimits {
            stdout: 32 * 1024,
            stderr: 32 * 1024,
        };
        for (mode, stream) in [
            ("stdout-overflow", "salida"),
            ("stderr-overflow", "diagnóstico"),
        ] {
            let error = capture_fixture(
                &mut fixture_command(mode),
                limits,
                Duration::from_secs(10),
            )
            .unwrap_err();
            assert!(
                error.contains(&format!("superó el límite de {stream}")),
                "{error}"
            );
            assert!(!error.contains("xxxxxxxx"));
        }
    }

    #[test]
    fn capture_budget_is_inclusive_and_does_not_truncate() {
        let mut bytes = Vec::new();
        append_capture_bytes(&mut bytes, b"abcd", 4, "salida", "fixture").unwrap();
        let error = append_capture_bytes(&mut bytes, b"e", 4, "salida", "fixture").unwrap_err();
        assert!(error.contains("4 bytes"));
        assert_eq!(bytes, b"abcd");
    }

    #[test]
    fn legitimate_large_flat_playlist_fits_explicit_playlist_budget() {
        let output = capture_fixture(
            &mut fixture_command("playlist"),
            CaptureLimits::PLAYLIST,
            Duration::from_secs(20),
        )
        .unwrap();
        assert!(output.status.success());
        assert!(output.stdout.len() > CaptureLimits::TOOL.stdout);
        let marker = b"\nCDM_JSON_START\n";
        let start = output
            .stdout
            .windows(marker.len())
            .position(|bytes| bytes == marker)
            .unwrap()
            + marker.len();
        let parsed: serde_json::Value = serde_json::from_slice(&output.stdout[start..]).unwrap();
        assert_eq!(parsed["entries"].as_array().unwrap().len(), 1000);
    }

    #[test]
    fn capture_honors_cancellation_while_both_pipes_are_idle() {
        let started = Instant::now();
        let result = capture_finite_command_output(
            &mut fixture_command("hold"),
            Some(Duration::from_secs(10)),
            CaptureLimits::TOOL,
            "captura sintética",
            || (started.elapsed() >= Duration::from_millis(200)).then_some("search_cancelled"),
            |_| Ok(()),
        );
        assert_eq!(result.unwrap_err(), "search_cancelled");
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn capture_honors_timeout_while_both_pipes_are_idle() {
        let started = Instant::now();
        let result = capture_fixture(
            &mut fixture_command("hold"),
            CaptureLimits::TOOL,
            Duration::from_millis(250),
        );
        assert!(result.unwrap_err().contains("tardó demasiado"));
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn parent_exit_with_inherited_pipes_is_bounded_and_cleans_the_fixture_child() {
        let directory = tempfile::tempdir().unwrap();
        let mut command = fixture_command("inherit");
        command.env(FIXTURE_PATH_ENV, directory.path());
        let started = Instant::now();
        let result = capture_fixture(&mut command, CaptureLimits::TOOL, Duration::from_secs(15));
        assert!(result
            .unwrap_err()
            .contains("terminó sin cerrar sus canales de salida"));
        assert!(directory.path().join("started").exists());
        assert!(started.elapsed() < Duration::from_secs(7));
        // If the descendant merely became detached instead of being killed,
        // this marker will appear. The fixture self-terminates after 8 s
        // even if the cleanup regresses.
        thread::sleep(Duration::from_secs(8));
        assert!(!directory.path().join("survived").exists());
    }
}
