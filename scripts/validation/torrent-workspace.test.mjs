import assert from 'node:assert/strict';
import test from 'node:test';
import { jobsForSection, normalizePreferences, sectionForLayout } from '../../app-ui/download-manager/core/model.js';
import { renderZenSidebar } from '../../app-ui/download-manager/view/zen-sidebar.js';
import { torrentPanelMarkup, torrentWorkspaceJobs } from '../../app-ui/download-manager/view/torrent-workspace.js';

test('Torrents is a persisted section separate from the general Downloads workspace', () => {
  const preferences = normalizePreferences({ section: 'torrents', category: '__running', filter: 'running' });
  const jobs = [{id: 1, kind: 'torrent', status: 'paused'}, {id: 3, kind: 'torrent', status: 'queued'}, {id: 4, kind: 'audio'}];
  assert.equal(sectionForLayout(preferences), 'torrents');
  assert.deepEqual(jobsForSection(jobs, preferences).map((job) => job.id), [1, 3]);
  assert.deepEqual(torrentWorkspaceJobs(jobs).map((job) => job.id), [3, 1]);
  const markup = renderZenSidebar({ jobs, preferences, locale: 'en' });
  assert.match(markup, /data-dm-section="torrents" aria-current="page"/);
  assert.match(markup, /role="tablist"/);
  assert.match(markup, /Add torrent/);
  assert.doesNotMatch(markup, /class="dm-download-area/);
});

test('uses engine fields, labels known zeros and keeps pending and unsupported distinct', () => {
  assert.match(torrentPanelMarkup('files', { filesStatus:'pending' }, 'en'), /verified the metadata/);
  assert.match(torrentPanelMarkup('files', { filesStatus:'unsupported' }, 'es'), /no admite una lista/);
  const files = torrentPanelMarkup('files', { filesStatus:'available', files:[{path:'<b>demo</b>', bytes:0, selected:false}, {path:'other', bytes:null}] }, 'en');
  assert.match(files, /&lt;b&gt;demo&lt;\/b&gt;/);
  assert.doesNotMatch(files, /<b>demo/);
  assert.match(files, /0 B/);
  assert.match(files, />No</);
  assert.match(files, />—</);
  const connections = torrentPanelMarkup('connections', { status:'running', swarm:{connections:0} }, 'en');
  assert.match(connections, /<dd>0<\/dd>/);
  assert.match(connections, /<dd>—<\/dd>/);
  const trackers = torrentPanelMarkup('trackers', { trackerStatus:'available', trackers:[{endpoint:'udp://127.0.0.1:3624', tier:1}] }, 'en');
  assert.match(trackers, /udp:\/\/127\.0\.0\.1:3624/);
  assert.match(trackers, /Current tracker health is not reported/);
  assert.doesNotMatch(trackers, /<a\s/);
});
