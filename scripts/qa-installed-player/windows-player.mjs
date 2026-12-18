import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { setTimeout as wait } from 'node:timers/promises';

const [pid, db, media, source] = process.argv.slice(2);
const runner = 'scripts/qa-installed-player/windows-native.py';
const cdp = 'http://127.0.0.1:19322/json/list';
const clients = new Set();
const native = (action, ...args) => execFileSync('python', [runner, action, pid, ...args.map(String)], { encoding: 'utf8', timeout: 10000 }).trim();
const state = () => JSON.parse(native('state'));
async function retry(label, fn, limit = 15000) {
  let error;
  const deadline = Date.now() + limit;
  do {
    try {
      const result = await fn();
      if (result) return result;
    } catch (e) { error = e; }
    await wait(150);
  } while (Date.now() < deadline);
  throw new Error('Timed out: ' + label + (error ? '; ' + error.message : ''));
}
const targets = async () => (await (await fetch(cdp, { signal: AbortSignal.timeout(2000) })).json()).filter(x => x.type === 'page');
async function connect(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  clients.add(socket);
  await Promise.race([new Promise((ok, fail) => {
    socket.addEventListener('open', ok, { once: true });
    socket.addEventListener('error', fail, { once: true });
  }), wait(5000).then(() => { throw new Error('Could not reach installed WebView2'); })]);
  let id = 0;
  return expression => new Promise((resolve, reject) => {
    const request = ++id;
    const timeout = setTimeout(() => { socket.removeEventListener('message', receive); reject(new Error('WebView2 evaluation timed out')); }, 5000);
    const receive = e => {
      const message = JSON.parse(e.data);
      if (message.id !== request) return;
      clearTimeout(timeout);
      socket.removeEventListener('message', receive);
      if (message.error || message.result.exceptionDetails) {
        reject(new Error(message.error?.message ?? message.result.exceptionDetails.exception?.description ?? message.result.exceptionDetails.text));
      } else resolve(message.result.result.value);
    };
    socket.addEventListener('message', receive);
    socket.send(JSON.stringify({ id: request, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true } }));
  });
}
const playerTarget = () => targets().then(xs => xs.find(t => new URL(t.url).pathname.endsWith('/player/index.html')));
try {
  const main = await connect(await retry('installed CDM window', async () => (await targets()).find(t => /tauri\.localhost/.test(t.url) && !t.url.includes('/player/')), 30000));
  await retry('installed native command bridge', () => main('!!window.__TAURI__?.core?.invoke'));
  const id = Number(execFileSync('python', [runner, 'seed', db, media, source], { encoding: 'utf8', timeout: 15000 }));
  assert.ok(id > 0);
  const open = async () => {
    await main('window.__TAURI__.core.invoke("open_media_player",{jobId:' + id + '})');
    const target = await retry('installed native player window', playerTarget);
    const player = await connect(target);
    await retry('fixture video ready inside installed native player', () => player('document.querySelector("video")?.videoWidth > 0 && document.querySelector("main")?.dataset.playerState === "ready"'));
    await player('(()=>{const video=document.querySelector("video"); video.loop=true; return video.play().then(()=>true);})()');
    await retry('real playhead advances', () => player('document.querySelector("video").currentTime > 0.2'));
    return { target, player };
  };
  const screen = p => p('[innerWidth,innerHeight]');
  const move = async (p, x, y) => {
    const [w, h] = await screen(p);
    native('move', Math.floor(x*w), Math.floor(y*h), w, h);
  };
  const click = async (p, selector) => {
    const point = await retry('a visible clickable ' + selector, () => p('(()=>{const a=document.querySelector(' + JSON.stringify(selector) + '); if(!a)return null; const b=a.getBoundingClientRect(),x=b.x+b.width/2,y=b.y+b.height/2;return a.contains(document.elementFromPoint(x,y))?[x,y,innerWidth,innerHeight]:null;})()'));
    native('click', ...point);
  };
  const { target, player } = await open();
  await move(player, 0.4, 0.4);
  await click(player, '[data-window-action="maximize"]');
  await retry('OS reports maximized window', () => state().maximized);
  const maximized = state();
  await move(player, 0.45, 0.46);
  await retry('chrome hides after pointer leaves controls', () => player('Number(getComputedStyle(document.querySelector(".player-titlebar")).opacity) < 0.05'));
  await player('window.qaTrustedMove=false; document.addEventListener("pointermove",e=>{if(e.isTrusted) window.qaTrustedMove=true},{once:true}); true');
  await move(player, 0.56, 0.4);
  await retry('physical mouse restores player title bar', () => player('window.qaTrustedMove && Number(getComputedStyle(document.querySelector(".player-titlebar")).opacity)>0.95'));
  assert.deepEqual(state(), maximized);
  await click(player, '[data-window-action="close"]');
  await retry('native Close removes the exact WebView', async () => !(await targets()).some(x => x.id === target.id));
  console.log('PASS_MAXIMIZED_CLOSE: real pointer restored and closed the maximized native player without resizing');

  const second = (await open()).player;
  await move(second, 0.45, 0.45);
  await click(second, '[data-player-action="fullscreen"]');
  await retry('separate fullscreen mode entered', () => second('document.querySelector("main").dataset.playerFullscreen === "on"'));
  native('escape');
  await retry('physical Escape exits fullscreen', () => second('document.querySelector("main").dataset.playerFullscreen === "off"'));
  console.log('PASS_FULLSCREEN_ESCAPE: physical Escape exited native player fullscreen');
} finally {
  for (const socket of clients) socket.close();
}
