import assert from 'node:assert/strict';
import test from 'node:test';
import { classifyPreviewFailure, selectPreviewAttempt } from '../../app-ui/player/preview-failure.js';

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
