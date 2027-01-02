import assert from 'node:assert/strict';
import { pathToFileURL } from 'node:url';
import { resetHandshake } from '../../extension/sdk/cdm-native-client.js';

const listeners = new Map();
const register = (name) => ({ addListener(handler) { listeners.set(name, handler); } });
const calls = [];
const searchAttempts = new Map();
const settledCaptures = new Set();
let nativeStatus = 'accepted';
let torrentStatus = 'torrent_review_opened';
let supportsTorrent = true;
const torrentRequests = [];
const captureRequests = [];

async function waitFor(predicate, description) {
  const deadline = Date.now() + 3000;
  while (Date.now() < deadline) {
    if (predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  assert.fail(`Timed out waiting for ${description}. Observed calls: ${calls.join(', ')}`);
}

globalThis.chrome = {
  runtime: {
    id: 'abcdefghijklmnopabcdefghijklmnop',
    lastError: undefined,
    onConnect: register('runtime.onConnect'),
    onMessage: register('runtime.onMessage'),
    onInstalled: register('runtime.onInstalled'),
    onStartup: register('runtime.onStartup'),
    sendNativeMessage(_host, message, callback) {
      // The real client performs ping/capabilities before capture. The former
      // generic response failed at that handshake and never exercised pause,
      // metadata refresh, accepted/cancel or temporary-failure fallback.
      const response = message.action === 'ping'
        ? { ok: true, host: 'lat.cacaplay.cleardownloadmanager', protocolVersion: 1, hostVersion: '0.45.4', desktopAppVersion: '0.95.0' }
        : message.action === 'capabilities'
          ? { ok: true, protocolVersion: 1, actions: ['ping', 'capabilities', 'browser_download_capture', 'get_status', ...(supportsTorrent ? ['browser_torrent_review'] : [])], sourceTypes: ['direct_file', 'generic_url'] }
          : message.action === 'browser_torrent_review'
            ? { ok: torrentStatus === 'torrent_review_opened', status: torrentStatus }
            : { ok: ['accepted', 'review_opened'].includes(nativeStatus), status: nativeStatus };
      if (message.action === 'browser_torrent_review') torrentRequests.push(message.payload);
      if (message.action === 'browser_download_capture') captureRequests.push(message.payload);
      const responseDelay = message.action === 'browser_download_capture' && [10, 34].includes(message.payload?.downloadId) ? 180 : 0;
      setTimeout(() => {
        if (message.action === 'browser_download_capture') settledCaptures.add(message.payload?.downloadId);
        callback(response);
      }, responseDelay);
    }
  },
  storage: { local: { get: async (defaults) => ({ ...defaults, browserCaptureMode: 'automatic' }), set: async () => {}, remove: async () => {} } },
  downloads: {
    onCreated: register('downloads.onCreated'),
    onDeterminingFilename: register('downloads.onDeterminingFilename'),
    onChanged: register('downloads.onChanged'),
    onErased: register('downloads.onErased'),
    pause(id, callback) { calls.push(`pause:${id}`); callback(); },
    resume(id, callback) { calls.push(`resume:${id}`); callback(); },
    cancel(id, callback) { calls.push(`cancel:${id}`); callback(); },
    search(query, callback) {
      const id = Number(query?.id || 0);
      const attempt = (searchAttempts.get(id) || 0) + 1;
      searchAttempts.set(id, attempt);
      const pdf = id === 11;
      if (id === 32) {
        callback([{ id, url: 'https://example.com/file.zip', finalUrl: 'https://example.com/file.zip', filename: 'file.zip', mime: 'application/zip', state: 'in_progress', danger: 'uncommon' }]);
        return;
      }
      if (id === 33) {
        callback([]);
        return;
      }
      if (id === 15) {
        callback([{ id, url: 'https://example.com/get?id=17', finalUrl: 'https://example.com/get?id=17', filename: 'sample.torrent', mime: 'application/octet-stream', state: 'in_progress', danger: 'safe' }]);
        return;
      }
      if (id === 10 && attempt === 1) {
        callback([{ id, url: 'https://example.com/file.zip', finalUrl: '', filename: 'Unconfirmed 7788.crdownload', mime: '', state: 'in_progress', danger: 'safe' }]);
        return;
      }
      callback([{ id, url: `https://example.com/file.${pdf ? 'pdf' : 'zip'}`, finalUrl: `https://example.com/file.${pdf ? 'pdf' : 'zip'}`, filename: `file.${pdf ? 'pdf' : 'zip'}`, mime: pdf ? 'application/pdf' : 'application/zip', state: 'in_progress', danger: 'safe' }]);
    }
  },
  scripting: { executeScript: async () => {} },
  tabs: { query: async () => [], get: async () => ({ url: 'https://example.com' }), onActivated: register('tabs.onActivated'), onUpdated: register('tabs.onUpdated'), sendMessage: async () => ({ detections: [] }) },
  sidePanel: { setPanelBehavior: async () => {} }
};

await import(`${pathToFileURL('extension/service-worker.js').href}?capture-smoke=${Date.now()}`);
const created = listeners.get('downloads.onCreated');
assert.equal(typeof created, 'function');

await created({ id: 10, url: 'https://example.com/file.zip', finalUrl: 'https://example.com/file.zip', filename: 'file.zip', mime: 'application/zip', state: 'in_progress', danger: 'safe', startTime: 'now', incognito: false });
await waitFor(() => settledCaptures.has(10) && calls.includes('cancel:10'), 'accepted capture cancellation');
assert.deepEqual(calls, ['pause:10', 'cancel:10']);
assert.equal(searchAttempts.get(10), 2, 'debe reintentar metadatos cuando Chrome aún reporta .crdownload');

nativeStatus = 'review_opened';
const determining = listeners.get('downloads.onDeterminingFilename');
assert.equal(typeof determining, 'function');
let suggested = 0;
const asyncFilenameDecision = determining({ id: 12, url: 'https://example.com/setup.exe', finalUrl: 'https://example.com/setup.exe', filename: 'setup.exe', mime: 'application/x-msdownload', state: 'in_progress', danger: 'safe', startTime: 'review', incognito: false }, () => { suggested += 1; });
assert.equal(asyncFilenameDecision, true, 'La extensión debe mantener abierto el evento mientras confirma la captura');
await waitFor(() => suggested === 1 && calls.includes('cancel:12'), 'filename suggestion and review cancellation');
assert.equal(suggested, 1, 'La sugerencia de nombre debe resolverse exactamente una vez');
assert.ok(calls.includes('cancel:12'), 'La copia de Chromium debe cancelarse después de abrir la revisión HTTP');
assert.equal(calls.includes('pause:12'), false, 'La decisión temprana de nombre no debe pausar la descarga');

nativeStatus = 'temporary_failure';
await created({ id: 11, url: 'https://example.com/file.pdf', finalUrl: 'https://example.com/file.pdf', filename: 'file.pdf', mime: 'application/pdf', state: 'in_progress', danger: 'safe', startTime: 'later', incognito: false });
await waitFor(() => settledCaptures.has(11) && calls.includes('pause:11'), 'uncertain capture response with browser pause');
// An uncertain/temporary host response deliberately leaves the browser copy
// paused; resuming could create two transfers before the user reviews CDM.
assert.deepEqual(calls, ['pause:10', 'cancel:10', 'cancel:12', 'pause:11']);

console.log('OK: captura HTTP temprana abre revisión, cancela la copia aceptada y conserva la pausa ante resultado incierto.');

const torrent = { id: 14, url: 'https://example.com/get?id=14', filename: 'sample.torrent', state: 'in_progress', danger: 'safe', startTime: 'torrent' };
let resolved = 0;
assert.equal(determining(torrent, () => { resolved += 1; }), true);
await waitFor(() => resolved === 1 && calls.includes('cancel:14'), 'torrent selector acknowledgement');
assert.equal(torrentRequests[0].windowMode, 'foreground');
assert.equal(settledCaptures.has(14), false, 'a torrent must not open the generic HTTP path');

torrentStatus = 'unsupported';
await created({ ...torrent, id: 15, filename: '' });
await waitFor(() => calls.includes('resume:15'), 'safe fallback after late content-disposition filename');
assert.equal(calls.includes('cancel:15'), false);
assert.equal(torrentRequests[1].filename, 'sample.torrent');
assert.equal(settledCaptures.has(15), false);

supportsTorrent = false;
resetHandshake();
await new Promise((resolve) => determining({ ...torrent, id: 16 }, resolve));
assert.equal(calls.includes('cancel:16'), false);
assert.equal(settledCaptures.has(16), false, 'old hosts must not receive a .torrent as an HTTP download');
assert.equal(torrentRequests.length, 2);
console.log('OK: torrent review bypasses generic downloads and cancels only with explicit acknowledgement; fallback preserves browser download.');

// Chromium's danger enum is required; warning/scan/enterprise and unknown
// states must never send a capture or cancel Chrome's original transfer.
supportsTorrent = true;
resetHandshake();
nativeStatus = 'accepted';
const safeItem = {
  url: 'https://example.com/file.zip', finalUrl: 'https://example.com/file.zip',
  filename: 'file.zip', mime: 'application/zip', state: 'in_progress',
  danger: 'safe', incognito: false,
};
const unsafeStates = ['file', 'url', 'content', 'uncommon', 'host', 'unwanted',
  'dangerous', 'accepted', 'allowlistedByPolicy', 'asyncScanning', 'asyncLocalPasswordScanning',
  'blockedTooLarge', 'passwordProtected', 'sensitiveContentWarning', 'sensitiveContentBlock',
  'deepScannedFailed', 'deepScannedOpenedDangerous', 'promptForScanning',
  'promptForLocalPasswordScanning', 'accountCompromise', 'blockedScanFailed',
  'forceSaveToGdrive', 'forceSaveToOnedrive', 'future-value', undefined, null, ''];
let unsafeId = 100;
for (const danger of unsafeStates) {
  const id = unsafeId++;
  await new Promise((resolve) => determining({ ...safeItem, id, danger }, resolve));
  assert.equal(calls.some((value) => value.endsWith(`:${id}`)), false, `unsafe ${danger} touched download`);
  assert.equal(captureRequests.some((value) => value.downloadId === id), false, `unsafe ${danger} reached native`);
}

await created({ ...safeItem, id: 32 });
await waitFor(() => calls.includes('resume:32'), 'unsafe refreshed classification must restore browser');
assert.equal(captureRequests.some((value) => value.downloadId === 32), false);
assert.equal(calls.includes('cancel:32'), false);

await created({ ...safeItem, id: 33 });
await waitFor(() => calls.includes('resume:33'), 'missing refreshed classification must restore browser');
assert.equal(captureRequests.some((value) => value.downloadId === 33), false);
assert.equal(calls.includes('cancel:33'), false);

await created({ ...safeItem, id: 34 });
await waitFor(() => captureRequests.some((value) => value.downloadId === 34), 'safe submission in flight');
listeners.get('downloads.onChanged')({ id: 34, danger: { previous: 'safe', current: 'url' } });
await waitFor(() => settledCaptures.has(34), 'safe submission acknowledgement');
await new Promise((resolve) => setTimeout(resolve, 100));
assert.equal(calls.includes('cancel:34'), false, 'a warning observed before browser cancellation must win');

// A second filename event may carry a warning while the onCreated handoff
// is still pending, even without an onChanged callback.
await created({ ...safeItem, id: 38 });
await new Promise((resolve) => determining({ ...safeItem, id: 38, danger: 'uncommon' }, resolve));
assert.equal(captureRequests.some((value) => value.downloadId === 38), false);
assert.equal(calls.includes('cancel:38'), false);

const senderCases = [
  { id: 35, referrer: 'https://alice:secret@private.example.test/view?token=private#fragment', expected: 'https://private.example.test/' },
  { id: 36, referrer: 'https://private.example.test/view?token=private', url: 'http://example.com/file.zip', finalUrl: 'http://example.com/file.zip', expected: '' },
  { id: 37, referrer: 'data:text/plain,private', expected: '' },
];
for (const { id, expected, ...fields } of senderCases) {
  await new Promise((resolve) => determining({ ...safeItem, id, ...fields }, resolve));
  assert.equal(captureRequests.find((value) => value.downloadId === id)?.referrer, expected, 'referring origin only, no downgrade');
}
console.log('OK: browser danger warning remains in Chromium and captures send only referring origin.');
