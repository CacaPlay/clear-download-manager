import assert from 'node:assert/strict';
import test from 'node:test';

import { freshPreviewCapacityMbps } from '../../app-ui/player/quality-policy.js';
import { configurePlaylist, paintPlaylistSizeDom } from '../../app-ui/modules/playlists/index.js';

import { downloadRowMarkup, downloadRowState } from '../../app-ui/download-manager/view/unified.js';

test('failed download rows show their diagnostic detail', () => {
  const html = downloadRowMarkup({
    id: 41,
    title: 'Media download',
    status: 'failed',
    detail: 'HTTP Error 403: Forbidden',
    kind: 'media',
    category: 'Video',
    origin: 'youtube.com',
    progress: 36,
    downloadedBytes: 1200,
    totalBytes: null,
    speedBps: 0,
    etaSeconds: null
  }, 0, null, null, null, null);

  assert.match(html, /dm-item-error-detail/);
  assert.match(html, /title="HTTP Error 403: Forbidden"/);
  assert.match(html, /El servidor rechazó el acceso/);
});

test('recognized disk errors show a recovery instruction in the active locale', () => {
  const html = downloadRowMarkup({ id: 43, title: 'Media', status: 'failed',
    detail: 'ENOSPC: disk full', kind: 'media' }, 0, null, null, null, null, false, new Set(), 'en');
  assert.match(html, /Free up space or choose another folder before retrying/);
  assert.match(html, /title="ENOSPC: disk full"/);
});

test('failed download details are escaped before rendering', () => {
  const html = downloadRowMarkup({
    id: 42,
    title: 'Media download',
    status: 'failed',
    detail: '<img src=x onerror=alert(1)>',
    kind: 'media',
    category: 'Video',
    origin: 'example.com',
    progress: 0,
    downloadedBytes: 0,
    totalBytes: null,
    speedBps: 0,
    etaSeconds: null
  }, 0, null, null, null, null);

  assert.match(html, /&lt;img src=x onerror=alert\(1\)&gt;/);
  assert.doesNotMatch(html, /<img src=x/);
});


test('validation stage shows its own measured progress', () => {
  const html = downloadRowMarkup({
    id: 43,
    title: 'Media download',
    status: 'running',
    stage: 'Validando',
    detail: 'Verificando la estructura completa del archivo…',
    processingProgress: 42,
    indeterminate: false,
    kind: 'media',
    category: 'Video',
    origin: 'youtube.com',
    progress: 99,
    downloadedBytes: 1200,
    totalBytes: 1200,
    speedBps: 0,
    etaSeconds: null
  }, 0, null, null, null, null);

  assert.match(html, /aria-valuenow="42"/);
  assert.match(html, /~42%/);
  assert.match(html, /Validación del archivo 42 %/);
});


test('unknown validation progress remains indeterminate', () => {
  const html = downloadRowMarkup({
    id: 44,
    title: 'Media download',
    status: 'running',
    stage: 'Validando',
    detail: 'Comprobando muestras reproducibles…',
    processingProgress: null,
    indeterminate: true,
    kind: 'media',
    category: 'Video',
    origin: 'youtube.com',
    progress: 99,
    downloadedBytes: 1200,
    totalBytes: 1200,
    speedBps: 0,
    etaSeconds: null
  }, 0, null, null, null, null);

  assert.match(html, /dm-progress-processing is-indeterminate/);
  assert.match(html, />—</);
});


test('validation progress changes invalidate the live row signature', () => {
  const base = {
    id: 45,
    title: 'Media download',
    status: 'running',
    stage: 'Validando',
    detail: 'Verificando el archivo…',
    processingProgress: 30,
    indeterminate: false,
    kind: 'media',
    category: 'Video',
    origin: 'youtube.com',
    progress: 99,
    downloadedBytes: 1200,
    totalBytes: 1200,
    speedBps: 0,
    etaSeconds: null
  };
  const first = downloadRowState(base).liveSignature;
  const second = downloadRowState({ ...base, processingProgress: 31 }).liveSignature;

  assert.notEqual(first, second);
});

