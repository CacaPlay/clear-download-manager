import assert from 'node:assert/strict';
import test from 'node:test';
import { runtimeState } from '../../app-ui/download-manager/state.js';
import { configureExtension, processExtensionBridgeRequests } from '../../app-ui/modules/extension/index.js';
import { torrentDialog } from '../../app-ui/download-manager/view/dialogs.js';
import { fileSelectionPayload } from '../../app-ui/download-manager/view/torrent-files.js';

test('browser torrent opens the real file selector, with no queue call', async () => {
  globalThis.window = { setTimeout, clearTimeout, localStorage: { getItem: () => null, setItem: () => {} } };
  const data = {};
  let mounted = false;
  let renderMounts = true;
  globalThis.document = { querySelector: () => mounted ? {} : null };
  const path = '/tmp/cdm-browser-abc.torrent';
  const order = [];
  let block = false;
  let fail = false;
  let danger = 'safe';
  configureExtension({
    getAppState: () => data,
    render() {
      if (runtimeState.modal === 'torrent' && renderMounts) {
        order.push('opened');
        setTimeout(() => { mounted = true; order.push('mounted'); }, 10);
      }
    },
    async invoke(command, args) {
      order.push(command);
      if (command === 'drain_extension_bridge_requests') {
        return [{
          id: 'request-42', action: 'browser_torrent_review', createdAt: Math.floor(Date.now() / 1000),
          payload: { danger, url: 'https://example.com/torrent', filename: 'C:\\Downloads\\example.torrent' }
        }];
      }
      if (command === 'prepare_browser_torrent_review') {
        if (fail) throw Error('invalid file');
        return { source: path, preview: { fingerprint: 'verified', files: [{ index: 0, path: 'one.iso', bytes: 10 }, { index: 1, path: 'notes.txt', bytes: 5 }] } };
      }
      if (command === 'respond_browser_torrent_review') assert.equal(args.opened, !block && !fail && renderMounts && danger === 'safe');
    }
  });
  await processExtensionBridgeRequests();
  assert.equal(runtimeState.preferences.section, 'torrents');
  assert.equal(runtimeState.modal, 'torrent');
  assert.match(torrentDialog(runtimeState), /example\.torrent/);
  assert.match(torrentDialog(runtimeState), /one\.iso/);
  assert.equal(order.includes('queue_torrent_download'), false);
  assert.ok(order.indexOf('mounted') < order.indexOf('respond_browser_torrent_review'));
  runtimeState.torrentSelectedFiles.delete(1);
  assert.deepEqual(fileSelectionPayload(path, runtimeState.torrentFilesPreview, runtimeState.torrentSelectedFiles),
    { fingerprint: 'verified', indexes: [0] });

  block = true;
  runtimeState.modal = 'schedule';
  order.length = 0;
  await processExtensionBridgeRequests();
  assert.equal(runtimeState.modal, 'schedule');
  assert.deepEqual(order, ['drain_extension_bridge_requests', 'respond_browser_torrent_review']);

  block = false;
  danger = 'uncommon';
  runtimeState.modal = '';
  order.length = 0;
  await processExtensionBridgeRequests();
  assert.equal(runtimeState.modal, '');
  assert.deepEqual(order, ['drain_extension_bridge_requests', 'respond_browser_torrent_review']);
  danger = 'safe';
  fail = true;
  runtimeState.modal = '';
  order.length = 0;
  await processExtensionBridgeRequests();
  assert.equal(runtimeState.modal, '');
  assert.deepEqual(order, ['drain_extension_bridge_requests', 'prepare_browser_torrent_review', 'respond_browser_torrent_review']);

  fail = false;
  mounted = false;
  renderMounts = false;
  await processExtensionBridgeRequests();
  assert.equal(runtimeState.modal, '', 'no acknowledgement when the selector never mounts');
});
