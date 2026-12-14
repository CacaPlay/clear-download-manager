import assert from 'node:assert/strict';
import test from 'node:test';
import { automaticScalePercent, displayedScalePercent } from '../../app-ui/modules/appearance/index.js';

test('maximizing uses extra space without overscaling at 4K or ultrawide', () => {
  const original = globalThis.window;
  try {
    for (const [width,height,scale] of [[1123,714,90],[1440,900,95],[1920,1080,100],[3440,1440,110],[3840,2160,110]]) {
      globalThis.window = {innerWidth:width,innerHeight:height};
      assert.equal(automaticScalePercent(), scale, `${width}×${height}`);
    }
    assert.equal(displayedScalePercent(125), 125);
  } finally {
    globalThis.window = original;
  }
});
