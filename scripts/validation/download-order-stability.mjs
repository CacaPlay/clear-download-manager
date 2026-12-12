import assert from 'node:assert/strict';
import fs from 'node:fs';
import { formatBytes, normalizeJobs } from '../../app-ui/download-manager/core/model.js';
import { downloadRowMarkup, downloadRowState } from '../../app-ui/download-manager/view/unified.js';

function snapshot() {
  return {
    jobs: [
      { id: 1, title: 'Primera', status: 'completed', progress: 100, updated_at: '2026-01-01 00:00:01' },
      { id: 3, title: 'Tercera', status: 'failed', progress: 0, updated_at: '2026-01-01 00:00:09' }
    ],
    playlist_batches: [{
      batch_id: 1,
      added_order: 2,
      title: 'Segunda playlist',
      status: 'queued',
      total_items: 1,
      updated_at: '2026-01-01 00:00:02'
    }]
  };
}

const first = normalizeJobs(snapshot());
assert.deepEqual(first.map((job) => job.id), [3, -1000000001, 1]);

const afterStatusUpdate = snapshot();
afterStatusUpdate.jobs[0] = {
  ...afterStatusUpdate.jobs[0],
  status: 'failed',
  updated_at: '2026-01-01 00:01:00'
};
afterStatusUpdate.playlist_batches[0].status = 'running';
afterStatusUpdate.playlist_batches[0].updated_at = '2026-01-01 00:01:01';
assert.deepEqual(normalizeJobs(afterStatusUpdate).map((job) => job.id), [3, -1000000001, 1]);

const withPending = normalizeJobs(snapshot(), [{
  id: 'pending-4',
  title: 'Nueva',
  status: 'queued',
  progress: 0,
  __addedAt: 4
}]);
assert.equal(withPending.at(-1)?.title, 'Nueva');

const [completedWithConfirmedSize] = normalizeJobs({
  jobs: [{
    id: 5,
    title: 'Tamaño confirmado',
    status: 'completed',
    progress: 100,
    downloaded_bytes: 4_500_000,
    total_bytes: 5_000_000,
    total_bytes_estimated: true,
    final_size: 4_500_000
  }]
});
assert.equal(completedWithConfirmedSize.finalSize, 4_500_000);
assert.equal(completedWithConfirmedSize.totalBytesEstimated, true);

const [completedWithoutConfirmedSize] = normalizeJobs({
  jobs: [{
    id: 6,
    title: 'Tamaño aún aproximado',
    status: 'completed',
    progress: 100,
    downloaded_bytes: 4_500_000,
    total_bytes: 5_000_000,
    total_bytes_estimated: true
  }]
});
assert.equal(completedWithoutConfirmedSize.finalSize, null);

const processingBytes = 8_000_000;
const processingJob = {
  id: 7,
  title: 'Video en validación',
  status: 'running',
  stage: 'Validando',
  kind: 'video',
  category: 'Vídeo',
  origin: 'yt-dlp',
  extension: 'mp4',
  downloadedBytes: processingBytes,
  totalBytes: processingBytes,
  totalBytesEstimated: false,
  progress: 45,
  processingProgress: 45
};
const processingSize = formatBytes(processingBytes);
const processingState = downloadRowState(processingJob, 'es');
assert.equal(processingState.transferPrimary, `${processingSize} /`);
assert.equal(processingState.transferSecondary, processingSize);
const processingMarkup = downloadRowMarkup(processingJob, 0, null, null, null, null, false, new Set(), 'es');
assert.ok(processingMarkup.includes(`<strong>${processingSize} /</strong><small>${processingSize}</small>`));
const componentStyles = fs.readFileSync(new URL('../../app-ui/download-manager/styles/03-components.css', import.meta.url), 'utf8');
assert.doesNotMatch(componentStyles, /\.dm-host\.dm-host \.dm-item-transfer\.is-processing\s*\{\s*display:\s*none\s*!important;\s*\}/);

for (const stylesheet of ['motion-tier1.css', 'motion-tier2.css']) {
  const css = fs.readFileSync(new URL(`../../app-ui/styles/${stylesheet}`, import.meta.url), 'utf8');
  assert.match(
    css,
    /\.floating-position-root > \.motion-inner \{[\s\S]*?opacity: 1;/,
    `${stylesheet}: floating menu must remain visible before motion mode initialization`
  );
}

console.log('download-order-stability: PASS');
