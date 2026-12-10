import assert from 'node:assert/strict';
import test from 'node:test';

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
