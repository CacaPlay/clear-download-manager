const PREVIEW_NETWORK_METRICS_MAX_AGE_MS = 30 * 60 * 1000;

export function freshPreviewCapacityMbps(metrics, now = Date.now()) {
  const observed = Number(metrics?.observedMbps);
  const updatedAt = Number(metrics?.updatedAt);
  const age = now - updatedAt;
  if (!Number.isFinite(observed) || observed <= 0) return 0;
  if (!Number.isFinite(updatedAt) || !Number.isFinite(age) || age < 0 || age > PREVIEW_NETWORK_METRICS_MAX_AGE_MS) return 0;
  return observed;
}
