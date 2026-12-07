import assert from 'node:assert/strict';
import test from 'node:test';

import { downloadRowMarkup } from '../../app-ui/download-manager/view/unified.js';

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
  assert.match(html, /HTTP Error 403: Forbidden/);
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