test('stored preview capacity is accepted only while its measurement is fresh', () => {
  const now = 1_700_000_000_000;
  const maxAge = 30 * 60 * 1000;

  assert.equal(freshPreviewCapacityMbps({ observedMbps: 18, updatedAt: now }, now), 18);
  assert.equal(freshPreviewCapacityMbps({ observedMbps: 18, updatedAt: now - maxAge }, now), 18);
  assert.equal(freshPreviewCapacityMbps({ observedMbps: 18, updatedAt: now - maxAge - 1 }, now), 0);
  assert.equal(freshPreviewCapacityMbps({ observedMbps: 18 }, now), 0);
  assert.equal(freshPreviewCapacityMbps({ observedMbps: 18, updatedAt: now + 1 }, now), 0);
  assert.equal(freshPreviewCapacityMbps({ observedMbps: 'not-a-number', updatedAt: now }, now), 0);
});

function playlistDomHarness(useCssEscape) {
  const rows = [
    { dataset: { playlistId: 'item-1' }, size: { textContent: 'old one' } },
    { dataset: { playlistId: 'item-2' }, size: { textContent: 'old two' } }
  ];
  for (const row of rows) row.querySelector = (selector) => selector === '[data-playlist-size]' ? row.size : null;
  const summary = { textContent: '' };
  let fullListQueries = 0;
  const cssEscape = (value) => value;
  globalThis.window = useCssEscape ? { CSS: { escape: cssEscape } } : {};
  globalThis.CSS = useCssEscape ? { escape: cssEscape } : undefined;
  globalThis.document = {
    querySelector(selector) {
      const match = selector.match(/^\[data-playlist-id="([^"]+)"\]$/);
      return match ? rows.find((row) => row.dataset.playlistId === match[1]) || null : null;
    },
    querySelectorAll(selector) {
      if (selector === '[data-playlist-id]') {
        fullListQueries += 1;
        return rows;
      }
      return selector === '[data-playlist-size-summary]' ? [summary] : [];
    }
  };
  configurePlaylist({
    getAppState: () => ({
      playlistItems: [
        { id: 'item-1', selected: true, filesize: 100, filesizeEstimated: false, sizeStatus: 'known' },
        { id: 'item-2', selected: true, filesize: 200, filesizeEstimated: false, sizeStatus: 'known' }
      ]
    }),
    mediaSizeLabel: (bytes) => `${bytes} B`
  });
  return { rows, summary, fullListQueries: () => fullListQueries };
}

test('playlist size updates repaint only the changed row when CSS.escape is available', () => {
  const original = { window: globalThis.window, CSS: globalThis.CSS, document: globalThis.document };
  try {
    const dom = playlistDomHarness(true);
    paintPlaylistSizeDom('item-1');
    assert.equal(dom.rows[0].size.textContent, '100 B');
    assert.equal(dom.rows[1].size.textContent, 'old two');
    assert.equal(dom.fullListQueries(), 0);
    assert.equal(dom.summary.textContent, '300 B');
  } finally {
    if (original.window === undefined) delete globalThis.window; else globalThis.window = original.window;
    if (original.CSS === undefined) delete globalThis.CSS; else globalThis.CSS = original.CSS;
    if (original.document === undefined) delete globalThis.document; else globalThis.document = original.document;
  }
});

test('playlist size update keeps the row-search fallback when CSS.escape is unavailable', () => {
  const original = { window: globalThis.window, CSS: globalThis.CSS, document: globalThis.document };
  try {
    const dom = playlistDomHarness(false);
    paintPlaylistSizeDom('item-2');
    assert.equal(dom.rows[0].size.textContent, 'old one');
    assert.equal(dom.rows[1].size.textContent, '200 B');
    assert.equal(dom.fullListQueries(), 1);
    assert.equal(dom.summary.textContent, '300 B');
  } finally {
    if (original.window === undefined) delete globalThis.window; else globalThis.window = original.window;
    if (original.CSS === undefined) delete globalThis.CSS; else globalThis.CSS = original.CSS;
    if (original.document === undefined) delete globalThis.document; else globalThis.document = original.document;
  }
});
