import assert from 'node:assert/strict';
import test from 'node:test';
import * as media from '../../app-ui/download-manager/core/model.js';

const clip = { status: 'completed', kind: 'video', destination: 'C:\\Downloads\\clip.MKV' };

test('only completed local video files are offered the player choice', () => {
  assert.equal(media.isCompletedLocalVideo?.(clip), true);
  for (const job of [
    { ...clip, status: 'running' },
    { ...clip, destination: '' },
    { ...clip, destination: 'https://example.org/clip.mkv' },
    { ...clip, destination: 'C:\\Downloads\\clip.exe', extension: 'mkv' },
    { ...clip, destination: 'C:\\Downloads\\clip.mp3' },
    { ...clip, kind: 'playlist' }
  ]) assert.equal(media.isCompletedLocalVideo(job), false);
});

import {
  LOCAL_VIDEO_PLAYER_KEY, loadLocalVideoPlayerPreference, openDownloadedMedia, saveLocalVideoPlayerPreference
} from '../../app-ui/modules/media/local-video-player.js';

test('only successful Always choice persists; cancel, failures and unrelated files do not use it', async (t) => {
  const storage = new Map([[LOCAL_VIDEO_PLAYER_KEY, 'unexpected']]);
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: {
      getItem: (key) => storage.get(key),
      setItem: (key, value) => storage.set(key, value),
      removeItem: (key) => storage.delete(key)
    }
  });
  t.after(() => {
    if (previous) Object.defineProperty(globalThis, 'localStorage', previous);
    else delete globalThis.localStorage;
  });
  const calls = [];
  const invoke = (...args) => calls.push(args);
  assert.equal(loadLocalVideoPlayerPreference(), 'ask');
  await openDownloadedMedia(11, clip, { invoke, choose: () => '' });
  assert.deepEqual(calls, []);
  await assert.rejects(openDownloadedMedia(11, clip, {
    invoke: () => { throw new Error('Missing file'); },
    choose: () => ({ choice: 'windows', remember: true })
  }), /Missing file/);
  assert.equal(loadLocalVideoPlayerPreference(), 'ask');
  await openDownloadedMedia(11, clip, { invoke, choose: () => ({ choice: 'windows', remember: true }) });
  assert.deepEqual(calls.pop(), ['open_local_video_with_windows', { path: clip.destination }]);
  assert.equal(loadLocalVideoPlayerPreference(), 'windows');
  saveLocalVideoPlayerPreference('ask');
  await openDownloadedMedia(11, clip, { invoke, choose: () => ({ choice: 'builtin', remember: false }) });
  assert.deepEqual(calls.pop(), ['open_media_player', { jobId: 11 }]);
  assert.equal(loadLocalVideoPlayerPreference(), 'ask');
  saveLocalVideoPlayerPreference('windows');
  const unexpectedPrompt = () => { throw new Error('Unexpected prompt'); };
  await openDownloadedMedia(11, clip, { invoke, choose: unexpectedPrompt });
  assert.deepEqual(calls.pop(), ['open_local_video_with_windows', { path: clip.destination }]);
  await openDownloadedMedia(12, { ...clip, destination: 'C:\\Downloads\\sound.mp3' }, { invoke, choose: unexpectedPrompt });
  assert.deepEqual(calls.pop(), ['open_media_player', { jobId: 12 }]);
  saveLocalVideoPlayerPreference('ask');
  assert.equal(loadLocalVideoPlayerPreference(), 'ask');
});

test('self association is explained and is never retried in the integrated player', async (t) => {
  const storage = new Map();
  const prior = globalThis.localStorage;
  globalThis.localStorage = {
    getItem: (key) => storage.get(key),
    setItem: (key, value) => storage.set(key, value)
  };
  t.after(() => { if (prior == null) delete globalThis.localStorage; else globalThis.localStorage = prior; });
  const calls = [];
  await assert.rejects(openDownloadedMedia(11, clip, {
    invoke: async (command) => { calls.push(command); throw 'WINDOWS_VIDEO_HANDLER_IS_CDM'; },
    choose: () => ({ choice: 'windows', remember: true }),
    translate: (key) => key === 'localVideoPlayerWindowsSelfAssociation' ? 'Change the default app for this extension in Windows.' : key
  }), /Change the default app for this extension in Windows/);
  assert.deepEqual(calls, ['open_local_video_with_windows']);
  assert.equal(loadLocalVideoPlayerPreference(), 'ask');
});
