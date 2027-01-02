use std::process::Output;

// Both paths came from one verified MediaTools snapshot. Never resolve another
// Deno generation between validation and spawn. Preserve the legacy optional
// host Node fallback only when no managed JS runtime was declared.
fn enable_verified_analysis_runtime(
    command: &mut std::process::Command,
    verified_deno: Option<&std::path::Path>,
) {
    if let Some(path) = verified_deno {
        crate::enable_js_runtime_path(command, Some(path));
    } else {
        let isolated = crate::components::global()
            .is_some_and(|manager| manager.has_folder_session() || manager.speed_demo_active());
        crate::configure_yt_dlp_runtime(
            command,
            if isolated {
                None
            } else {
                crate::available_node_runtime()
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_analysis_attempt<F>(
    binary: &std::path::Path,
    parsed: &Url,
    extractor_args: &str,
    session: &MediaSessionOptions,
    likely_playlist: bool,
    socket_timeout: &str,
    analysis_timeout: Duration,
    signed_fixture_deno: Option<&std::path::Path>,
    verified_deno: Option<&std::path::Path>,
    should_cancel: F,
) -> Result<Output, String>
where
    F: Fn() -> bool,
{
    let mut command = background_command(binary);
    if let Some(deno) = signed_fixture_deno {
        // Private test fixture: no host runtime lookup, plugin or remote JS.
        command
            .args(["--no-js-runtimes", "--no-plugin-dirs"])
            .arg("--js-runtimes")
            .arg(format!("deno:{}", deno.display()))
            .env_remove("PYTHONPATH")
            .env_remove("PYTHONHOME");
    } else {
        enable_verified_analysis_runtime(&mut command, verified_deno);
    }
    configure_extractor_attempt(&mut command, parsed, extractor_args);
    configure_session_arguments(&mut command, session);
    command
        .arg("--ignore-config")
        .arg("--dump-single-json")
        .arg("--skip-download")
        .arg("--no-warnings")
        .arg("--socket-timeout")
        .arg(socket_timeout)
        .arg("--retries")
        .arg("1")
        .arg("--extractor-retries")
        .arg("1");
    if likely_playlist {
        command
            .arg("--flat-playlist")
            .arg("--playlist-end")
            .arg((super::MAX_PLAYLIST_ITEMS + 1).to_string());
    } else {
        command.arg("--no-playlist");
    }
    command.arg(parsed.as_str());
    if should_cancel() {
        return Err("preparation_cancelled".into());
    }
    command_output_with_timeout_cancelable_owned(
        &mut command,
        analysis_timeout,
        if likely_playlist {
            CaptureLimits::PLAYLIST
        } else {
            CaptureLimits::MEDIA
        },
        "el análisis multimedia",
        should_cancel,
        None,
    )
}

pub(super) fn run_tiktok_embed_attempt<F>(
    binary: &std::path::Path,
    embed_source: &str,
    session: &MediaSessionOptions,
    timeout: Duration,
    socket_timeout: &str,
    retries: &str,
    verified_deno: Option<Option<&std::path::Path>>,
    should_cancel: F,
) -> Result<Output, String>
where
    F: Fn() -> bool,
{
    let mut command = background_command(binary);
    match verified_deno {
        Some(path) => enable_verified_analysis_runtime(&mut command, path),
        None => enable_available_js_runtime(&mut command),
    }
    let embed_parsed = Url::parse(embed_source).map_err(|_| "URL de embed inválida".to_string())?;
    configure_extractor_attempt(&mut command, &embed_parsed, "");
    configure_session_arguments(&mut command, session);
    command
        .arg("--ignore-config")
        .arg("--dump-single-json")
        .arg("--skip-download")
        .arg("--no-playlist")
        .arg("--no-warnings")
        .arg("--socket-timeout")
        .arg(socket_timeout)
        .arg("--retries")
        .arg(retries)
        .arg("--extractor-retries")
        .arg(retries)
        .arg(embed_source);
    if should_cancel() {
        return Err("preparation_cancelled".into());
    }
    command_output_with_timeout_cancelable_owned(
        &mut command,
        timeout,
        CaptureLimits::MEDIA,
        "el análisis multimedia alternativo",
        should_cancel,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_preview_attempt(
    binary: &std::path::Path,
    parsed: &Url,
    extractor_args: &str,
    socket_timeout: &str,
    retries: &str,
    extractor_retries: &str,
    timeout_seconds: u64,
    operation: Option<&Arc<WindowOperation>>,
) -> Result<Output, String> {
    let mut command = background_command(binary);
    enable_available_js_runtime(&mut command);
    configure_extractor_attempt(&mut command, parsed, extractor_args);
    command
        .arg("--ignore-config")
        .arg("--dump-single-json")
        .arg("--skip-download")
        .arg("--no-warnings")
        .arg("--no-playlist")
        .arg("--socket-timeout")
        .arg(socket_timeout)
        .arg("--retries")
        .arg(retries)
        .arg("--extractor-retries")
        .arg(extractor_retries)
        .arg("--format")
        .arg(preview_format_selector(parsed))
        .arg(parsed.as_str());
    command_output_with_timeout_cancelable_owned(
        &mut command,
        Duration::from_secs(timeout_seconds),
        CaptureLimits::MEDIA,
        "la vista previa multimedia",
        || false,
        operation,
    )
}
// Pinterest often omits codec labels on its downloadable MP4 despite
// providing the video. Only try that direct MP4 after the usual known tracks.
fn preview_format_selector(parsed: &Url) -> String {
    let mut selector = String::from(
        "bestvideo[ext=mp4][vcodec^=avc1][protocol^=http]+bestaudio[ext=m4a][protocol^=http]/bestvideo[ext=mp4][protocol^=http]+bestaudio[protocol^=http]/bestvideo[ext=mp4][vcodec^=avc1][protocol^=http]+bestaudio[protocol^=http]/best[ext=mp4][protocol^=http][vcodec!=none][acodec!=none]/best[ext=webm][protocol^=http][vcodec!=none][acodec!=none]/best[protocol^=http][vcodec!=none][acodec!=none]",
    );
    if media_host_is(parsed, "pinterest.com") || media_host_is(parsed, "pin.it") {
        selector
            .push_str("/best*[ext=mp4][protocol^=http][height>0][vcodec!=?none][has_drm!=?true]");
    }
    selector
}

use std::sync::Arc;
use std::time::Duration;

use url::Url;

use super::{
    configure_extractor_attempt, configure_session_arguments, media_host_is, MediaSessionOptions,
};
use crate::{
    background_command, command_output_with_timeout_cancelable_owned, enable_available_js_runtime,
    CaptureLimits, WindowOperation,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlabelled_mp4_is_only_a_last_resort_for_pinterest_preview() {
        let generic =
            preview_format_selector(&Url::parse("https://www.youtube.com/watch?v=123").unwrap());
        for url in ["https://www.pinterest.com/pin/123", "https://pin.it/abc"] {
            let pinterest = preview_format_selector(&Url::parse(url).unwrap());
            assert!(pinterest.starts_with(&generic));
            assert!(pinterest.ends_with(
                "/best*[ext=mp4][protocol^=http][height>0][vcodec!=?none][has_drm!=?true]"
            ));
        }
        assert!(!generic.contains("vcodec!=?none"));
    }
}
