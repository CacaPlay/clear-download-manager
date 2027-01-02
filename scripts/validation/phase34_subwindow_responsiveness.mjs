import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '../..');
const read = (relative) => fs.readFileSync(path.join(root, relative), 'utf8');
const source = {
  lib: read('src-tauri/src/lib.rs'),
  process: read('src-tauri/src/app/process.rs'),
  capture: read('src-tauri/src/app/process/capture.rs'),
  state: read('src-tauri/src/app/state.rs'),
  playerWindow: read('src-tauri/src/windows/player.rs'),
  media: read('src-tauri/src/media/mod.rs'),
  resolver: read('src-tauri/src/media/resolver.rs'),
  extraction: read('src-tauri/src/media/extraction.rs'),
  playlist: read('src-tauri/src/media/playlist.rs'),
  mediaCommands: read('src-tauri/src/commands/media.rs'),
  runtime: read('app-ui/modules/runtime/index.js'),
  downloadCommands: read('src-tauri/src/commands/downloads.rs'),
  subwindows: read('src-tauri/src/subwindows.rs'),
  subwindowCommands: read('src-tauri/src/commands/subwindows.rs'),
  subwindowJs: read('app-ui/subwindow.js'),
  subwindowCss: read('app-ui/subwindow.css'),
  playerJs: read('app-ui/player/player.js')
};

// Inspect the actual finite-capture owner and cleanup functions rather than
// depending on the former helper's textual call order. Native runtime tests
// exercise cancellation, timeouts and inherited pipes on each platform.
const ownedCapture = source.process.slice(source.process.indexOf('pub(crate) fn command_output_with_timeout_cancelable_owned'));
const finiteCapture = source.capture.slice(source.capture.indexOf('pub(crate) fn capture_finite_command_output'), source.capture.indexOf('#[cfg(test)]\nmod tests'));
const captureTermination = source.capture.slice(source.capture.indexOf('fn terminate(&mut self) -> bool'), source.capture.indexOf('impl Drop for CapturedChild'));
const checks = [
  ['analysis commands are async', /pub\(crate\) async fn analyze_media_url[\s\S]*spawn_blocking/.test(source.mediaCommands)],
  ['HTTP inspection is async', /pub\(crate\) async fn inspect_download_url[\s\S]*spawn_blocking/.test(source.downloadCommands)],
  ['manager refreshes cold thumbnail fields periodically', /VISIBLE_FULL_SNAPSHOT_REFRESH_MS\s*=\s*5_000/.test(source.runtime) && /const fullSnapshotRefreshMs = managerVisible[\s\S]*needsFullSnapshot/.test(source.runtime)],
  ['single media analysis keeps playlist policy in current owners', /let likely_playlist\s*=/.test(source.resolver) && /run_analysis_attempt\([\s\S]*likely_playlist/.test(source.resolver) && /if likely_playlist[\s\S]*arg\("--flat-playlist"\)[\s\S]*arg\("--playlist-end"\)[\s\S]*else[\s\S]*arg\("--no-playlist"\)/.test(source.extraction) && /queue_playlist_selection/.test(source.playlist)],
  ['window analysis has an explicit owner operation', /analyze_media_url_with_session_for_window[\s\S]*window_label[\s\S]*current_window_operation/.test(source.mediaCommands)],
  ['owned external processes are registered and tree-killed',
    /capture_finite_command_output\([\s\S]*Some\(owner\) => register_window_process\(owner, pid\)/.test(ownedCapture)
    && /CapturedChild::spawn\(command, context\)\?[\s\S]*let _owner = register\(capture\.child\.id\(\)\)\?[\s\S]*pump_capture_pipe/.test(finiteCapture)
    && /Err\(error\) => \{\s*let reaped = capture\.terminate\(\)/.test(finiteCapture)
    && /command\.process_group\(0\)/.test(source.capture)
    && /if self\.identity_valid[\s\S]*libc::kill\(-pid, libc::SIGKILL\)/.test(captureTermination)
    && /if self\.assigned \{\s*self\.job\.terminate\(\)/.test(captureTermination)
    && /JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE/.test(source.capture)
    && /impl Drop for CapturedChild[\s\S]*self\.terminate\(\)/.test(source.capture)],
  ['owner cancellation has generation and late-work guards', /pub\(crate\) struct WindowOperation[\s\S]*generation:[\s\S]*closed:[\s\S]*window_operation_is_cancelled/.test(source.state)],
  ['preparation CloseRequested invalidates before native close', /WindowEvent::CloseRequested[\s\S]*invalidate_window_operation[\s\S]*WindowEvent::Destroyed/.test(source.subwindows)],
  ['player CloseRequested invalidates before native close', /build_media_player_window[\s\S]*WindowEvent::CloseRequested[\s\S]*invalidate_window_operation/.test(source.playerWindow)],
  ['all preparation windows expose native drag', /preparation_window_start_dragging/.test(source.subwindows) && /preparation_window_start_dragging/.test(source.subwindowCommands) && /preparation_window_start_dragging/.test(source.subwindowJs)],
  ['Player drag remains available during loading', /player_start_dragging/.test(source.playerJs) && /player_window_action/.test(source.playerJs)],
  ['preview has exactly one physical activation route', !source.subwindowJs.includes('node.onpointerup') && (source.subwindowJs.match(/node\.onclick = openMediaPreview/g) || []).length === 1],
  ['preview button geometry cannot translate on click', /\.preview-play\{[^}]*inset:0[^}]*margin:auto[^}]*transform:none/.test(source.subwindowCss)],
  ['content uses real vertical scrolling without global scaling', /\.content\{[^}]*overflow:auto/.test(source.subwindowCss) && !/transform\s*:\s*scale\s*\(/.test(source.subwindowCss)],
  ['compact multimedia uses natural rows, bounded thumbnails and fluid fields', /\.multimedia-grid\{height:auto;grid-template-rows:auto auto/.test(source.subwindowCss) && /grid-template-columns:clamp\(96px,20%,174px\) minmax\(0,1fr\)/.test(source.subwindowCss) && /\.media-fields\{display:grid;grid-template-columns:repeat\(3,minmax\(0,1fr\)\)/.test(source.subwindowCss) && /@media \(max-width:490px\)[\s\S]*?\.media-fields\{grid-template-columns:minmax\(0,1fr\)/.test(source.subwindowCss)],
  ['preparation titlebar no longer renders the C logo', /root\.querySelector\('\.app-dot'\)\?\.remove\(\)/.test(source.subwindowJs) && !source.subwindowCss.includes('.app-dot{')],
  ['generic source badge shows the host with a local link icon', /return \['http', host\.replace\(\/\^www\\\.\//.test(source.subwindowJs) && /icon\('link', 18\)/.test(source.subwindowJs) && !source.subwindowJs.includes('assets/platforms/')],
  ['media thumbnails remain 16:9', /\.media-thumb\{[^}]*aspect-ratio:16\/9/.test(source.subwindowCss)],
  ['playlist remains a two-column grid', /\.track-grid\{[^}]*grid-template-columns:1fr 1fr;/.test(source.subwindowCss)],
  ['HTTP keeps its two-zone layout', /\.http-layout\{[^}]*grid-template-columns:minmax\(0,1\.16fr\) minmax\(0,\.84fr\)/.test(source.subwindowCss)]
];

for (const [label, pass] of checks) {
  console.log(`${pass ? 'OK' : 'FAIL'}: ${label}`);
  assert.equal(pass, true, label);
}

console.log(`\nOK: subwindow responsiveness contracts validated (${checks.length} conditions).`);
