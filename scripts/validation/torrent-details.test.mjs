import assert from 'node:assert/strict';
import test from 'node:test';
import { formatTorrentSwarm, parseTorrentLimits, torrentDetailsDialog } from '../../app-ui/download-manager/view/torrent-details.js';

test('reports actual zero values while withholding unavailable or inactive metrics', () => {
  assert.deepEqual(formatTorrentSwarm({status:'running', swarm:{connections:0, seeders:0, uploadBytesPerSecond:0, uploadedBytes:0}}, 'en'),
    {connections:'0', seeders:'0', uploadRate:'0 B/s', uploaded:'0 B'});
  assert.deepEqual(formatTorrentSwarm({status:'running', swarm:{connections:null, seeders:2}}, 'en'),
    {connections:'—', seeders:'2', uploadRate:'—', uploaded:'—'});
  assert.deepEqual(formatTorrentSwarm({status:'paused', swarm:{connections:10, seeders:2, uploadBytesPerSecond:128, uploadedBytes:13}}, 'es'),
    {connections:'—', seeders:'—', uploadRate:'—', uploaded:'—'});
});

test('accepts explicit integer limits, rejecting ambiguous or overflowed values', () => {
  assert.deepEqual(parseTorrentLimits('', '0'), {maxPeers:null, downloadBytesPerSecond:null, uploadBytesPerSecond:null, seedMinutes:null});
  assert.deepEqual(parseTorrentLimits('42', '128', '256', '90'), {maxPeers:42, downloadBytesPerSecond:262144, uploadBytesPerSecond:131072, seedMinutes:90});
  for (const inputs of [['256.1','1'], ['0','1'], ['257','1'], ['50','1e4'], ['50','1048577'], ['50','-1'], ['50','128','1.5'], ['50','128','1048577'], ['50','128','256','1441']]) {
    assert.equal(parseTorrentLimits(...inputs), null);
  }
});

test('renders localized dialog and safely escapes the torrent title', () => {
  const job = {id:3, kind:'torrent', title:'<unsafe>'};
  const en = torrentDetailsDialog(job, 'en');
  const es = torrentDetailsDialog(job, 'es');
  assert.match(en, /Connected seeders/);
  assert.match(en, /Pause and resume/);
  assert.match(es, /Semillas conectadas/);
  assert.doesNotMatch(en, /<unsafe>/);
  assert.match(en, /&lt;unsafe&gt;/);
  assert.match(en, /label for="dm-torrent-limit-peers"/);
  assert.equal(torrentDetailsDialog({...job, kind:'audio'}, 'es'), '');
});
