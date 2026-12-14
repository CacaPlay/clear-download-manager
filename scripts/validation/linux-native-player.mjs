import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';

const endpoint = 'http://127.0.0.1:4474';
const elementKey = 'element-6066-11e4-a52e-4f735466cecf';

async function waitFor(label, check, timeout = 35_000) {
  const deadline = Date.now() + timeout;
  let failure;
  do {
    try {
      const result = await check();
      if (result) return result;
    } catch (error) {
      failure = error;
    }
    await sleep(200);
  } while (Date.now() < deadline);
  throw new Error(label, { cause: failure });
}

async function command(route, method = 'GET', body, timeout = 12_000) {
  const response = await fetch(endpoint + route, {
    method, signal: AbortSignal.timeout(timeout),
    ...(body === undefined ? {} : {
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body)
    })
  });
  const { value } = await response.json();
  if (!response.ok || value?.error) {
    throw new Error('WebDriver ' + method + ' ' + route + ': ' + (value?.error || response.status));
  }
  return value;
}

export async function startLinuxNativePlayer(launcher, application, environment, cwd) {
  assert.equal(process.platform, 'linux');
  const driver = spawn(launcher, ['--port', '4474', '--native-port', '4475'], {
    cwd, env: environment, stdio: ['ignore', 'pipe', 'pipe']
  });
  let logs = '';
  let driverError;
  for (const stream of [driver.stdout, driver.stderr]) {
    stream.on('data', (chunk) => { logs = (logs + String(chunk)).slice(-4000); });
  }
  driver.on('error', (error) => { driverError = error; });
  let session;
  const alive = () => {
    if (driverError || driver.exitCode !== null || driver.signalCode !== null) {
      throw new Error('Native WebDriver exited before the test completed.', { cause: driverError });
    }
  };
  const close = async () => {
    try {
      if (session) await command('/session/' + session, 'DELETE');
    } finally {
      if (driver.pid && driver.exitCode === null && driver.signalCode === null) driver.kill('SIGTERM');
    }
  };
  try {
    await waitFor('The native WebDriver did not start.', () => {
      alive();
      return command('/status').then((status) => status?.ready === true);
    });
    const value = await command('/session', 'POST', {
      capabilities: { alwaysMatch: { 'tauri:options': { application } } }
    }, 45_000);
    session = value?.sessionId;
    assert.ok(session, 'A real native application session is required.');
    const route = '/session/' + session;
    const call = (suffix, method, body) => command(route + suffix, method, body);
    const run = (script, ...args) => call('/execute/sync', 'POST', { script, args });
    const handles = () => call('/window/handles');
    const switchTo = (handle) => call('/window', 'POST', { handle });
    const click = async (selector) => {
      const id = await waitFor('Control not found: ' + selector,
        () => call('/element', 'POST', { using: 'css selector', value: selector })
          .then((element) => element[elementKey]));
      await call('/element/' + id + '/click', 'POST', {});
    };
    const state = (selector) => run(
      'const m = document.querySelector(arguments[0]); return m && {ready:m.readyState, time:m.currentTime, duration:m.duration, width:m.videoWidth || 0, height:m.videoHeight || 0, error:m.error?.code || 0, source:m.currentSrc, paused:m.paused, ended:m.ended, seeking:m.seeking};',
      selector);
    return {
      alive, close,
      async checkPlaylist({ batchId, expectVideo, fixturePort }) {
        alive();
        assert.ok(Number.isSafeInteger(batchId) && batchId > 0);
        const initial = new Set(await handles());
        await click('[data-dm-open-playlist-player="' + batchId + '"]');
        await waitFor('Native player window did not appear.', async () => {
          for (const handle of await handles()) {
            if (initial.has(handle)) continue;
            await switchTo(handle);
            if (await run('return Boolean(document.querySelector(".player-shell"));')) return true;
          }
          return false;
        });
        const selector = expectVideo ? '.player-video' : '.player-audio';
        const readReady = (oldSource) => waitFor('Local media did not load in WebKitGTK.', async () => {
          const media = await state(selector);
          if (!media) return false;
          assert.equal(media.error, 0, 'WebKitGTK reported a media decode/network error.');
          return media.ready >= 2 && media.duration >= 4 && media.source !== oldSource && media;
        });
        const verifySource = (source) => {
          const url = new URL(source);
          assert.equal(url.protocol, 'http:');
          assert.equal(url.hostname, '127.0.0.1');
          assert.ok(url.port && Number(url.port) !== fixturePort,
            'The renderer must use native playback transport, not the remote download fixture.');
        };
        const loaded = await readReady(null);
        verifySource(loaded.source);
        if (expectVideo) assert.ok(loaded.width >= 320 && loaded.height >= 180);
        if (loaded.paused || loaded.ended) await click('[data-player-action="play"]');
        const progressing = await waitFor('Real media clock did not advance.', async () => {
          const media = await state(selector);
          return media && !media.paused && media.time > 0.35 && media;
        }, 10_000);
        const seek = Math.min(4, progressing.duration - 1);
        await run('const m = document.querySelector(arguments[0]); m.pause(); m.currentTime = arguments[1];', selector, seek);
        await waitFor('Native media seek did not finish.', async () => {
          const media = await state(selector);
          return media && !media.seeking && media.ready >= 2 && Math.abs(media.time - seek) < 0.25;
        }, 10_000);
        await click('[data-player-action="next-track"]');
        const next = await readReady(loaded.source);
        verifySource(next.source);
        assert.notEqual(next.source, loaded.source, 'Playlist switch must replace the native media URL.');
        return { backend: 'WebKitGTK', format: expectVideo ? 'MP4' : 'MP3', decoded: true, seekSeconds: seek, switchedTrack: true };
      }
    };
  } catch (error) {
    await close().catch(() => {});
    const tail = logs.trim().split('\n').filter((line) => !/http:\/\/127\.0\.0\.1:\d+/i.test(line)).join('\n');
    throw new Error(error.message + (tail ? '\nWebDriver: ' + tail.slice(-1500) : ''), { cause: error });
  }
}
