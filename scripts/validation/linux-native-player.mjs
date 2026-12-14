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
    cwd, env: environment, detached: true, stdio: ['ignore', 'pipe', 'pipe']
  });
  const driverClosed = new Promise((resolve) => driver.once('close', () => resolve(true)));
  // The launcher exists in a private process group with WebKitWebDriver and
  // its app children. Killing only the launcher can leave inherited pipes open.
  const signalGroup = (signal) => {
    if (!driver.pid) return;
    try { process.kill(-driver.pid, signal); }
    catch (error) { if (error.code !== 'ESRCH') throw error; }
  };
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
      if (session) await command('/session/' + session, 'DELETE', undefined, 4_000);
    } finally {
      signalGroup('SIGTERM');
      await sleep(700);
      signalGroup('SIGKILL');
      const deadline = AbortSignal.timeout(2_000);
      const closed = await Promise.race([
        driverClosed,
        new Promise((resolve) => {
          if (deadline.aborted) resolve(false);
          else deadline.addEventListener('abort', () => resolve(false), { once: true });
        })
      ]);
      if (!closed) {
        driver.stdout.destroy();
        driver.stderr.destroy();
        driver.unref();
        throw new Error('Native WebDriver process or inherited pipes did not close.');
      }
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
    const press = (key) => call('/actions', 'POST', {
      actions: [{
        type: 'key', id: 'native-player-keyboard',
        actions: [{ type: 'keyDown', value: key }, { type: 'keyUp', value: key }]
      }]
    });
    const state = (selector) => run(
      'const m = document.querySelector(arguments[0]); const shell = document.querySelector(".player-shell"); return m && {' +
      'ready:m.readyState, network:m.networkState, time:m.currentTime, duration:m.duration, width:m.videoWidth || 0, height:m.videoHeight || 0, ' +
      'error:m.error?.code || 0, source:m.currentSrc, assigned:m.getAttribute("src"), paused:m.paused, ended:m.ended, seeking:m.seeking, ' +
      'shellState:shell?.dataset.playerState, mediaKind:shell?.dataset.mediaKind, ' +
      'supported:m.canPlayType(m.tagName === "VIDEO" ? "video/mp4" : "audio/mpeg")};',
      selector);
    return {
      alive, close,
      diagnostics: () => logs.split('\n')
        .flatMap((line) => line.match(/cdm-playback-ci stage=[a-z-]+(?: errno=-?\d+)?$/)?.[0] || [])
        .slice(-12),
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
        let last;
        const sample = async () => {
          last = await state(selector);
          assert.equal(last?.error || 0, 0, 'WebKitGTK reported a media decode/network error.');
          return last;
        };
        let transport = 'not-probed';
        const verifySource = (source) => {
          let url;
          try { url = new URL(source); } catch {}
          if (url?.protocol !== 'http:' || url.hostname !== '127.0.0.1' || !url.port
            || Number(url.port) === fixturePort || url.username || url.password || url.search
            || url.hash || !/^\/[0-9a-f]{64}$/.test(url.pathname)) {
            throw new Error('Renderer did not assign the authenticated native loopback source.');
          }
          return url;
        };
        const probeRange = async (url) => {
          transport = 'request-pending';
          let response;
          try {
            response = await fetch(url, {
              headers: { Range: 'bytes=0-15' }, signal: AbortSignal.timeout(5_000), redirect: 'error'
            });
            transport = 'HTTP ' + response.status;
            const type = response.headers.get('content-type');
            if (response.status !== 206 || !/^bytes 0-15\/\d+$/.test(response.headers.get('content-range') || '')
              || type !== (expectVideo ? 'video/mp4' : 'audio/mpeg') || (await response.arrayBuffer()).byteLength !== 16) {
              throw new Error('Invalid native media range response.');
            }
          } catch {
            if (transport === 'request-pending') transport = 'request-failed';
            throw new Error('Native media transport did not return the expected range.');
          }
        };
        const startTrack = async (oldSource) => {
          const assigned = await waitFor('Local player did not assign a new media source.', async () => {
            const media = await sample();
            return media?.assigned && media.assigned !== oldSource && media;
          });
          const url = verifySource(assigned.assigned);
          // WebKitGTK honors preload=metadata and can wait for a user gesture
          // before exposing anything beyond HAVE_METADATA. Use the player's Space shortcut as the user gesture.
          if (assigned.paused || assigned.ended) await press('\uE00D');
          await probeRange(url);
          const progressing = await waitFor('Real media clock did not advance in WebKitGTK.', async () => {
            const media = await sample();
            return media && media.assigned === assigned.assigned && media.source === assigned.assigned
              && media.ready >= 2 && Number.isFinite(media.duration) && media.duration >= 4
              && !media.paused && media.time > 0.35 && media;
          }, 12_000);
          if (expectVideo) assert.ok(progressing.width >= 320 && progressing.height >= 180);
          return progressing;
        };
        try {
          // Opening a playlist intentionally opens its chooser without
          // starting a track. Select the first completed fixture as a user.
          await click('[data-player-playlist-panel][aria-hidden="false"] [data-player-playlist-index="0"]:enabled');
          const progressing = await startTrack(null);
          const seek = Math.min(4, progressing.duration - 1);
          await run('const m = document.querySelector(arguments[0]); m.pause(); m.currentTime = arguments[1];', selector, seek);
          await waitFor('Native media seek did not finish.', async () => {
            const media = await sample();
            return media && !media.seeking && media.ready >= 1 && Math.abs(media.time - seek) < 0.25;
          }, 10_000);
          // Play and Next can be hidden by the player's auto-hiding chrome.
          // Drive the app's real Space / N keyboard shortcuts with WebDriver.
          await press('\uE00D');
          await waitFor('Playback did not resume after the seek.', async () => {
            const media = await sample();
            return media && !media.paused && media.ready >= 2 && media.time > seek + 0.15;
          }, 10_000);
          await run('document.querySelector(arguments[0]).pause();', selector);
          await press('n');
          await startTrack(progressing.assigned);
          return { backend: 'WebKitGTK', format: expectVideo ? 'MP4' : 'MP3', decoded: true, seekSeconds: seek, switchedTrack: true };
        } catch (error) {
          const safeState = last && {
            shell: last.shellState, kind: last.mediaKind, ready: last.ready, network: last.network,
            duration: last.duration, currentTime: last.time, mediaError: last.error,
            canPlayType: last.supported, assigned: Boolean(last.assigned), currentSrc: Boolean(last.source),
            paused: last.paused, ended: last.ended, transport
          };
          // Never print the lease URL, request headers, or local file paths.
          throw new Error(error.message + ' State: ' + JSON.stringify(safeState || { transport }), { cause: error.cause });
        }
      }
    };
  } catch (error) {
    await close().catch(() => {});
    const tail = logs.trim().split('\n').filter((line) => !/http:\/\/127\.0\.0\.1:\d+/i.test(line)).join('\n');
    throw new Error(error.message + (tail ? '\nWebDriver: ' + tail.slice(-1500) : ''), { cause: error });
  }
}
