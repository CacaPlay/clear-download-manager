import test from 'node:test';
import assert from 'node:assert/strict';
import {
  bandwidthProfileTarget,
  DEFAULT_BANDWIDTH_LIMIT,
  isValidBandwidthLimit,
  rememberBandwidthLimit
} from '../../app-ui/modules/settings/bandwidth-profile.js';

const unlimited = { mode: 'unlimited' };
const limited = (bytesPerSecond) => ({ mode: 'limited', bytesPerSecond });
const memoryStorage = () => {
  const values = new Map();
  return { getItem: (key) => values.get(key), setItem: (key, value) => values.set(key, value) };
};

test('quick profile restores the exact previous limit across reloads', () => {
  const storage = memoryStorage();
  assert.deepEqual(bandwidthProfileTarget(unlimited, storage), limited(DEFAULT_BANDWIDTH_LIMIT));
  assert.deepEqual(bandwidthProfileTarget(limited(1_235_000), storage), unlimited);
  rememberBandwidthLimit(limited(1_235_000), storage);
  rememberBandwidthLimit(unlimited, storage);
  assert.deepEqual(bandwidthProfileTarget({ ...unlimited }, storage), limited(1_235_000));
  rememberBandwidthLimit(limited(2_000_000), storage);
  assert.deepEqual(bandwidthProfileTarget(unlimited, storage), limited(2_000_000));
});

test('invalid stored values and unavailable storage fall back safely', () => {
  for (const badValue of ['bad', '63999', '10000000001', '64000.5']) {
    assert.deepEqual(bandwidthProfileTarget(unlimited, { getItem: () => badValue }), limited(DEFAULT_BANDWIDTH_LIMIT));
  }
  const blocked = { getItem() { throw new Error(); }, setItem() { throw new Error(); } };
  assert.doesNotThrow(() => rememberBandwidthLimit(limited(128_000), blocked));
  assert.deepEqual(bandwidthProfileTarget(unlimited, blocked), limited(DEFAULT_BANDWIDTH_LIMIT));
  for (const value of [64_000, 10_000_000_000]) assert.equal(isValidBandwidthLimit(value), true);
});
