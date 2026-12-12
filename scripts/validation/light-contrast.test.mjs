import assert from 'node:assert/strict';
import test from 'node:test';
import {
  accentPresentation, appearancePresets, applyAppearance, blendColor, colorContrast, defaultAppearance
} from '../../app-ui/modules/appearance/index.js';

const styles = new Map();
const root = { style: { setProperty: (k, v) => styles.set(k, v) }, dataset: {} };
globalThis.document = { documentElement: root, querySelectorAll: () => [] };
globalThis.window = { matchMedia: () => ({ matches: false }), requestAnimationFrame() {} };

test('light theme body copy, status text, control outlines, and accent CTA meet sampled contrast targets', () => {
  const accents = [...appearancePresets.map(({ accent }) => accent), '#ffffff', '#000000', '#ffff00', '#777777'];
  for (const accent of accents) {
    for (const intensity of [40, 82, 100]) {
      applyAppearance({ ...defaultAppearance, theme: 'light', accent, intensity }, { synchronize: false, updateNativeIcon: false });
      const sample = (key, against, minimum) => {
        const a = styles.get(key);
        const b = styles.get(against);
        assert.match(a || '', /^#[0-9a-f]{6}$/i, key);
        assert.match(b || '', /^#[0-9a-f]{6}$/i, against);
        assert.ok(colorContrast(a, b) >= minimum, `${accent} at ${intensity}: ${key} ${a} vs ${against} ${b}`);
      };
      for (const surface of ['--bg-app', '--bg-sidebar', '--bg-surface', '--bg-surface-raised', '--bg-input', '--bg-hover']) {
        for (const text of ['--text-primary', '--text-secondary', '--text-muted', '--accent-detail', '--success', '--warning', '--danger', '--info']) {
          sample(text, surface, 4.5);
        }
        sample('--focus-ring', surface, 3);
        sample('--border-control', surface, 3);
      }
      sample('--accent-ink', '--accent-button-fill', 4.5);
      assert.equal(styles.get('--primary-fill'), blendColor('#ffffff', accent, intensity / 100), 'primary fill follows chosen accent');
      sample('--primary-ink', '--primary-fill', 4.5);
      sample('--primary-edge', '--bg-app', 3);
      sample('--primary-edge', '--bg-surface-raised', 3);
      const coloredSurface = blendColor('#e4eaf1', blendColor('#ffffff', accent, intensity / 100), .22);
      assert.ok(colorContrast(styles.get('--accent-detail'), coloredSurface) >= 4.5, `${accent}: selected accent against tinted surface`);
      assert.equal(accentPresentation(blendColor('#ffffff', accent, intensity / 100), 'light').detail, styles.get('--accent-detail'));
    }
  }
});
