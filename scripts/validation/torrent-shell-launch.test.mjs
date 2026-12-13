import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { configureExtension, processExtensionBridgeRequests } from '../../app-ui/modules/extension/index.js';
import { openLocalTorrentIntake } from '../../app-ui/download-manager/index.js';
import { runtimeState } from '../../app-ui/download-manager/state.js';

test('a Windows shell file opens confirmation in Torrents, with no download started', async () => {
  const path = 'C:\\Test downloads\\Linux image ñ.torrent';
  const app = {activeSection:'Settings', backgroundLaunch:true};
  const request = {action:'open_local_torrent', origin:'windows-file-open', payload:{path}};
  const windowBefore = globalThis.window;
  globalThis.window = {setTimeout: (callback) => setTimeout(callback, 0)};
  const commands = [];
  configureExtension({
    getAppState: () => app,
    openLocalTorrentIntake,
    invoke: async cmd => {
      commands.push(cmd);
      return cmd === 'drain_extension_bridge_requests' ? [request] : undefined;
    }
  });
  try {
    runtimeState.modal = 'delete';  // Do not discard the user's open dialog.
    await processExtensionBridgeRequests();
    assert.equal(runtimeState.modal, 'delete');
    assert.equal(app.extensionBridgePendingRequest, request);
    runtimeState.modal = '';
    await processExtensionBridgeRequests();
    assert.equal(runtimeState.modal, 'torrent');
    assert.equal(runtimeState.torrentSource, path);
    assert.equal(runtimeState.preferences.section, 'torrents');
    assert.equal(app.backgroundLaunch, false);
    assert.equal(app.extensionBridgePendingRequest, null);
    assert.deepEqual(commands, ['drain_extension_bridge_requests','wake_main_window','wake_main_window']);
  } finally {
    runtimeState.modal = '';
    globalThis.window = windowBefore;
  }
});

test('NSIS advertises distinct candidates and does not replace the default', () => {
  const read = (name) => readFileSync(new URL('../../src-tauri/windows/' + name, import.meta.url), 'utf8');
  assert.match(read('hooks-test.nsh'), /CacaPlay\.CDM\.Test\.Torrent/);
  assert.doesNotMatch(read('hooks-test.nsh'), /CurrentVersion\\Run|NativeMessagingHosts/);
  assert.match(read('hooks.nsh'), /CacaPlay\.CDM\.Torrent/);
  const registration = read('torrent-association.nsh');
  assert.match(registration, /Classes\\\.torrent\\OpenWithProgids/);
  assert.match(registration, /--open-torrent "%1"/);
  assert.doesNotMatch(registration, /UserChoice|Classes\\\.torrent"\s+""/);
});

test('Linux shell file and magnet open confirmation without starting a download', async () => {
  const windowBefore = globalThis.window;
  globalThis.window = {setTimeout: callback => setTimeout(callback, 0)};
  try {
    for (const source of ['/tmp/Linux image ñ.torrent', 'magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567']) {
      const app = { activeSection: 'Settings', backgroundLaunch: true };
      const commands = [];
      configureExtension({
        getAppState: () => app,
        openLocalTorrentIntake,
        invoke: async cmd => {
          commands.push(cmd);
          return cmd === 'drain_extension_bridge_requests'
            ? [{action:'open_local_torrent', origin:'linux-desktop-open', payload:{path:source}}]
            : undefined;
        }
      });
      runtimeState.modal = '';
      await processExtensionBridgeRequests();
      assert.equal(runtimeState.modal, 'torrent');
      assert.equal(runtimeState.torrentSource, source);
      assert.equal(runtimeState.preferences.section, 'torrents');
      assert.deepEqual(commands, ['drain_extension_bridge_requests','wake_main_window','wake_main_window']);
    }
  } finally {
    runtimeState.modal = '';
    globalThis.window = windowBefore;
  }
});
