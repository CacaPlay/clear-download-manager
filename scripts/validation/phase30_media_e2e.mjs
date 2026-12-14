import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { startLinuxNativePlayer } from './linux-native-player.mjs';

const root = process.cwd();
const linux = process.platform === 'linux';
const linuxBinary = process.env.CDM_MEDIA_E2E_APP_BINARY;
const linuxRuntime = process.env.CDM_MEDIA_E2E_RUNTIME_DIR;
const nativeDriver = linux ? process.env.CDM_MEDIA_E2E_NATIVE_DRIVER : null;
if (linux && (!linuxBinary || !linuxRuntime || !process.env.DISPLAY)) {
  throw new Error('Linux media acceptance needs an installed Test executable, native runtime directory and a graphical DISPLAY.');
}
const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'cdm-media-e2e-'));
const fixtureRoot = path.join(tempRoot, 'fixtures');
const dataRoot = path.join(tempRoot, 'data');
const dataDir = linux
  ? path.join(dataRoot, 'lat.cacaplay.cacatools.downloadmanager.test')
  : dataRoot;
const downloadsDir = path.join(tempRoot, 'downloads');
const reportPath = path.join(tempRoot, 'media-e2e.json');
const runtimeDir = linux ? linuxRuntime : path.join(root, 'src-tauri', 'resources', 'bin');
const ffmpeg = path.join(runtimeDir, linux ? 'ffmpeg' : 'ffmpeg.exe');
const ffprobe = path.join(runtimeDir, linux ? 'ffprobe' : 'ffprobe.exe');
fs.mkdirSync(fixtureRoot, { recursive: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.mkdirSync(downloadsDir, { recursive: true });

function generateFixture(output, color, frequency) {
  const width = 320;
  const height = 180;
  const framesPerSecond = 25;
  const seconds = 6;
  const frameBytes = width * height * 3;
  const video = Buffer.alloc(frameBytes * framesPerSecond * seconds);
  const palette = {
    blue: [24, 72, 220],
    green: [32, 190, 80],
    red: [220, 32, 32]
  }[color];
  if (!palette) throw new Error(`Unsupported fixture color: ${color}`);
  for (let offset = 0; offset < video.length; offset += 3) {
    video[offset] = palette[0];
    video[offset + 1] = palette[1];
    video[offset + 2] = palette[2];
  }

  const sampleRate = 44100;
  const samples = sampleRate * seconds;
  const audio = Buffer.alloc(samples * 2);
  for (let index = 0; index < samples; index += 1) {
    const value = Math.round(Math.sin(2 * Math.PI * frequency * index / sampleRate) * 12000);
    audio.writeInt16LE(value, index * 2);
  }

  const stem = path.parse(output).name;
  const rawVideo = path.join(fixtureRoot, `${stem}.rgb24`);
  const rawAudio = path.join(fixtureRoot, `${stem}.pcm`);
  fs.writeFileSync(rawVideo, video);
  fs.writeFileSync(rawAudio, audio);
  const result = spawnSync(ffmpeg, [
    '-hide_banner', '-loglevel', 'error', '-y',
    '-f', 'rawvideo', '-pixel_format', 'rgb24', '-video_size', `${width}x${height}`,
    '-framerate', String(framesPerSecond), '-i', rawVideo,
    '-f', 's16le', '-ar', String(sampleRate), '-ac', '1', '-i', rawAudio,
    '-t', String(seconds), '-c:v', 'libx264', '-preset', 'ultrafast',
    '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-shortest', output
  ], { encoding: 'utf8', maxBuffer: 4 * 1024 * 1024 });
  if (result.status !== 0) throw new Error(result.stderr || 'FFmpeg no pudo crear el fixture');
}

generateFixture(path.join(fixtureRoot, 'one.mp4'), 'blue', 880);
generateFixture(path.join(fixtureRoot, 'two.mp4'), 'green', 660);
generateFixture(path.join(fixtureRoot, 'three.mp4'), 'red', 440);
const fixtures = new Map([
  ['/one.mp4', path.join(fixtureRoot, 'one.mp4')],
  ['/two.mp4', path.join(fixtureRoot, 'two.mp4')],
  ['/three.mp4', path.join(fixtureRoot, 'three.mp4')]
]);

const server = http.createServer((request, response) => {
  const fixture = fixtures.get(new URL(request.url || '/', 'http://127.0.0.1').pathname);
  if (!fixture || !['GET', 'HEAD'].includes(request.method || '')) return response.writeHead(404).end();
  const body = fs.readFileSync(fixture);
  const range = String(request.headers.range || '').match(/^bytes=(\d+)-(\d*)$/);
  const start = range ? Number(range[1]) : 0;
  const end = range?.[2] ? Math.min(Number(range[2]), body.length - 1) : body.length - 1;
  if (start >= body.length || end < start) return response.writeHead(416).end();
  const payload = body.subarray(start, end + 1);
  const headers = {
    'Content-Type': 'video/mp4',
    'Content-Length': String(payload.length),
    'Accept-Ranges': 'bytes',
    'Cache-Control': 'no-store'
  };
  if (range) headers['Content-Range'] = `bytes ${start}-${end}/${body.length}`;
  response.writeHead(range ? 206 : 200, headers);
  if (request.method === 'HEAD') return response.end();
  response.end(payload);
});
await new Promise((resolve, reject) => {
  server.once('error', reject);
  server.listen(0, '127.0.0.1', resolve);
});
const address = server.address();
const urls = [
  `http://127.0.0.1:${address.port}/one.mp4`,
  `http://127.0.0.1:${address.port}/two.mp4`,
  `http://127.0.0.1:${address.port}/three.mp4`
];
const environment = {
  ...process.env,
  CDM_MEDIA_E2E_ACCEPTANCE: '1',
  CDM_MEDIA_E2E_URLS: urls.join('|'),
  CDM_MEDIA_E2E_DURATIONS: '6|6|6',
  CDM_MEDIA_E2E_REPORT: reportPath,
  CDM_MEDIA_E2E_RUNTIME_DIR: runtimeDir,
  CDM_PROGRESS_ACCEPTANCE: '1',
  CDM_PROGRESS_ACCEPTANCE_URL: urls[0],
  CDM_DATA_DIR: dataDir,
  CDM_DOWNLOADS_DIR: downloadsDir,
  ...(linux ? {
    HOME: tempRoot,
    XDG_DATA_HOME: dataRoot,
    XDG_CONFIG_HOME: path.join(tempRoot, 'config'),
    XDG_CACHE_HOME: path.join(tempRoot, 'cache')
  } : {}),
  RUST_BACKTRACE: '1'
};
const shell = process.env.ComSpec || 'cmd.exe';
let child;
let native;
const output = [];
if (nativeDriver) {
  try {
    native = await startLinuxNativePlayer(nativeDriver, path.resolve(linuxBinary), environment, root);
  } catch (error) {
    server.close();
    fs.rmSync(tempRoot, { recursive: true, force: true });
    throw error;
  }
} else {
  child = spawn(linux ? path.resolve(linuxBinary) : shell,
    linux ? [] : ['/d', '/s', '/c', 'npm.cmd exec tauri dev -- --no-watch'], {
    cwd: root,
    env: environment,
    windowsHide: false,
    stdio: ['ignore', 'pipe', 'pipe']
  });
  child.stdout.on('data', (chunk) => output.push(String(chunk)));
  child.stderr.on('data', (chunk) => output.push(String(chunk)));
}
const snapshotCode = String.raw`
import json, sqlite3, sys
db = sys.argv[1]
expected_batch_id = int(sys.argv[2]) if len(sys.argv) > 2 and sys.argv[2] else None
try:
    connection = sqlite3.connect(db, timeout=0.25)
    if expected_batch_id is None:
        batch = connection.execute("SELECT id,status,title FROM playlist_batches WHERE title='Media E2E playlist' ORDER BY id DESC LIMIT 1").fetchone()
    else:
        batch = connection.execute("SELECT id,status,title FROM playlist_batches WHERE id=? AND title='Media E2E playlist'", (expected_batch_id,)).fetchone()
    if not batch:
        print(json.dumps({'status': 'NO_BATCH'}))
    else:
        rows = connection.execute("SELECT pi.position,pi.status,j.status,j.detail,mj.resolution_state,COALESCE(mj.output_path,''),COALESCE(mj.error,'') FROM playlist_items pi JOIN jobs j ON j.id=pi.job_id JOIN media_jobs mj ON mj.job_id=pi.job_id WHERE pi.batch_id=? ORDER BY pi.position", (batch[0],)).fetchall()
        print(json.dumps({'status': 'OK', 'batchId': batch[0], 'batchStatus': batch[1], 'title': batch[2], 'jobsTotal': connection.execute("SELECT COUNT(*) FROM jobs WHERE id IN (SELECT job_id FROM playlist_items WHERE batch_id=?)", (batch[0],)).fetchone()[0], 'rows': [{'position': row[0], 'itemStatus': row[1], 'jobStatus': row[2], 'detail': row[3], 'resolutionState': row[4], 'outputPath': row[5], 'error': row[6]} for row in rows]}))
except Exception as error:
    print(json.dumps({'status': 'BUSY', 'reason': str(error)}))
`;
function readAcceptanceReport() {
  try { return JSON.parse(fs.readFileSync(reportPath, 'utf8')); } catch { return null; }
}

const deadline = Date.now() + 240_000;
let report = null;
let nextItemObserved = false;
let ffmpegStageObserved = false;
let lastSnapshot = null;
let acceptanceFailureAt = null;
const processingStartedAt = new Map();
const processingDurationsMs = new Map();
const processingStates = new Set(['probing', 'validating', 'verifying', 'converting', 'finalizing']);
const pauseResumeRequired = process.env.CDM_MEDIA_E2E_PAUSE_RESUME === '1';
while (Date.now() < deadline) {
  const acceptanceReport = readAcceptanceReport();
  if (acceptanceReport?.status === 'FAIL') {
    acceptanceFailureAt ??= Date.now();
  }
  const snapshotProcess = spawnSync(linux ? 'python3' : 'python', [
    '-c', snapshotCode,
    path.join(dataDir, 'clear-download-manager.sqlite3'),
    acceptanceReport?.batchId ? String(acceptanceReport.batchId) : ''
  ], { encoding: 'utf8' });
  let snapshot = null;
  try { snapshot = JSON.parse(snapshotProcess.stdout || 'null'); } catch { snapshot = null; }
  lastSnapshot = snapshot;
  if (snapshot?.status === 'OK') {
    const rows = Array.isArray(snapshot.rows) ? snapshot.rows : [];
    for (const row of rows) {
      const position = Number(row.position);
      if (processingStates.has(String(row.resolutionState || '')) && !processingStartedAt.has(position)) {
        processingStartedAt.set(position, Date.now());
      }
      if (row.itemStatus === 'completed' && processingStartedAt.has(position) && !processingDurationsMs.has(position)) {
        processingDurationsMs.set(position, Date.now() - processingStartedAt.get(position));
      }
    }
    const firstCompleted = rows.some((row) => row.position === 0 && row.itemStatus === 'completed');
    const laterStarted = rows.some((row) => row.position > 0 && ['running', 'completed'].includes(row.itemStatus));
    nextItemObserved ||= firstCompleted && laterStarted;
    ffmpegStageObserved ||= rows.some((row) => ['validating', 'finalizing'].includes(row.resolutionState))
      || rows.filter((row) => row.outputPath).every((row) => row.outputPath.toLowerCase().endsWith('.mp3'));
    const terminal = ['completed', 'completed_with_errors'].includes(snapshot.batchStatus);
    if (terminal) {
      const acceptanceReportReady = !pauseResumeRequired || (
        acceptanceReport
        && Number(acceptanceReport.batchId) === Number(snapshot.batchId)
        && ['PASS', 'FAIL'].includes(acceptanceReport.status)
      );
      if (!acceptanceReportReady) {
        await new Promise((resolve) => setTimeout(resolve, 100));
        continue;
      }
      const allCompleted = rows.length === 3 && rows.every((row) => row.itemStatus === 'completed' && row.jobStatus === 'completed' && !row.error && fs.existsSync(row.outputPath) && fs.statSync(row.outputPath).size > 1024);
      report = {
        ...snapshot,
        status: snapshot.batchStatus === 'completed' && rows.length === 3 && snapshot.jobsTotal === 3 && allCompleted && nextItemObserved && ffmpegStageObserved && (!pauseResumeRequired || acceptanceReport?.pauseResumeCycleSucceeded === true) ? 'PASS' : 'FAIL',
        acceptanceReport,
        nextItemObserved,
        ffmpegStageObserved,
        pauseResumeCycleAttempted: acceptanceReport?.pauseResumeCycleAttempted ?? null,
        pauseResumeCycleSucceeded: pauseResumeRequired ? acceptanceReport?.pauseResumeCycleSucceeded === true : null,
        pauseResumeError: acceptanceReport?.pauseResumeError ?? null,
        processingDurationsMs: rows.map((row) => ({
          position: row.position,
          durationMs: processingDurationsMs.get(Number(row.position)) ?? null
        })),
        outputFilesValid: allCompleted,
        noPhantomRows: rows.length === 3 && snapshot.jobsTotal === 3
      };
      break;
    }
  }
  if (acceptanceFailureAt && Date.now() - acceptanceFailureAt >= 5_000) {
    report = {
      ...(snapshot?.status === 'OK' ? snapshot : {}),
      status: 'FAIL',
      source: 'app-acceptance',
      acceptanceReport,
      lastSnapshot,
      logTail: output.join('').slice(-6000)
    };
    break;
  }
  if (child && child.exitCode !== null) break;
  await new Promise((resolve) => setTimeout(resolve, 400));
}
if (child?.exitCode === null) {
  if (process.platform === 'win32') spawnSync('taskkill', ['/pid', String(child.pid), '/t', '/f'], { windowsHide: true });
  else child.kill('SIGTERM');
}
server.close();

if (report?.status === 'PASS') {
  const outputPaths = (report.rows || []).map((item) => item.outputPath).filter(Boolean);
  const expectVideo = process.env.CDM_MEDIA_E2E_FORMAT === 'Mejor video';
  const mediaChecks = outputPaths.map((file) => {
    const probe = spawnSync(ffprobe, ['-v', 'error', '-show_entries', 'format=duration:stream=codec_type', '-of', 'json', file], { encoding: 'utf8' });
    let media = null;
    try { media = JSON.parse(probe.stdout || 'null'); } catch { media = null; }
    const streams = Array.isArray(media?.streams) ? media.streams : [];
    return {
      file,
      ffprobeExit: probe.status,
      duration: Number.parseFloat(media?.format?.duration),
      hasAudio: streams.some((stream) => stream.codec_type === 'audio'),
      hasVideo: streams.some((stream) => stream.codec_type === 'video')
    };
  });
  report.expectedVideo = expectVideo;
  report.ffprobeValidated = mediaChecks.length === 3 && mediaChecks.every((check) => check.ffprobeExit === 0
    && Number.isFinite(check.duration) && check.duration > 0 && check.hasAudio && check.hasVideo === expectVideo);
  report.mediaChecks = mediaChecks;
  if (!report.ffprobeValidated) report.status = 'FAIL';
  if (native && report.status === 'PASS') {
    try {
      report.nativePlayback = await native.checkPlaylist({ batchId: Number(report.batchId), expectVideo, fixturePort: address.port });
    } catch (error) {
      report.status = 'FAIL';
      report.nativePlaybackError = String(error.message);
      if (error.cause) report.nativePlaybackCause = String(error.cause.message);
      report.nativePlaybackBackend = native.diagnostics();
    }
  }
}
if (!report) {
  report = {
    status: 'FAIL',
    reason: 'La app no produjo un estado terminal E2E',
    acceptanceReport: readAcceptanceReport(),
    lastSnapshot,
    logTail: output.join('').slice(-6000)
  };
}
if (native) {
  try { await native.close(); }
  catch (error) {
    report.status = 'FAIL';
    report.nativeCleanupError = String(error.message);
  }
}
console.log(JSON.stringify(report, null, 2));
for (let attempt = 0; attempt < 8; attempt += 1) {
  try { fs.rmSync(tempRoot, { recursive: true, force: true }); break; } catch { await new Promise((resolve) => setTimeout(resolve, 500)); }
}
if (report.status !== 'PASS') process.exitCode = 1;
