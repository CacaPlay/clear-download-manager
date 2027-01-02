import assert from 'node:assert/strict';
import { buildSupportDiagnostics } from '../../app-ui/modules/runtime/support-diagnostics.js';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { bindVisualDiagnostics, thumbnailProvider, visualDiagnostics, visualDiagnosticsSnapshot } from '../../app-ui/modules/appearance/index.js';

const sensitive = 'FixturePrivateUser';
const token = 'fixture-secret-query';
const host = 'private-fixture.example.test';
const signed = 'https://' + host + '/cover/' + sensitive + '?token=' + token;
const local = 'file:///C:/Users/' + sensitive + '/private.png';
const imageSource = (source) => Object.assign(new EventTarget(), {
  dataset: { originalThumbnail: source, thumbnailWidth: '320', thumbnailHeight: '180' },
  naturalWidth: 320,
  naturalHeight: 180,
  complete: true,
  getBoundingClientRect() { return { width: 160, height: 90 }; }
});

function assertNoSourceIdentity(value) {
  const json = JSON.stringify(value);
  for (const forbidden of [sensitive, token, host, 'dummy-id', 'sourceUrl', 'inbox', 'chromiumExtensionIds', 'formatSelector']) {
    assert.equal(json.includes(forbidden), false, 'copied diagnostics must not contain ' + forbidden);
  }
}

test('visual diagnostics retain only provider category and image measurements', (t) => {
  const original = [globalThis.window, globalThis.document, globalThis.getComputedStyle];
  t.after(() => {
    [globalThis.window, globalThis.document, globalThis.getComputedStyle] = original;
    visualDiagnostics.thumbnails.clear();
  });
  globalThis.window = { location: { href: 'https://tauri.localhost/' }, innerWidth: 900, innerHeight: 600, devicePixelRatio: 1.5 };
  globalThis.document = {
    documentElement: { clientWidth: 900, clientHeight: 600, dataset: { resolvedScale: '100' } },
    body: {},
    querySelectorAll() {
      return [imageSource(signed), imageSource(local), imageSource('https://i.ytimg.com/vi/dummy-id/default.jpg?token=' + token)];
    }
  };
  globalThis.getComputedStyle = () => ({ fontSize: '16px', fontFamily: 'Segoe UI' });
  bindVisualDiagnostics();
  const snapshot = visualDiagnosticsSnapshot();
  assertNoSourceIdentity(snapshot);
  assertNoSourceIdentity(window.__cdmVisualDiagnostics);
  assert.deepEqual(snapshot.thumbnails.map(x => x.provider), ['other', 'local', 'YouTube']);
  assert.equal(snapshot.thumbnails[0].naturalWidth, 320);
  assert.equal(snapshot.thumbnails[0].renderedWidth, 160);
  assert.equal(snapshot.thumbnails[0].cacheState, 'loaded');
  assert.equal(snapshot.viewport.width, 900);
  assert.equal(thumbnailProvider('https://ytimg.com.private-fixture.example.test/cover'), 'other');
  assert.equal(thumbnailProvider('C:\\Users\\FixturePrivateUser\\private.png'), 'local');
});

test('general clipboard diagnostics exclude native inbox, configurable URLs and raw selectors', async () => {
  const state = {
    runtimeStatus: { version: '1.1.6', aria2_available: true, aria2_version: 'aria2 version 1.37.0', privatePath: local },
    mediaRuntimeStatus: { yt_dlp: true, yt_dlp_version: '2026.08.19', ffmpeg: false, detail: signed },
    updaterStatus: { enabled: true, configured: true, currentVersion: '1.1.6', endpoint: signed, repository: host },
    extensionBridgeStatus: { prepared: true, configured: true, registered: true, protocolVersion: 1, inbox: local, chromiumExtensionIds: [sensitive], supportedBrowsers: ['Google Chrome'] },
    startupStatus: { supported: true, enabled: false, mode: 'background' },
    windowBehavior: { closeAction: 'tray', minimizeAction: 'taskbar' },
    appearance: { theme: 'dark', scale: 100, accent: '#24b8e8' },
    selectedOutputMode: 'video_mp4', selectedVideoQuality: '720', selectedMediaFormat: signed,
    selectedPlaylistFormat: 'MP3 320 kbps'
  };
  const source = readFileSync(new URL('../../app-ui/main.js', import.meta.url), 'utf8');
  const start = source.indexOf('onCopyDiagnostics: async () => {') + 'onCopyDiagnostics: '.length;
  const end = source.indexOf('onStartupChange:', start);
  const callback = source.slice(start, end).trim().replace(/,$/, '');
  let clipboard;
  const run = new Function('appState', 'visualDiagnosticsSnapshot', 'buildSupportDiagnostics', 'navigator', 'showToast', 'return (' + callback + ')()');
  await run(state, () => ({ viewport: { width: 900, height: 600 }, thumbnails: [{ provider: host, sourceUrl: signed, cacheState: 'loaded', renderedWidth: 123 }] }), buildSupportDiagnostics, { clipboard: { writeText(value) { clipboard = JSON.parse(value); } } }, () => {});
  assertNoSourceIdentity(clipboard);
  assert.equal(clipboard.application.version, '1.1.6');
  assert.equal(clipboard.multimedia.yt_dlp, true);
  assert.equal(clipboard.extension.registered, true);
  assert.equal(clipboard.extension.protocolVersion, 1);
  assert.equal(clipboard.mediaPreferences.videoQuality, '720');
});

test('visual diagnostics retain at most the last twenty thumbnail keys', (t) => {
  const original = [globalThis.window, globalThis.document, globalThis.getComputedStyle];
  t.after(() => {
    [globalThis.window, globalThis.document, globalThis.getComputedStyle] = original;
    visualDiagnostics.thumbnails.clear();
  });
  visualDiagnostics.thumbnails.clear();
  globalThis.window = { location: { href: 'https://tauri.localhost/' }, innerWidth: 900, innerHeight: 600 };
  globalThis.document = {
    documentElement: { clientWidth: 900, clientHeight: 600, dataset: {} },
    body: {},
    querySelectorAll: () => Array.from({ length: 25 }, (_, index) => imageSource(signed + '&index=' + index))
  };
  globalThis.getComputedStyle = () => ({ fontSize: '16px', fontFamily: 'Segoe UI' });
  bindVisualDiagnostics();
  assert.equal(visualDiagnostics.thumbnails.size, 20);
  const snapshot = visualDiagnosticsSnapshot();
  assert.equal(snapshot.thumbnails.length, 20);
  assertNoSourceIdentity(snapshot);
});
