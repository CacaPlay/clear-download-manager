const STORAGE_KEY = 'cdm.last-bandwidth-limit.v1';
export const DEFAULT_BANDWIDTH_LIMIT = 1_000_000;

export function isValidBandwidthLimit(value) {
  return Number.isSafeInteger(value) && value >= 64_000 && value <= 10_000_000_000;
}

export function bandwidthProfileTarget(current, storage) {
  if (current?.mode === 'limited') return { mode: 'unlimited' };
  let saved;
  try { saved = Number(storage?.getItem(STORAGE_KEY)); } catch {}
  return { mode: 'limited', bytesPerSecond: isValidBandwidthLimit(saved) ? saved : DEFAULT_BANDWIDTH_LIMIT };
}

export function rememberBandwidthLimit(settings, storage) {
  if (settings?.mode !== 'limited' || !isValidBandwidthLimit(settings.bytesPerSecond)) return;
  try { storage?.setItem(STORAGE_KEY, String(settings.bytesPerSecond)); } catch {}
}

export function bandwidthStorage() {
  try { return globalThis.localStorage; } catch { return undefined; }
}
