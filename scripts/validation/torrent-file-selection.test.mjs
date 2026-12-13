import assert from 'node:assert/strict';
import test from 'node:test';
import { displayTorrentSource, fileSelectionPayload, torrentFileListMarkup } from '../../app-ui/download-manager/view/torrent-files.js';
import { torrentDialog } from '../../app-ui/download-manager/view/dialogs.js';

const source = 'C:\\fixture\\sample.torrent';
const preview = {source, fingerprint:'a'.repeat(64), files:[{index:1,path:'lesson/<notes>.txt',bytes:128},{index:2,path:'lesson/example.bin',bytes:456}]};

test('serializes only a current, nonempty, explicit selection by stable one-based engine indices', () => {
  assert.deepEqual(fileSelectionPayload(source, preview, new Set([2])), {fingerprint:preview.fingerprint, indexes:[2]});
  assert.deepEqual(fileSelectionPayload(source, preview, new Set([2,1])), {fingerprint:preview.fingerprint, indexes:[1,2]});
  assert.equal(fileSelectionPayload(source + '.old', preview, new Set([2])), null);
  assert.throws(() => fileSelectionPayload(source, preview, new Set()));
  assert.throws(() => fileSelectionPayload(source, preview, new Set([2,99])));
});

test('preview uses accessible selectable labels, escapes metadata and warns about shared pieces', () => {
  const en = torrentFileListMarkup({torrentSource:source, torrentFilesPreview:preview, torrentSelectedFiles:new Set([2]),locale:'en'});
  assert.match(en,/type="checkbox"[^>]*data-dm-torrent-select-file="2"[^>]* checked/);
  assert.match(en,/&lt;notes&gt;/);
  assert.doesNotMatch(en,/<notes>/);
  assert.match(en,/shared pieces/i);
  assert.equal(torrentFileListMarkup({torrentSource:'magnet:example', torrentFilesPreview:preview,locale:'en'}), '');
});

test('torrent intake distinguishes supported local paths and magnets from web URLs and other files', async () => {
  const { torrentSourceKind } = await import('../../app-ui/download-manager/view/torrent-files.js');
  assert.equal(torrentSourceKind('magnet:?xt=urn:btih:' + 'a'.repeat(40)), 'magnet');
  assert.equal(torrentSourceKind('C:/Downloads/Example.TORRENT'), 'file');
  assert.equal(torrentSourceKind('D:\\Examples\\Example.torrent'), 'file');
  assert.equal(torrentSourceKind('/tmp/example.torrent'), 'file');
  assert.equal(torrentSourceKind('https://example.org/example.torrent'), null);
  assert.equal(torrentSourceKind('example.torrent'), null);
  assert.equal(torrentSourceKind('C:/Downloads/file.zip'), null);
});

test('torrent input displays friendly Windows paths without changing the native review source', () => {
  const extendedSource = String.raw`\\?\D:\fixture\sample.torrent`;
  const extendedUnc = String.raw`\\?\UNC\host\share\sample.torrent`;
  assert.equal(displayTorrentSource(extendedSource), String.raw`D:\fixture\sample.torrent`);
  assert.equal(displayTorrentSource(extendedUnc), String.raw`\\host\share\sample.torrent`);
  assert.equal(displayTorrentSource(source), source);
  const nativePreview = { ...preview, source: extendedSource };
  const state = { torrentSource: extendedSource, torrentFilesPreview: nativePreview, torrentSelectedFiles: new Set([2]), locale: 'en' };
  const markup = torrentDialog(state);
  assert.ok(markup.includes(`value="${displayTorrentSource(extendedSource)}"`));
  assert.ok(!markup.includes(extendedSource));
  assert.match(markup, /data-dm-torrent-file-toolbar hidden/);
  assert.deepEqual(fileSelectionPayload(state.torrentSource, nativePreview, state.torrentSelectedFiles), { fingerprint: preview.fingerprint, indexes: [2] });
});


test('reuse controls require a libtorrent review and keep sharing optional', () => {
  const state = { torrentSource: source, torrentFilesPreview: preview, torrentSelectedFiles: new Set([2]), locale: 'en' };
  assert.doesNotMatch(torrentDialog(state), /data-dm-torrent-adopt/);
  state.torrentFilesPreview = { ...preview, can_reuse_existing: true };
  assert.match(torrentDialog(state), /Reuse existing files/);
  assert.doesNotMatch(torrentDialog(state), /data-dm-torrent-adopt-seed/);
  state.torrentAdoption = { directory: 'D:/personal/<source>' };
  assert.match(torrentDialog(state), /personal\/&lt;source&gt;/);
  assert.match(torrentDialog(state), /originals stay untouched/);
  assert.doesNotMatch(torrentDialog(state), /data-dm-torrent-adopt-seed checked/);
  state.torrentAdoption.seedForThirtyMinutes = true;
  assert.match(torrentDialog(state), /data-dm-torrent-adopt-seed checked/);
  state.torrentBusy = true;
  assert.match(torrentDialog(state), /Copying existing files/);
});
