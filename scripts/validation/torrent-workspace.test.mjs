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
  assert.match(markup, /data-nav-icon="torrents" data-nav-accent="true"/);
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
  assert.match(connections, /<dd data-i18n-skip>0<\/dd>/);
  assert.match(connections, /<dd data-i18n-skip>—<\/dd>/);
  assert.match(connections, /No peers are connected right now/);
  const trackers = torrentPanelMarkup('trackers', { trackerStatus:'available', trackers:[{endpoint:'udp://127.0.0.1:3624', tier:1}] }, 'en');
  assert.match(trackers, /udp:\/\/127\.0\.0\.1:3624/);
  assert.match(trackers, /Current tracker health is not reported/);
  assert.doesNotMatch(trackers, /<a\s/);
});

test('Novedades accepts the resolved locale passed by the workspace renderer', () => {
  for (const [locale, title] of [['en', "What&#39;s new"], ['es', 'Novedades de prueba']]) {
    const markup = renderZenSidebar({
      jobs: [],
      preferences: normalizePreferences({ section: 'news' }),
      locale,
      newsMessages: [{ id: 'locale-test', type: 'update', title: 'Novedades de prueba', summary: 'Texto' }],
    });
    assert.match(markup, /class="dm-section-page dm-news-page"/);
    assert.ok(markup.includes(title), markup.match(/<strong>[^<]*<\/strong>/g));
  }
});

test('ordinary Download, Queue, Running, Completed and History lists never include torrents', () => {
  const items = [
    {id: 10, title: 'HTTP fixture', kind: 'file', status: 'running'},
    {id: 11, title: 'Transfer fixture', kind: 'torrent', status: 'running'},
    {id: 12, title: 'Finished torrent', kind: 'torrent', status: 'completed'},
    {id: 13, title: 'Queued torrent', kind: 'torrent', status: 'queued'},
  ];
  for (const section of ['downloads', 'queue', 'running', 'completed', 'history']) {
    const preferences = normalizePreferences({ section });
    assert.ok(jobsForSection(items, preferences).every(job => job.kind !== 'torrent'), section);
  }
  const markup = renderZenSidebar({jobs: items, preferences: normalizePreferences({section:'downloads'}), locale:'en'});
  assert.doesNotMatch(markup, /Transfer fixture|Finished torrent|Queued torrent/);
  assert.match(markup, /data-dm-stat="running"[^>]*><small>[^<]*<\/small><strong>1<\/strong>/);
});

test('only selected engine-backed files get a live localized priority control', () => {
  const details = { filesStatus: 'available', priorityFingerprint: 'a'.repeat(64), files:[
    { index:1, path:'item "quoted".bin', bytes:10, selected:true, priority:'low' },
    { index:3, path:'not selected.bin', bytes:12, selected:false }
  ] };
  const html = torrentPanelMarkup('files', details, 'es');
  assert.match(html, /data-dm-torrent-file-priority="1"/);
  assert.doesNotMatch(html, /data-dm-torrent-file-priority="3"/);
  assert.match(html, /aria-label="Prioridad: item &quot;quoted&quot;\.bin"/);
  assert.match(html, /<option value="low" selected>Baja/);
  assert.doesNotMatch(torrentPanelMarkup('files', { ...details, priorityFingerprint: null }, 'en'), /<select/);
});

test('compact torrent workspace keeps Add in the queue toolbar and no repeated heading', () => {
  const preferences = normalizePreferences({ section: 'torrents' });
  const markup = renderZenSidebar({jobs: [], preferences, locale:'en'});
  assert.doesNotMatch(markup, /<h1>Torrents<\/h1>/);
  assert.match(markup, /class="dm-torrent-filters"[\s\S]*?data-dm-add-torrent[\s\S]*?dm-torrent-queue-scroll/);
});

test('torrent secondary actions remain reachable in a native disclosure', () => {
  const preferences = normalizePreferences({ section: 'torrents' });
  const markup = renderZenSidebar({jobs: [], preferences, locale: 'en'});
  assert.match(markup, /<details class="dm-torrent-action-menu"><summary aria-label="[^"]+".*data-dm-torrent-folder.*data-dm-torrent-open-limits.*data-dm-delete-job.*<\/details>/);
});

test('verified piece map keeps reported ordering and rejects unknown or invalid maps', async () => {
  const { torrentPieceMarkup } = await import('../../app-ui/download-manager/view/torrent-workspace.js');
  assert.match(torrentPieceMarkup('20102','en'), /piece-2.*piece-0.*piece-1.*piece-0.*piece-2/);
  for (const value of [undefined, '', '199', '0'.repeat(97)]) assert.equal(torrentPieceMarkup(value, 'en'), '');
});

test('torrent details start collapsed with a localized toggle', () => {
  for (const [locale, label] of [['en', 'Show details'], ['es', 'Mostrar detalles']]) {
    const preferences = normalizePreferences({ section: 'torrents' });
    const markup = renderZenSidebar({jobs: [], preferences, locale});
    assert.match(markup, new RegExp(`aria-expanded="false" aria-controls="dm-torrent-inspector"[^>]*>${label}</button>`));
    assert.match(markup, /id="dm-torrent-inspector" data-dm-torrent-inspector hidden/);
  }
});
