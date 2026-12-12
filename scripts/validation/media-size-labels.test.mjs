import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';
import { videoChoices } from '../../app-ui/modules/media/output-options.js';

// Exercise the production preparation summaries without a Tauri window.
const source = readFileSync(new URL('../../app-ui/subwindow.js', import.meta.url), 'utf8');
function prepare(state) {
  const fns = ['formatBytes', 'outputModeIsAudio', 'selectedItems', 'playlistSummary',
    'primePlaylistSize', 'currentVideoChoices', 'selectedAudioSource', 'estimateMediaDownload', 'directMarkup'];
  const code = fns.map((name) => {
    const pattern = name === 'selectedItems' ? '^function selectedItems[^\\n]+' : '^function ' + name + '\\(.*?^}';
    const match = source.match(new RegExp(pattern, 'ms'));
    assert.ok(match, name);
    return match[0];
  }).join('\n');
  const vm = { state, videoChoices, tr: (_es, en) => en,
    displayWindowsPath: String, escapeHtml: String, platformInfo: () => ['', 'example.test'], URL,
    icon: () => '' };
  runInNewContext(code, vm);
  return vm;
}

test('exact video bytes describe source transfer only, not final file', () => {
  const vm = prepare({ kind: 'video', outputMode: 'video_mp4', videoQuality: '1080', videoFrameRate: '60',
    analysis: { video_choices: [
      { output_mode: 'video_mp4', height: 1080, frame_rate: 60, filesize: 4096, filesize_estimated: false },
    ] } });
  assert.equal(vm.estimateMediaDownload(), 'Transfer: 4.00 KB');
  vm.state.analysis.video_choices[0].filesize_estimated = true;
  assert.equal(vm.estimateMediaDownload(), 'Estimated transfer: ~4.00 KB');
});

test('no MP3 output prediction when the source codec is not known', () => {
  const vm = prepare({ kind: 'video', outputMode: 'audio_mp3',
    analysis: { mp3_320_estimated_output_bytes: 4096 } });
  assert.equal(vm.estimateMediaDownload(), '');
});

test('unknown track size remains unknown', () => {
  const vm = prepare({ kind: 'video', outputMode: 'video_mp4', videoQuality: '1080', videoFrameRate: '60',
    analysis: { video_choices: [{ output_mode: 'video_mp4', height: 1080, frame_rate: 60 }] } });
  assert.equal(vm.estimateMediaDownload(), '');
});

test('partial playlist output estimate makes coverage explicit', () => {
  const vm = prepare({items: [
    { selected: true, filesize: 4096, sizeBasis: 'output' },
    { selected: true, filesize: null },
    { selected: false, filesize: 8192, sizeBasis: 'output' },
  ]});
  assert.equal(vm.playlistSummary(), 'Estimated output size: ~4.00 KB · 1 of 2 items');
});

test('playlist does not add transfer bytes to estimated output bytes', () => {
  const vm = prepare({items: [
    { selected: true, filesize: 4096, sizeBasis: 'output' },
    { selected: true, filesize: 8192, sizeBasis: 'source', sizeEstimated: true },
  ]});
  assert.equal(vm.playlistSummary(), 'Estimated output size: ~4.00 KB · 1 of 2 items');
});

test('fixed-rate MP3 preview uses output bytes independently of source size', () => {
  const vm = prepare({ kind: 'video', outputMode: 'audio_mp3',
    analysis: { mp3_320_estimated_output_bytes: 4096, source_audio: { audio_codec: "opus", filesize: 8192 } } });
  assert.equal(vm.estimateMediaDownload(), 'Estimated output size: ~4.00 KB');
});


test('existing MP3 is not assumed to be transcoded to 320 kb/s', () => {
  const vm = prepare({ kind: 'video', outputMode: 'audio_mp3', selectedFormat: 'track/bestaudio/best',
    analysis: { mp3_320_estimated_output_bytes: 4096, formats: [
      { id: 'track/bestaudio/best', audio_only: true, audio_codec: 'mp3', filesize: 2048, filesize_estimated: false },
    ] } });
  assert.equal(vm.estimateMediaDownload(), 'Transfer: 2.00 KB');
});

test('known HTTP size is visible while an unknown size remains absent', () => {
  const vm = prepare({ direct: { filename: 'example.zip', contentLength: 4096 } });
  assert.match(vm.directMarkup(), /data-role="file-size">4\.00 KB/);
  vm.state.direct.contentLength = null;
  assert.doesNotMatch(vm.directMarkup(), /data-role="file-size"/);
});
