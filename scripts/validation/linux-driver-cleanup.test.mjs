import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

if (process.platform === 'linux') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'cdm-driver-cleanup-'));
  try {
    const launcher = path.join(dir, 'fake-driver');
    const marker = path.join(dir, 'child.pid');
    const module = new URL('./linux-native-player.mjs', import.meta.url).href;
    fs.writeFileSync(launcher, '#!' + process.execPath + '\n' + `
const http = require('node:http');
const fs = require('node:fs');
const { spawn } = require('node:child_process');
const child = spawn(process.execPath, ['-e', 'process.on("SIGTERM", () => {}); setInterval(() => {}, 1000);'], { stdio: 'inherit' });
fs.writeFileSync(process.env.DRIVER_MARKER, String(child.pid));
http.createServer((req, res) => {
  const value = req.method === 'POST' ? { sessionId: 'test' } : { ready: true };
  res.end(JSON.stringify({ value }));
}).listen(4474, '127.0.0.1');
`, { mode: 0o700 });
    const worker = `
      import { startLinuxNativePlayer } from ${JSON.stringify(module)};
      const driver = await startLinuxNativePlayer(process.argv[1], '', process.env, process.cwd());
      await driver.close();
      console.log('close returned');
    `;
    const run = spawnSync(process.execPath, ['--input-type=module', '-e', worker, launcher], {
      env: { ...process.env, DRIVER_MARKER: marker }, timeout: 7500, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe']
    });
    assert.ifError(run.error);
    assert.equal(run.status, 0, run.stderr);
    assert.match(run.stdout, /close returned/);
    const pid = Number(fs.readFileSync(marker, 'utf8'));
    assert.ok(pid > 1, 'fixture must start a real descendant');
    let state;
    try { state = fs.readFileSync('/proc/' + pid + '/stat', 'utf8').split(') ')[1][0]; }
    catch (error) { if (error.code !== 'ENOENT') throw error; }
    assert.ok(!state || state === 'Z' || state === 'X', 'driver descendant must be stopped');
    console.log('OK: WebDriver cleanup stops a TERM-resistant descendant with inherited pipes.');
  } finally {
    const marker = path.join(dir, 'child.pid');
    if (fs.existsSync(marker)) {
      const pid = Number(fs.readFileSync(marker, 'utf8'));
      if (pid > 1) {
        try { process.kill(pid, 'SIGKILL'); } catch (error) { if (error.code !== 'ESRCH') throw error; }
      }
    }
    fs.rmSync(dir, { recursive: true, force: true });
  }
}
