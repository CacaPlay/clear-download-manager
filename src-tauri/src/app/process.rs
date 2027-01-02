use std::{
    collections::HashMap,
    ffi::OsStr,
    process::{Command, Output},
    sync::{atomic::Ordering, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use crate::{kill_process_tree, register_window_process, WindowOperation};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExternalProcessKind {
    Aria2,
    HttpFallback,
    YtDlp,
    Ffmpeg,
    Ffprobe,
    Tagging,
}

pub(crate) type ExternalProcessRegistry =
    Arc<Mutex<HashMap<i64, HashMap<u32, ExternalProcessKind>>>>;

pub(crate) struct ExternalProcessGuard {
    registry: ExternalProcessRegistry,
    job_id: i64,
    pid: u32,
}

impl Drop for ExternalProcessGuard {
    fn drop(&mut self) {
        if let Ok(mut processes) = self.registry.lock() {
            if let Some(job_processes) = processes.get_mut(&self.job_id) {
                job_processes.remove(&self.pid);
                if job_processes.is_empty() {
                    processes.remove(&self.job_id);
                }
            }
        }
    }
}

pub(crate) fn register_external_process(
    registry: &ExternalProcessRegistry,
    job_id: i64,
    pid: u32,
    kind: ExternalProcessKind,
) -> Result<ExternalProcessGuard, String> {
    if pid == 0 {
        return Err("El proceso externo devolvió un PID inválido".into());
    }
    registry
        .lock()
        .map_err(|_| "No se pudo registrar el proceso externo".to_string())?
        .entry(job_id)
        .or_default()
        .insert(pid, kind);
    Ok(ExternalProcessGuard {
        registry: registry.clone(),
        job_id,
        pid,
    })
}

pub(crate) fn terminate_external_processes(registry: &ExternalProcessRegistry, job_id: i64) {
    let pids = registry
        .lock()
        .map(|processes| {
            processes
                .get(&job_id)
                .map(|job_processes| job_processes.keys().copied().collect::<Vec<_>>())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    for pid in pids {
        kill_process_tree(pid);
    }
}

pub(crate) fn external_processes_active(registry: &ExternalProcessRegistry, job_id: i64) -> bool {
    registry
        .lock()
        .map(|processes| processes.contains_key(&job_id))
        .unwrap_or(true)
}

pub(crate) fn wait_for_external_processes_idle(
    registry: &ExternalProcessRegistry,
    job_id: i64,
    timeout: Duration,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < timeout {
        if !external_processes_active(registry, job_id) {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    !external_processes_active(registry, job_id)
}

#[cfg(windows)]
pub(crate) fn background_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(not(windows))]
pub(crate) fn background_command(program: impl AsRef<OsStr>) -> Command {
    Command::new(program)
}

mod capture;
use capture::capture_finite_command_output;
pub(crate) use capture::CaptureLimits;

pub(crate) fn command_output_with_timeout(
    command: &mut Command,
    timeout: Duration,
    context: &str,
) -> Result<Output, String> {
    command_output_with_timeout_cancelable_owned(
        command,
        timeout,
        CaptureLimits::TOOL,
        context,
        || false,
        None,
    )
}

pub(crate) fn command_output_with_timeout_cancelable<F>(
    command: &mut Command,
    timeout: Duration,
    limits: CaptureLimits,
    context: &str,
    is_cancelled: F,
) -> Result<Output, String>
where
    F: Fn() -> bool,
{
    command_output_with_timeout_cancelable_owned(
        command,
        timeout,
        limits,
        context,
        is_cancelled,
        None,
    )
}

pub(crate) fn command_output_with_timeout_cancelable_owned<F>(
    command: &mut Command,
    timeout: Duration,
    limits: CaptureLimits,
    context: &str,
    is_cancelled: F,
    owner: Option<&Arc<WindowOperation>>,
) -> Result<Output, String>
where
    F: Fn() -> bool,
{
    capture_finite_command_output(
        command,
        Some(timeout),
        limits,
        context,
        || {
            if is_cancelled()
                || owner.is_some_and(|operation| operation.cancelled.load(Ordering::SeqCst))
            {
                Some(if owner.is_some() {
                    "preparation_cancelled"
                } else {
                    "search_cancelled"
                })
            } else {
                None
            }
        },
        |pid| match owner {
            Some(owner) => register_window_process(owner, pid)
                .map(Some)
                .map_err(|_| "preparation_cancelled".into()),
            None => Ok(None),
        },
    )
}

