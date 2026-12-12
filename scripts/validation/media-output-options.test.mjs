import assert from 'node:assert/strict';
import test from 'node:test';
import { MEDIA_OUTPUT_OPTIONS, constrainedVideoSelector } from '../../app-ui/modules/media/output-options.js';

test('native FPS and resolution constraints apply to every video branch', () => {
  for (const mode of ['video_mp4', 'video_webm', 'video_mkv']) {
    for (const [requested, min, max] of [['30', 29, 31], ['60', 59, 61]]) {
      const selector = constrainedVideoSelector(mode, '1080', requested);
      const [separate, combined] = selector.split('/');
      for (const branch of [separate.split('+')[0], combined]) {
        assert.ok(branch.includes(`[fps>=${min}][fps<=${max}]`));
        assert.ok(branch.includes('[height<=1080]'));
      }
      assert.doesNotMatch(separate.split('+')[1], /fps|height/);
    }
  }
});

test('default MP4/MKV and audio retain previous routing; WebM uses compatible streams', () => {
  for (const mode of ['video_mp4', 'video_mkv', ...MEDIA_OUTPUT_OPTIONS.map(([id]) => id).filter(id => id.startsWith('audio_'))]) {
    assert.equal(constrainedVideoSelector(mode, 'best', 'auto'), '');
  }
  assert.equal(constrainedVideoSelector('video_webm', 'best', 'auto'), 'bv[ext=webm]+ba[ext=webm]/b[ext=webm]');
  assert.doesNotMatch(constrainedVideoSelector('video_mkv', '123]bad', '60'), /123|bad/);
});
