import assert from 'node:assert/strict';
import test from 'node:test';
import { classifyPreviewFailure, selectPreviewAttempt, groupPreviewQualities } from '../../app-ui/player/preview-failure.js';

test('a browser media failure or native timeout does not imply provider refusal', () => {
  assert.equal(classifyPreviewFailure({ code: 2 }), 'network');
  assert.equal(classifyPreviewFailure({ code: 3 }), 'unsupported');
  assert.equal(classifyPreviewFailure({ code: 4 }), 'unsupported');
  assert.equal(classifyPreviewFailure({ code: 'PREVIEW_TIMEOUT' }), 'timeout');
  assert.equal(classifyPreviewFailure('Unexpected error in resolver'), 'internal');
  assert.equal(classifyPreviewFailure('La operación de preparación ya no está activa'), 'cancelled');
});

test('only explicit remote authorization failures are labelled as refusals', () => {
  assert.equal(classifyPreviewFailure('ERROR: HTTP Error 403: Forbidden'), 'denied');
  assert.equal(classifyPreviewFailure('ERROR: HTTP Error 429: Too Many Requests'), 'network');
  assert.equal(classifyPreviewFailure('ERROR: Requested format is not available'), 'unsupported');
  assert.equal(classifyPreviewFailure('https://example.test/watch?id=403'), 'internal');
});

test('fallback tries a different stream, not the failed pair again', () => {
  const attempted = new Set();
  const first = { video: 'https://example.test/a', audio: '' };
  const same = { ...first };
  const distinct = { video: 'https://example.test/b', audio: 'https://example.test/c' };
  assert.equal(selectPreviewAttempt(attempted, [first]), first);
  assert.equal(selectPreviewAttempt(attempted, [same, distinct]), distinct);
  assert.equal(selectPreviewAttempt(attempted, [first, distinct]), null);
});

test('qualities are grouped by resolution, preferring playable candidates and keeping same-height alternatives', () => {
  const variants = [
    { height: 1080, url: 'unsupported' },
    { height: 1080, url: 'split', audio_url: 'audio' },
    { height: 1080, url: 'combined', has_audio: true },
    { height: 720, url: '720', has_audio: true },
    { height: 720 },
  ];
  const groups = groupPreviewQualities(variants);
  assert.deepEqual([...groups.keys()], [1080, 720]);
  assert.deepEqual(groups.get(1080).map(quality => quality.url), ['combined', 'split', 'unsupported']);
  assert.deepEqual(groups.get(720).map(quality => quality.url), ['720']);
});

test('non-YouTube previews resolve native media without opening an embedded page', async () => {
  const { readFile } = await import('node:fs/promises');
  const { runInNewContext } = await import('node:vm');
  const source = await readFile(new URL('../../app-ui/player/player.js', import.meta.url), 'utf8');
  const entry = source.match(/^async function loadPreview\(url\) \{[\s\S]*?^\}/m)[0];
  for (const reject of [false, true]) {
    const calls = [];
    const url = 'https://www.pinterest.com/pin/123/';
    const c = {
      activePreviewUrl: '', currentSource: '', refreshTimer: 0, loadGeneration: 0,
      shell: {dataset:{}}, previewNotice: {}, window: {clearTimeout(){}},
      youtubeVideoId: () => '', setState(){}, setInfoOpen(){}, setPlaylistPanelOpen(){},
      bindMediaElement(){}, setQualityMenuOpen(){}, video: {},
      applySnapshotHeading(){}, openOfficialOnlineEmbed: () => { calls.push('embed'); },
      loadDirectPreview: async () => { calls.push('native'); if (reject) throw Error('HTTP Error 403'); },
      showPreviewManualFallback: (original) => { assert.equal(original, url); calls.push('manual'); }
    };
    await runInNewContext(entry + '\nloadPreview(url)', {...c, url});
    assert.deepEqual(calls, reject ? ['native', 'manual'] : ['native']);
  }
});

test('an HTTPS certificate failure is different from a refusal by the video provider', () => {
  assert.equal(classifyPreviewFailure('certificate verify failed: self-signed certificate in certificate chain'), 'certificate');
  assert.equal(classifyPreviewFailure('[SSL: CERTIFICATE_VERIFY_FAILED] unable to get local issuer certificate'), 'certificate');
});

test('a stale local snapshot cannot divert an online preview fallback to a local file', async () => {
  const { readFile } = await import('node:fs/promises');
  const { runInNewContext } = await import('node:vm');
  const source = await readFile(new URL('../../app-ui/player/player.js', import.meta.url), 'utf8');
  const handler = source.match(/^fallbackButton\.addEventListener\('click', \(\) => \{[\s\S]*?^\}\);/m)[0];
  const actions = [];
  const click = (currentSource) => runInNewContext(handler, {
    currentSource, currentSnapshot: {source: 'local', local_path: '/old.mp4'},
    activePreviewUrl: 'https://www.pinterest.com/pin/123/',
    fallbackButton: {addEventListener: (_, listener) => listener()},
    invoke: (name) => actions.push(name),
    canOpenPreviewExternally: () => true
  });
  click('preview');
  click('local');
  assert.deepEqual(actions, ['open_external_url', 'open_local_file']);
});

test('search, analysis, preview and downloads share the Linux trust policy for yt-dlp', async () => {
  const { readFile } = await import('node:fs/promises');
  const rust = await readFile(new URL('../../src-tauri/src/lib.rs', import.meta.url), 'utf8');
  const common = rust.match(/^fn configure_yt_dlp_runtime\([\s\S]*?^\}/m)?.[0];
  assert.ok(common, 'a common yt-dlp configuration is required');
  assert.match(common, /#\[cfg\(target_os = "linux"\)\]/);
  assert.match(common, /no-certifi/);
  assert.doesNotMatch(common, /no-check-certificate/);
  for (const fn of ['enable_available_js_runtime', 'enable_js_runtime_path']) {
    assert.match(rust.match(new RegExp('fn ' + fn + '\\([\\s\\S]*?^\\}', 'm'))[0], /configure_yt_dlp_runtime\(/);
  }
});
