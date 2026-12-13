import { runtimeState } from './state.js';

const PROGRESS_CADENCE_MIN_MS = 180;
const PROGRESS_CADENCE_MAX_MS = 1000;
const PROGRESS_CADENCE_FACTOR = 0.95;
const PROGRESS_CADENCE_EMA_ALPHA = 0.35;
const PROGRESS_COMPLETION_DURATION_MS = 220;

function progressNow() {
  return typeof globalThis.performance?.now === 'function' ? globalThis.performance.now() : Date.now();
}

function progressVisualDuration(jobKey, currentFill, nextFill) {
  const currentRatio = Number.parseFloat(currentFill?.style?.getPropertyValue('--dm-progress-ratio') || '');
  const nextRatio = Number.parseFloat(nextFill?.style?.getPropertyValue('--dm-progress-ratio') || '');
  if (!Number.isFinite(nextRatio) || !Number.isFinite(currentRatio) || nextRatio === currentRatio) return null;
  const now = progressNow();
  const previous = runtimeState.progressCadenceByJobId.get(jobKey);
  const delta = previous ? now - previous.timestamp : 0;
  let ema = previous?.ema || 0;
  if (delta >= 40 && delta <= 5000) {
    ema = ema > 0 ? (ema * (1 - PROGRESS_CADENCE_EMA_ALPHA)) + (delta * PROGRESS_CADENCE_EMA_ALPHA) : delta;
    if (globalThis.__CDM_MOTION_DIAGNOSTICS__) {
      const samples = globalThis.__cdmProgressCadenceSamples || (globalThis.__cdmProgressCadenceSamples = []);
      samples.push(Number(delta.toFixed(1)));
      if (samples.length > 64) samples.splice(0, samples.length - 64);
    }
  }
  runtimeState.progressCadenceByJobId.set(jobKey, { timestamp: now, ema, previousRatio: nextRatio });
  if (nextRatio >= 0.999) return PROGRESS_COMPLETION_DURATION_MS;
  if (!ema) return PROGRESS_CADENCE_MIN_MS;
  return Math.max(PROGRESS_CADENCE_MIN_MS, Math.min(PROGRESS_CADENCE_MAX_MS, ema * PROGRESS_CADENCE_FACTOR));
}

export function patchProgressContent(current, next, jobKey = current?.closest?.('.dm-download-item')?.dataset?.dmSelectJob || '') {
  if (!current || !next) return;
  if (current.className !== next.className) current.className = next.className;
  if (current.dataset.dmAnalyzing !== next.dataset.dmAnalyzing) current.dataset.dmAnalyzing = next.dataset.dmAnalyzing || 'false';
  const currentWrap = current.querySelector('.dm-progress-wrap');
  const nextWrap = next.querySelector('.dm-progress-wrap');
  const currentBar = current.querySelector('.dm-progress');
  const nextBar = next.querySelector('.dm-progress');
  const currentFill = current.querySelector('.dm-progress > i');
  const nextFill = next.querySelector('.dm-progress > i');
  if (!currentWrap || !nextWrap || !currentBar || !nextBar || !currentFill || !nextFill) {
    if (current.innerHTML !== next.innerHTML) current.innerHTML = next.innerHTML;
    return;
  }
  if (currentBar.className !== nextBar.className) currentBar.className = nextBar.className;
  ['aria-valuenow', 'aria-label'].forEach((name) => {
    const value = nextBar.getAttribute(name);
    if (currentBar.getAttribute(name) === value) return;
    if (value === null) currentBar.removeAttribute(name);
    else currentBar.setAttribute(name, value);
  });
  const width = nextFill.style.width;
  const duration = progressVisualDuration(jobKey, currentFill, nextFill);
  if (duration) currentFill.style.setProperty('--dm-progress-duration', `${Math.round(duration)}ms`);
  if (currentFill.style.width !== width) currentFill.style.width = width;
  const ratio = nextFill.style.getPropertyValue('--dm-progress-ratio');
  if (currentFill.style.getPropertyValue('--dm-progress-ratio') !== ratio) {
    if (ratio) currentFill.style.setProperty('--dm-progress-ratio', ratio);
    else currentFill.style.removeProperty('--dm-progress-ratio');
  }
  const currentValue = current.querySelector('.dm-progress-wrap > strong');
  const nextValue = next.querySelector('.dm-progress-wrap > strong');
  if (currentValue && nextValue && currentValue.textContent !== nextValue.textContent) currentValue.textContent = nextValue.textContent;
}
