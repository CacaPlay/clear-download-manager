import { acceptFirstUsableAnalysis, currentEarlyChoice, selectEarlyChoice, resetEarlyChoice } from './modules/media/analysis-progress.js';
import { MEDIA_OUTPUT_OPTIONS, constrainedVideoSelector, videoChoices } from './modules/media/output-options.js';
import { migrateLegacyStorageNamespace } from './modules/runtime/storage-migration.js';
import { lucideIcon, playlistPrepLogo } from './assets/icons/lucide.js';
import { applyAppearance, iconVariantForColor, loadStoredAppearance, storeAppearanceLocally } from './modules/appearance/index.js?v=0.95.0-verify-20260911-r4';
import { bindAppearanceSync } from './modules/appearance/sync.js?v=0.95.0-verify-20260911-r4';
import { bindDestinationPickerState, chooseDestinationDirectory } from './modules/downloads/destination-picker.js?v=0.45.1';
import { loadLocale, resolveLocale, saveLocale, setSystemLocale } from './modules/i18n/index.js';
import { localizeDom, translateRuntimeText } from './modules/i18n/runtime.js';
import { invokeWithOptionalComponent, optionalComponentProgressLabel, renderOptionalComponentProgress } from './modules/components/optional-install.js';

migrateLegacyStorageNamespace();

function activeLocale() { return resolveLocale(loadLocale()); }
function tr(es, en) { return activeLocale() === 'en' ? en : es; }

document.addEventListener('contextmenu', (event) => event.preventDefault(), true);

const query = new URLSearchParams(window.location.search);
const requestedKind = query.get('kind') === 'playlist'
  ? 'playlist'
  : ['direct', 'http'].includes(query.get('kind'))
    ? 'direct'
    : 'media';
const windowLabel = requestedKind === 'playlist'
  ? 'playlist-prep'
  : requestedKind === 'direct'
    ? 'http-prep'
    : 'media-prep';
const root = document.querySelector('#subwindow-root');
const isHttpPreparation = windowLabel === 'http-prep';
const previewMode = query.has('preview');
const sourceFromQuery = String(query.get('source') || '').trim();
// Allocated by the native open/reopen operation, not a counter reset by the
// reused webview document. Static browser previews may omit it (final-only).
const routeGeneration = Number(query.get('preparationGeneration') || 0);
const preparationGeneration = Number.isSafeInteger(routeGeneration) && routeGeneration > 0 ? routeGeneration : null;
const abortController = new AbortController();
const thumbnailCache = new Map();
const analysisCache = new Map();
const PLAYLIST_LIMIT = 1000;
const AUTOMATIC_SIZE_LIMIT = 8;
const subwindowLifecycle = [];
function markSubwindowLifecycle(label) {
  const entry = { label, time: performance.now(), window: windowLabel };
  subwindowLifecycle.push(entry);
  window.__cdmSubwindowLifecycle = subwindowLifecycle;
  return entry;
}
markSubwindowLifecycle('webview-bootstrap');
if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', () => markSubwindowLifecycle('dom-ready'), { once: true });
} else {
  markSubwindowLifecycle('dom-ready');
}
if (document.fonts?.ready) {
  document.fonts.ready.then(() => markSubwindowLifecycle('css-ready')).catch(() => markSubwindowLifecycle('css-ready'));
} else {
  markSubwindowLifecycle('css-ready');
}
let subwindowEntryStarted = false;
let subwindowEntryStartTimer = 0;
let subwindowEntryFinishTimer = 0;

function finishSubwindowEntry() {
  if (!subwindowEntryStarted || document.body.classList.contains('subwindow-entry-complete')) return;
  window.clearTimeout(subwindowEntryFinishTimer);
  document.body.classList.remove('subwindow-ready');
  document.body.classList.add('subwindow-entry-complete');
  markSubwindowLifecycle('entry-class-removed');
}

function startSubwindowEntry(reason = 'entry-start') {
  if (subwindowEntryStarted) return;
  subwindowEntryStarted = true;
  window.clearTimeout(subwindowEntryStartTimer);
  markSubwindowLifecycle(reason);
  document.body.classList.add('subwindow-ready');
  markSubwindowLifecycle('entry-class-added');
  subwindowEntryFinishTimer = window.setTimeout(finishSubwindowEntry, 360);
  root?.querySelector(':scope > .app-window')?.addEventListener('animationend', (event) => {
    if (event.animationName === 'cdm-motion-subwindow-enter') finishSubwindowEntry();
  }, { once: true });
}

function scheduleSubwindowEntry() {
  subwindowEntryStartTimer = window.setTimeout(() => startSubwindowEntry('entry-failsafe'), 700);
  window.requestAnimationFrame(() => {
    markSubwindowLifecycle('first-visible-frame');
    window.requestAnimationFrame(() => startSubwindowEntry());
  });
}

function armSubwindowEntryFailSafe() {
  window.clearTimeout(subwindowEntryStartTimer);
  subwindowEntryStartTimer = window.setTimeout(() => startSubwindowEntry('entry-failsafe'), 700);
}

const MEDIA_DOWNLOAD_PREFERENCES_KEY = 'cdm.media-download-preferences.v1';
const MEDIA_OUTPUT_MODES = new Set(MEDIA_OUTPUT_OPTIONS.map(([mode]) => mode));
const PLAYLIST_FORMAT_OPTIONS = [
  ['Original', 'Original'],
  ['MP3 320 kbps', 'MP3 320 kbps'],
  ['M4A', 'M4A'],
  ['Opus', 'Opus'],
  ['FLAC', 'FLAC'],
  ['Video · MP4 720p', 'Video · MP4 720p'],
  ['Video · MP4 480p', 'Video · MP4 480p'],
  ['Video · MP4 1080p', 'Video · MP4 1080p'],
  ['Video · mejor disponible', 'Video · mejor disponible']
];

function normalizeVideoQuality(value) {
  const quality = String(value || 'best');
  return /^\d{1,4}$/.test(quality) && Number(quality) > 0 && Number(quality) <= 8640 ? quality : 'best';
}

function videoSelectorForQuality(value) {
  const quality = normalizeVideoQuality(value);
  return quality === 'best'
    ? 'bestvideo*+bestaudio/best'
    : `bestvideo[height<=${quality}]+bestaudio/best[height<=${quality}]/best[height<=${quality}]`;
}

function selectorMatchesQuality(selector, quality) {
  const normalized = normalizeVideoQuality(quality);
  if (normalized === 'best') return true;
  return new RegExp(`height<=${normalized}(?:\\D|$)`).test(String(selector || ''));
}

function selectorHasUnsafeBestFallback(selector, quality) {
  const normalized = normalizeVideoQuality(quality);
  if (normalized === 'best') return false;
  const value = String(selector || '');
  if (!selectorMatchesQuality(value, normalized)) return true;
  // yt-dlp evaluates the first branch before the slash. A generic bestvideo
  // branch there would ignore the bounded fallback that follows it.
  return /^(?:bestvideo\*?|bv\*)\+bestaudio(?:\/|$)/i.test(value);
}

function qualityFromText(value) {
  const match = String(value || '').match(/(?:height<=|\b)(2160|1440|1080|720|480|360|240|144)p?/i);
  return match ? match[1] : 'best';
}

function loadMediaDownloadPreferences() {
  try {
    const value = JSON.parse(localStorage.getItem(MEDIA_DOWNLOAD_PREFERENCES_KEY) || '{}');
    const outputMode = MEDIA_OUTPUT_MODES.has(value.outputMode) ? value.outputMode : 'video_mp4';
    return {
      outputMode,
      audioMode: String(value.audioMode || '').startsWith('audio_') && MEDIA_OUTPUT_MODES.has(value.audioMode) ? value.audioMode : 'audio_best',
      videoMode: String(value.videoMode || '').startsWith('video_') && MEDIA_OUTPUT_MODES.has(value.videoMode) ? value.videoMode : 'video_mp4',
      formatSelector: typeof value.formatSelector === 'string' ? value.formatSelector : '',
      videoQuality: normalizeVideoQuality(value.videoQuality || qualityFromText(value.formatSelector)),
      playlistFormat: typeof value.playlistFormat === 'string' && value.playlistFormat.trim()
        && PLAYLIST_FORMAT_OPTIONS.some(([option]) => option === value.playlistFormat)
        ? value.playlistFormat
        : value.playlistFormat === 'MP3 V0' ? 'MP3 320 kbps' : 'Original',
      playlistAudio: PLAYLIST_FORMAT_OPTIONS.some(([option]) => option === value.playlistAudio && !option.startsWith('Video'))
        ? value.playlistAudio : null,
      playlistVideo: PLAYLIST_FORMAT_OPTIONS.some(([option]) => option === value.playlistVideo && option.startsWith('Video'))
        ? value.playlistVideo : null
    };
  } catch {
    return { outputMode: 'video_mp4', formatSelector: '', videoQuality: 'best', playlistFormat: 'MP3 320 kbps' };
  }
}

const storedMediaDownloadPreferences = loadMediaDownloadPreferences();
const handoffPreferredFormat = String(query.get('preferredFormat') || '').trim().toLowerCase();
const handoffPreferredQuality = String(query.get('preferredQuality') || '').trim().toLowerCase();
const handoffFilename = String(query.get('filename') || '').trim().slice(0, 180);
const handoffHasMediaPreference = Boolean(handoffPreferredFormat || handoffPreferredQuality);
const handoffMediaPreferences = (() => {
  let outputMode = storedMediaDownloadPreferences.outputMode;
  let videoQuality = storedMediaDownloadPreferences.videoQuality;
  if (handoffPreferredFormat === 'mp3') outputMode = 'audio_mp3';
  else if (handoffPreferredFormat === 'm4a') outputMode = 'audio_m4a';
  else if (handoffPreferredFormat === 'webm') outputMode = 'video_webm';
  else if (handoffPreferredFormat === 'mp4') outputMode = 'video_mp4';
  if (/^(2160|1440|1080|720|480|360|240|144)p?$/.test(handoffPreferredQuality)) videoQuality = handoffPreferredQuality.replace(/p$/, '');
  return { outputMode, videoQuality };
})();
const state = {
  kind: requestedKind,
  source: sourceFromQuery,
  preparationGeneration,
  title: '',
  creator: '',
  analysis: null,
  analysisPreview: null,
  earlyChoices: [],
  earlyChoiceToken: '',
  earlyChoiceContext: null,
  earlyPreview: null,
  analysisSource: '',
  direct: null,
  busy: false,
  phase: 'Preparando enlace…',
  error: '',
  errorKind: '',
  focusHttpError: false,
  focusHttpResult: false,
  useHandoffFilename: true,
  outputMode: handoffMediaPreferences.outputMode,
  audioMode: storedMediaDownloadPreferences.audioMode || 'audio_best',
  videoMode: storedMediaDownloadPreferences.videoMode || 'video_mp4',
  videoFrameRate: 'auto',
  selectedFormat: handoffHasMediaPreference ? '' : storedMediaDownloadPreferences.formatSelector,
  videoQuality: handoffMediaPreferences.videoQuality,
  sessionConsent: false,
  cookiesPath: '',
  playlistFormat: storedMediaDownloadPreferences.playlistFormat,
  playlistAudio: storedMediaDownloadPreferences.playlistAudio
    || (!String(storedMediaDownloadPreferences.playlistFormat).startsWith('Video') ? storedMediaDownloadPreferences.playlistFormat : 'Original'),
  playlistVideo: storedMediaDownloadPreferences.playlistVideo
    || (String(storedMediaDownloadPreferences.playlistFormat).startsWith('Video') ? storedMediaDownloadPreferences.playlistFormat : 'Video · mejor disponible'),
  destination: 'Descargas\\Clear Download Manager',
  mediaDirectories: {},
  askForDownloadLocation: false,
  filename: handoffFilename,
  filenameTouched: false,
  useOriginalFileNames: true,
  formatError: '',
  items: [],
  sizeGeneration: 0,
  sizeQueue: [],
  submitted: false,
  analysisRequestId: 0,
  activeAnalysisRequestId: 0,
  componentProgress: null,
  closeRequested: false,
  playlistFilter: '',
  playlistFolder: '',
  sizeRefine: false,
  sizeWorkers: 0,
  playlistRows: [],
  visibleStart: -1,
  visibleEnd: -1,
  rowHeight: 76,
  listController: null
};

const invoke = async (command, args = {}) => {
  const call = window.__TAURI__?.core?.invoke;
  if (!call) throw new Error(tr('Tauri no disponible', 'Tauri is unavailable'));
  return call(command, args);
};

function escapeHtml(value) {
  return String(value ?? '').replace(/[&<>'"]/g, (character) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', "'": '&#39;', '"': '&quot;' }[character]));
}

function normalizedFormatLabel(value) {
  return String(value || '')
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLocaleLowerCase()
    .replace(/v[^a-z]*deo/g, 'video')
    .trim();
}

function playlistFormatOptions() {
  const selected = normalizedFormatLabel(state.playlistFormat);
  return PLAYLIST_FORMAT_OPTIONS.filter(([value]) => normalizedFormatLabel(value).startsWith('video') !== playlistIsAudio())
    .map(([value, label]) => mediaOption(value, label === 'Video · mejor disponible' ? tr('Mejor disponible', 'Best available') : label,
      normalizedFormatLabel(value) === selected ? value : '')).join('');
}

function isTikTokSource(value) {
  try { return /(?:^|\.)tiktok\.com$/i.test(new URL(String(value || ''), window.location.href).hostname); } catch { return /tiktok\.com/i.test(String(value || '')); }
}

function waitForAnalysisRetry(delayMs) {
  return new Promise((resolve) => window.setTimeout(resolve, delayMs));
}

function analysisIsCurrent(requestId, generation) {
  return !state.closeRequested
    && state.activeAnalysisRequestId === requestId
    && state.sizeGeneration === generation;
}

async function closePreparationAndReturnToMain() {
  if (!state.closeRequested) {
    state.closeRequested = true;
    state.sizeGeneration += 1;
    state.analysisRequestId += 1;
    state.activeAnalysisRequestId = 0;
    state.sizeQueue = [];
    state.listController?.abort();
  }
  await invoke('preparation_window_action', { label: windowLabel, action: 'close' }).catch(() => {});
  await invoke('wake_main_window').catch(() => invoke('show_main_window').catch(() => {}));
}

async function routeOptionalInstallToComponentManager(info) {
  const emitTo = window.__TAURI__?.event?.emitTo;
  if (typeof emitTo !== 'function') throw new Error('No se pudo abrir Complementos. Inténtalo de nuevo.');
  await emitTo('main', 'component-manager-install-request', { componentId: info.componentId });
  await closePreparationAndReturnToMain();
  return true;
}

async function invokeMediaAnalysisWithRetry(url, generation = state.sizeGeneration, requestId = state.activeAnalysisRequestId) {
  const source = String(url || '').trim();
  const attempts = isTikTokSource(source) ? 3 : 1;
  let lastError = null;
  for (let attempt = 1; attempt <= attempts; attempt += 1) {
    if (!analysisIsCurrent(requestId, generation)) return null;
    try {
       return await invokeWithOptionalComponent(invoke, 'analyze_media_url_with_session_for_window', {
         url: source,
         useBraveCookies: Boolean(state.sessionConsent),
         cookiesPath: state.cookiesPath || null,
         windowLabel,
         analysisRequestId: requestId,
         analysisGeneration: generation,
         preparationGeneration
       }, {
         onProgress: progress => {
           if (analysisIsCurrent(requestId, generation)) updateComponentInstallProgress(progress);
         },
         onPromptCancelled: closePreparationAndReturnToMain,
         onInstallRequested: routeOptionalInstallToComponentManager
       });
    }
    catch (error) {
      lastError = error;
      if (error?.code === 'CDM_OPTIONAL_COMPONENT_FLOW_STOP') break;
      if (attempt >= attempts) break;
      state.phase = tr(`Reintentando análisis (${attempt + 1}/${attempts})…`, `Retrying analysis (${attempt + 1}/${attempts})…`);
      if (analysisIsCurrent(requestId, generation) && state.busy) render();
      await waitForAnalysisRetry(450 * attempt);
    }
  }
  throw lastError || new Error('No se pudo analizar el enlace.');
}

function formatBytes(value, estimated = false) {
  const bytes = Number(value);
  if (!Number.isFinite(bytes) || bytes <= 0) return '';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let amount = bytes;
  let index = 0;
  while (amount >= 1024 && index < units.length - 1) { amount /= 1024; index += 1; }
  const digits = amount >= 100 || index === 0 ? 0 : amount >= 10 ? 1 : 2;
  return `${estimated ? '~' : ''}${amount.toFixed(digits)} ${units[index]}`;
}

function displayWindowsPath(path) {
  const value = String(path || '');
  if (value.startsWith('\\\\?\\UNC\\')) return `\\\\${value.slice(8)}`;
  return value.startsWith('\\\\?\\') ? value.slice(4) : value;
}

function safeThumbnail(source, key = '') {
  const value = String(source || '').trim();
  const cacheKey = key || value;
  if (!value) return '';
  if (thumbnailCache.has(cacheKey)) return thumbnailCache.get(cacheKey);
  let result = value;
  try {
    const url = new URL(value, window.location.href);
    if ((url.protocol === 'http:' || url.protocol === 'https:') && !/(?:tiktokcdn|ibytedtos|muscdn|byteimg|byteoversea)/i.test(url.hostname)) {
      url.searchParams.set('ct_thumbnail_v', '3');
    }
    result = url.toString();
  } catch {}
  thumbnailCache.set(cacheKey, result);
  while (thumbnailCache.size > 96) thumbnailCache.delete(thumbnailCache.keys().next().value);
  return result;
}

function icon(name, size = 20) { return lucideIcon(name, size); }

function platformInfo(source = state.source) {
  let host = '';
  try { host = new URL(String(source || '').trim()).hostname.toLowerCase(); } catch {}
  return ['http', host.replace(/^www\./, '') || 'Descarga HTTP'];
}

function platformLogo(source = state.source) {
  const platform = platformInfo(source);
  return `<div class="platform-slot" title="${escapeHtml(platform[1])}" aria-label="${escapeHtml(platform[1])}">${icon('link', 18)}</div>`;
}

function platformBadge(source = state.source) {
  const platform = platformInfo(source);
  return `<span class="platform-badge">${icon('link', 18)}<strong>${escapeHtml(platform[1])}</strong></span>`;
}

function mediaFormats() {
  const source = Array.isArray(state.analysis?.formats) ? state.analysis.formats : [];
  if (source.length) return source.slice(0, 16);
  return [{ id: 'bestvideo*+bestaudio/best', label: 'Mejor disponible', audio_only: false }];
}

function outputModeIsAudio(mode = state.outputMode) { return String(mode || '').startsWith('audio_'); }

function formatsForOutputMode(formats = mediaFormats(), mode = state.outputMode) {
  const source = Array.isArray(formats) ? formats : [];
  if (mode === 'source') return source;
  const audio = outputModeIsAudio(mode);
  const matching = source.filter((format) => Boolean(format.audio_only) === audio);
  return matching;
}

function formatVideoHeight(format = {}) {
  const match = `${format.resolution || ''} ${format.label || ''} ${format.id || ''}`.match(/(?:height<=|\b)(2160|1440|1080|720|480|360|240|144)p?/i);
  return match ? Number(match[1]) : 0;
}

function persistMediaDownloadPreferences(scope = 'media') {
  try {
    const previous = loadMediaDownloadPreferences();
    const patch = scope === 'playlist' ? {
      playlistFormat: state.playlistFormat || 'Original',
      playlistAudio: state.playlistAudio,
      playlistVideo: state.playlistVideo
    } : {
      outputMode: MEDIA_OUTPUT_MODES.has(state.outputMode) ? state.outputMode : 'video_mp4',
      audioMode: state.audioMode,
      videoMode: state.videoMode,
      formatSelector: state.selectedFormat || '',
      videoQuality: normalizeVideoQuality(state.videoQuality || qualityFromText(state.selectedFormat))
    };
    localStorage.setItem(MEDIA_DOWNLOAD_PREFERENCES_KEY, JSON.stringify({ ...previous, ...patch }));
  } catch {}
}

function chooseFormat() {
  const formats = mediaFormats();
  const audio = outputModeIsAudio();
  const current = formats.find((format) => String(format.id || '') === state.selectedFormat);
  if (current && Boolean(current.audio_only) === audio
    && (audio || state.videoQuality === 'best'
      || selectorMatchesQuality(current.id, state.videoQuality)
      || (formatVideoHeight(current) > 0 && formatVideoHeight(current) <= Number(state.videoQuality)))) return current;
  const compatible = formatsForOutputMode(formats);
  if (!audio && state.videoQuality !== 'best') {
    const match = currentVideoChoices().find((choice) => choice.height === Number(state.videoQuality));
    if (match) {
      state.selectedFormat = videoSelectorForQuality(state.videoQuality);
      return { ...match, audio_only: false, id: state.selectedFormat };
    }
    state.videoQuality = 'best';
  }
  const candidate = audio
    ? compatible.find((format) => String(format.id || '') === 'bestaudio/best' || /original\s*\/\s*mejor audio|mejor audio disponible/i.test(format.label || '')) || compatible[0]
    : compatible.find((format) => /mejor disponible/i.test(format.label || '') || String(format.id || '').startsWith('bestvideo*')) || compatible[0];
  state.selectedFormat = String(candidate?.id || 'bestvideo*+bestaudio/best');
  return candidate || (audio ? { id: 'bestaudio/best', audio_only: true } : formats[0]);
}

function selectedItems() { return state.items.filter((item) => item.selected); }

function playlistSummary() {
  const selected = selectedItems();
  const valid = selected.filter((item) => Number.isSafeInteger(item.filesize) && item.filesize > 0);
  const output = valid.some((item) => item.sizeBasis === 'output');
  const known = valid.filter((item) => item.sizeBasis === (output ? 'output' : 'source'));
  if (!known.length) return '';
  const total = known.reduce((sum, item) => sum + item.filesize, 0);
  if (!Number.isSafeInteger(total)) return '';
  const estimated = output || known.some((item) => item.sizeEstimated !== false);
  const label = output
    ? tr('Tamaño estimado de salida', 'Estimated output size')
    : estimated ? tr('Transferencia estimada', 'Estimated transfer') : tr('Tamaño de transferencia', 'Transfer size');
  const coverage = known.length !== selected.length
    ? ' · ' + tr(`${known.length} de ${selected.length} elementos`, `${known.length} of ${selected.length} items`)
    : '';
  return label + ': ' + formatBytes(total, estimated) + coverage;
}

function primePlaylistSize(item, analysis = item) {
  const bytes = Number(analysis?.mp3_320_estimated_output_bytes);
  const known = state.playlistFormat === 'MP3 320 kbps' && Number.isSafeInteger(bytes) && bytes > 0;
  item.filesize = known ? bytes : null;
  item.sizeBasis = known ? 'output' : '';
  item.sizeEstimated = true;
  item.sizeStatus = known ? 'known' : item.sourceUrl ? 'pending' : 'unknown';
  return known;
}

function mapPlaylistItem(item, index) {
  const sourceUrl = String(item.selected_source_url || item.selectedSourceUrl || item.source_url || item.sourceUrl || '').trim();
  const sourceId = String(item.source_id || item.sourceId || `item-${index + 1}`);
  const mapped = {
    ...item,
    id: `${index}:${sourceId}`,
    position: index,
    sourceId,
    sourceUrl,
    selectedSourceUrl: String(item.selected_source_url || item.selectedSourceUrl || '').trim() || sourceUrl,
    metadataUrl: String(item.metadata_url || item.metadataUrl || '').trim(),
    title: String(item.title || `Elemento ${index + 1}`),
    creator: String(item.creator || state.creator || tr('Origen multimedia', 'Media source')),
    durationLabel: String(item.duration_label || item.durationLabel || '—'),
    expectedDurationSeconds: Number(item.duration_seconds || item.expectedDurationSeconds || 0) || null,
    thumbnail: String(item.thumbnail || ''),
    providerId: String(item.provider || item.provider_id || item.providerId || ''),
    resolutionState: String(item.resolution_state || item.resolutionState || ''),
    matchScore: Number(item.match_similarity || item.matchScore || 0),
    selected: item.selected !== false,
  };
  primePlaylistSize(mapped);
  return mapped;
}

function playlistRow(item) {
  const sourceThumbnail = safeThumbnail(item.thumbnail);
  const thumbnail = sourceThumbnail || './assets/brand/clear-download-manager-celeste.webp';
  const thumbnailClass = sourceThumbnail ? '' : ' is-placeholder';
  const unresolved = !item.sourceUrl || (item.resolutionState && !['ready', 'download_queued', 'completed'].includes(item.resolutionState));
  return `<article class="track-card ${item.selected ? 'selected is-selected' : ''} ${unresolved ? 'is-unresolved' : ''}" data-track-id="${escapeHtml(item.id)}" data-track-index="${item.position}" tabindex="0" aria-selected="${item.selected ? 'true' : 'false'}">
    <label class="check ${item.selected ? 'on' : ''} track-check" aria-label="${item.selected ? tr('Excluir', 'Exclude') : tr('Incluir', 'Include')} ${escapeHtml(item.title)}"><input type="checkbox" data-role="item-check" ${item.selected ? 'checked' : ''}><span aria-hidden="true">${item.selected ? icon('check', 14) : ''}</span></label>
    <span class="track-number" aria-hidden="true">${item.position + 1}</span>
    <span class="track-thumb"><img class="${thumbnailClass.trim()}" src="${escapeHtml(thumbnail)}" data-role="track-thumbnail" data-track-thumb-key="${escapeHtml(item.id)}" data-thumbnail-placeholder="${sourceThumbnail ? '0' : '1'}" alt="" loading="lazy" decoding="async"><button type="button" class="preview-play" data-action="preview-track" data-role="track-preview" aria-label="${tr('Reproducir', 'Play')} ${escapeHtml(item.title)}" title="${tr('Vista previa', 'Preview')}">${icon('play')}</button><b class="duration">${escapeHtml(item.durationLabel)}</b></span>
    <span class="track-copy"><strong data-i18n-skip>${escapeHtml(item.title)}</strong><span data-i18n-skip>${escapeHtml(item.creator)}</span></span>
  </article>`;
}

function playlistListMarkup() {
  return `<div class="track-scroll" data-role="track-scroll" tabindex="0" aria-label="${tr('Elementos de la playlist', 'Playlist items')}"><div class="track-grid" data-role="track-content"></div><p class="no-playlist-matches" data-role="no-playlist-matches" hidden>${tr('No hay coincidencias.', 'No matching items.')}</p></div>`;
}

function selectField(role, label, options, { description = '', disabled = false } = {}) {
  return `<label class="field-group"><span class="field-label">${escapeHtml(label)}</span><div class="control select-control"><select data-role="${role}" ${disabled ? 'disabled' : ''} ${description ? `aria-describedby="${role}-hint"` : ''}>${options}</select>${icon('chevron-down')}</div>${description ? `<small class="inline-note" id="${role}-hint">${escapeHtml(description)}</small>` : ''}</label>`;
}

function mediaOption(value, label, selected) {
  return `<option value="${escapeHtml(value)}" ${String(value) === String(selected) ? 'selected' : ''}>${escapeHtml(label)}</option>`;
}

function choiceChips(action, label, pairs, selected) {
  return `<fieldset class="choice-chips"><legend>${escapeHtml(label)}</legend><div>${pairs.map(([value, title]) =>
    `<label><input type="radio" name="${action}" data-role="${action}" value="${escapeHtml(value)}" ${value === selected ? 'checked' : ''}><span>${escapeHtml(title)}</span></label>`
  ).join('')}</div></fieldset>`;
}

function downloadPathMarkup(path) {
  const full = displayWindowsPath(path);
  const tail = full.match(/[^\\/]+$/)?.[0] || full;
  const start = full.slice(0, -tail.length);
  return `<span class="download-path" data-role="destination-path" title="${escapeHtml(full)}" aria-label="${escapeHtml(full)}"><span>${escapeHtml(start)}</span><strong>${escapeHtml(tail)}</strong></span>`;
}

function mediaDestinationScope() {
  return state.kind === 'playlist' ? (playlistIsAudio() ? 'audio' : 'video') : outputModeIsAudio() ? 'audio' : 'video';
}

function destinationControl() {
  if (state.askForDownloadLocation) return `<p class="inline-note">${tr('Se elegirá una carpeta al confirmar.', 'Choose a folder when confirming.')}</p>`;
  return `<div class="control split">${downloadPathMarkup(state.mediaDirectories[mediaDestinationScope()] || state.destination)}<button type="button" class="btn" data-action="change-folder">${tr('Cambiar', 'Change')}</button></div>`;
}

function mediaModeLabel(mode, label) {
  if (mode.startsWith('video_')) return mode === 'video_webm' ? 'WebM' : mode.slice(6).toUpperCase();
  if (mode === 'audio_best') return tr('Original / mejor disponible', 'Original / best available');
  return label;
}

function currentVideoChoices() {
  return videoChoices(state.analysis?.video_choices, state.outputMode);
}

function eligibleFrameRates(choices = currentVideoChoices()) {
  const height = Number(state.videoQuality);
  return [...new Set(choices.filter((row) => !height || row.height === height)
    .map((row) => row.frame_rate).filter(Boolean))].sort((a, b) => a - b);
}

function normalizeMediaAvailability() {
  if (outputModeIsAudio()) return;
  const choices = currentVideoChoices();
  if (state.videoQuality !== 'best' && !choices.some((row) => row.height === Number(state.videoQuality))) {
    state.videoQuality = 'best';
  }
  const rates = eligibleFrameRates(choices);
  if (!rates.includes(Number(state.videoFrameRate))) state.videoFrameRate = 'auto';
}

function selectedAudioSource() {
  const analysis = state.analysis;
  const selected = analysis?.formats?.find((format) => format.audio_only && format.id === state.selectedFormat);
  return selected && selected.id !== 'bestaudio/best' ? selected : analysis?.source_audio || selected;
}

function estimateMediaDownload() {
  if (!state.analysis || state.kind === 'playlist' || state.direct) return '';
  let source;
  if (outputModeIsAudio()) {
    // Audio queues can pin a specific source format ID. Prefer that exact
    // candidate over the generic bitrate-based source description.
    source = selectedAudioSource();
    if (source === state.analysis.source_audio && source) source = { ...source, filesize_estimated: true };
    // yt-dlp may pass through existing MP3 instead of re-encoding it to 320 kb/s.
    if (state.outputMode === 'audio_mp3' && source?.audio_codec && String(source.audio_codec).toLowerCase() !== 'mp3') {
      const output = formatBytes(state.analysis.mp3_320_estimated_output_bytes, true);
      if (output) return tr('Tamaño estimado de salida', 'Estimated output size') + ': ' + output;
    }
  } else {
    const height = Number(state.videoQuality);
    const rate = Number(state.videoFrameRate);
    // Auto MP4/MKV may be rewritten or use a provider-specific selector.
    if (!height && !rate && state.outputMode !== 'video_webm') return '';
    const candidates = currentVideoChoices().filter((row) => !rate || row.frame_rate === rate);
    const matching = candidates.filter((row) => row.height === (height || candidates[0]?.height));
    // Do not infer one arbitrary track size when multiple FPS groups match.
    if (matching.length === 1) source = height ? matching[0] : { ...matching[0], filesize_estimated: true };
  }
  const estimated = source?.filesize_estimated !== false;
  const bytes = formatBytes(source?.filesize, estimated);
  const label = estimated ? tr('Transferencia estimada', 'Estimated transfer') : tr('Transferencia', 'Transfer');
  return bytes ? label + ': ' + bytes : '';
}

function fpsUnavailableMessage(value) {
  const rates = eligibleFrameRates();
  if (rates.length === 1) {
    const rate = rates[0];
    if (value > rate) return tr('Esta opción solo llega a ' + rate + ' FPS.', 'This option only goes up to ' + rate + ' FPS.');
    return tr('Esta opción está disponible a ' + rate + ' FPS de origen.', 'This option has a ' + rate + ' FPS source track.');
  }
  return tr('No se pudo confirmar una pista de ' + value + ' FPS para esta opción.',
    'A ' + value + ' FPS source track could not be confirmed for this option.');
}

function frameRateField(rates) {
  return `<fieldset class="choice-chips media-fps"><legend>FPS</legend><div>${[['auto', tr('Original', 'Original')], ['30', '30'], ['60', '60']].map(([value, label]) => {
    if (value !== 'auto' && !rates.includes(Number(value))) {
      const reason = escapeHtml(fpsUnavailableMessage(Number(value)));
      return `<button type="button" class="blocked-fps" data-action="explain-fps" data-fps="${value}" aria-disabled="true" aria-description="${reason}" title="${reason}">${label}</button>`;
    }
    return `<label><input type="radio" name="fps" data-role="fps" value="${value}" ${value === state.videoFrameRate ? 'checked' : ''}><span>${label}</span></label>`;
  }).join('')}</div></fieldset>`;
}

function showMediaHint(message) {
  const status = root.querySelector('[data-role="media-hint"]');
  if (!status) return;
  window.clearTimeout(state.mediaHintTimer);
  status.textContent = message;
  state.mediaHintTimer = window.setTimeout(() => { status.textContent = ''; }, 3800);
}

function mediaSourceFacts(analysis, audio, heights, source) {
  const rawCodec = String(source?.audio_codec || '').trim();
  const codec = /^mp4a\.40\.\d+$/i.test(rawCodec) ? 'AAC'
    : /^opus$/i.test(rawCodec) ? 'Opus'
    : /^(aac|flac|alac|mp3)$/i.test(rawCodec) ? rawCodec.toUpperCase()
    : rawCodec.slice(0, 34);
  const bitrate = Math.round(Number(source?.bitrate_kbps));
  const height = Number(state.videoQuality) || Math.max(0, ...heights);
  const resolution = state.videoQuality === 'best' ? tr('Hasta ', 'Up to ') + height + 'p' : height + 'p';
  const facts = [analysis.duration_label, ...(audio ? [
    codec, Number.isFinite(bitrate) && bitrate > 0 ? `${bitrate} kb/s` : '',
  ] : [height ? resolution : ''])].filter(Boolean);
  return facts.length ? `<div class="media-source-facts" aria-label="${tr('Detalles del origen', 'Source details')}" data-i18n-skip>${facts.map((fact) => `<span>${escapeHtml(fact)}</span>`).join('')}</div>` : '';
}

function audioOutputControl(source) {
  const options = [['audio_mp3', 'MP3'], ['audio_m4a', 'M4A'], ['audio_opus', 'Opus'], ['audio_flac', 'FLAC']];
  const option = (mode, label, description = '') => `<label><input type="radio" name="output" data-role="output" value="${mode}" ${state.outputMode === mode ? 'checked' : ''} ${description ? `aria-description="${escapeHtml(description)}" title="${escapeHtml(description)}"` : ''}><span>${escapeHtml(label)}</span></label>`;
  const flacHint = source?.lossless ? '' : tr('FLAC no recupera la calidad perdida del original.', 'FLAC cannot restore quality lost in the source.');
  const mp3Hint = source?.audio_codec && String(source.audio_codec).toLowerCase() !== 'mp3' ? '320 kb/s' : '';
  return `<fieldset class="choice-chips media-audio-output"><legend>${tr('Formato de salida', 'Output format')}</legend>
    <div class="media-audio-formats">${options.map(([mode, label]) => option(mode, label, mode === 'audio_flac' ? flacHint : mode === 'audio_mp3' ? mp3Hint : '')).join('')}</div>
    <div class="media-audio-original">${option('audio_best', tr('Original', 'Original'), source?.lossless ? tr('Conserva el audio sin pérdida', 'Keeps the lossless source audio') : tr('Conserva el formato de origen', 'Keeps the source format'))}</div>
  </fieldset>`;
}

// First usable options are real observations, not a final choice list.
// Keep existing preferences and controls untouched until the final snapshot.
function analysisProgressMarkup(finalAvailable = false) {
  const preview = state.analysisPreview || state.earlyPreview;
  const choices = state.earlyChoices || [];
  const choice = currentEarlyChoice(state);
  const earlyLabel = option => [option.outputMode.replace('video_', '').toUpperCase(),option.height+'p',option.frameRate ? option.frameRate+' FPS' : ''].filter(Boolean).join(' · ');
  const earlyControls = choices.length ? `<fieldset class="choice-chips" data-role="early-choices"><legend>${tr('Calidades verificadas', 'Verified qualities')}</legend>
    ${choices.map(option => `<label><input type="radio" name="early-choice" data-role="early-choice" value="${escapeHtml(option.token)}" ${choice?.token === option.token ? 'checked' : ''} ${state.submitted ? 'disabled' : ''}><span>${escapeHtml(earlyLabel(option))}</span></label>`).join('')}
    </fieldset>` : '';
  const sourceThumbnail = safeThumbnail(preview.thumbnail);
  const thumbnail = sourceThumbnail || './assets/brand/clear-download-manager-celeste.webp';
  const heights = preview.availableVideoHeights.map(height => height + 'p').join(' · ');
  return `<div class="multimedia-grid" aria-live="polite">
    <article class="panel media-hero">
      <div class="media-thumb"><img class="${sourceThumbnail ? '' : 'is-placeholder'}" src="${escapeHtml(thumbnail)}" data-role="thumbnail" data-thumbnail-placeholder="${sourceThumbnail ? '0' : '1'}" alt="" loading="eager" decoding="async"></div>
      <div class="media-copy">
        <h2 class="media-title" data-i18n-skip>${escapeHtml(preview.title)}</h2>
        ${preview.creator ? `<p class="media-meta" data-i18n-skip>${escapeHtml(preview.creator)}</p>` : ''}
        ${preview.durationLabel ? `<p class="media-meta">${escapeHtml(preview.durationLabel)}</p>` : ''}
        ${heights ? `<p class="media-meta">${tr('Resoluciones encontradas', 'Resolutions found')}: ${escapeHtml(heights)}</p>` : ''}
        ${preview.audioAvailable ? `<p class="media-meta">${tr('Audio disponible', 'Audio available')}</p>` : ''}
        <p class="media-meta" data-role="analysis-progress-status">${finalAvailable ? tr('Comprobación terminada', 'Additional qualities checked') : tr('Comprobando más calidades…', 'Checking additional qualities…')}</p>
      </div>
    </article>
    ${earlyControls}
    <p class="inline-note">${choices.length ? tr('Puedes elegir una calidad verificada ahora. Las demás pueden aparecer después.', 'Select a verified quality now. Additional qualities may appear later.') : tr('Las opciones de descarga se activarán al terminar la comprobación.', 'Download options will become available when checking finishes.')}</p>
    ${finalAvailable ? `<button type="button" class="btn" data-action="show-all-qualities" ${state.submitted ? 'disabled' : ''}>${tr('Ver todas las calidades', 'Show all qualities')}</button>` : ''}
  </div>`;
}

function mediaMarkup() {
  const analysis = state.analysis || {};
  const audio = outputModeIsAudio();
  const rows = currentVideoChoices();
  const rates = eligibleFrameRates(rows);
  const heights = [...new Set(rows.map((row) => row.height))];
  const sourceAudio = audio ? selectedAudioSource() : null;
  const outputControl = audio ? audioOutputControl(sourceAudio) : choiceChips('output', tr('Formato de salida', 'Output format'),
    MEDIA_OUTPUT_OPTIONS.filter(([key]) => !outputModeIsAudio(key)).map(([key, label]) => [key, mediaModeLabel(key, label)]), state.outputMode);
  const size = estimateMediaDownload();
  const qualityControl = selectField('quality', tr('Resolución', 'Resolution'), [mediaOption('best', tr('Mejor disponible', 'Best available'), state.videoQuality),
    ...heights.map((height) => mediaOption(height, height + 'p', state.videoQuality))].join(''), { disabled: !heights.length });
  const rateControl = frameRateField(rates);
  const sourceThumbnail = safeThumbnail(analysis.thumbnail);
  const thumbnail = sourceThumbnail || './assets/brand/clear-download-manager-celeste.webp';
  return `<div class="multimedia-grid">
    <article class="panel media-hero">
      <div class="media-thumb"><img class="${sourceThumbnail ? '' : 'is-placeholder'}" src="${escapeHtml(thumbnail)}" data-role="thumbnail" data-thumbnail-placeholder="${sourceThumbnail ? '0' : '1'}" alt="" loading="eager" decoding="async"></div>
      <div class="media-copy">
        <h2 class="media-title" data-i18n-skip>${escapeHtml(analysis.title || tr('Contenido multimedia', 'Media content'))}</h2>
        ${analysis.creator ? `<p class="media-meta" data-i18n-skip>${escapeHtml(analysis.creator)}</p>` : ''}
        ${mediaSourceFacts(analysis, audio, heights, sourceAudio)}
        ${size ? `<p class="media-size">${escapeHtml(size)}</p>` : ''}
      </div>
      <button type="button" class="btn media-preview-button" data-action="preview" aria-label="${tr('Reproducir vista previa', 'Play preview')}">${icon('play')} ${tr('Vista previa', 'Preview')}</button>
    </article>
    <section class="media-options" aria-label="${tr('Opciones de descarga', 'Download options')}">
      ${choiceChips('media-type', tr('Contenido', 'Content'), [['video', 'Video'], ['audio', 'Audio']], audio ? 'audio' : 'video')}
      <div class="media-settings ${audio ? 'is-audio' : 'is-video'}">
        <div class="media-fields">
          <div class="media-option-card">${outputControl}</div>
          ${audio ? '' : `<div class="media-option-card">${qualityControl}</div><div class="media-option-card">${rateControl}</div>`}
        </div>
        <div class="media-save">
          <div class="media-destination field-group"><span class="field-label">${tr('Guardar en', 'Save to')}</span>${destinationControl()}</div>
          <label class="media-name field-group"><span class="field-label">${tr('Nombre del archivo', 'File name')}</span><div class="control"><input data-role="filename" value="${escapeHtml(state.filenameTouched ? state.filename : (state.useOriginalFileNames ? handoffFilename : ''))}" placeholder="${state.useOriginalFileNames ? tr('Automático (título original)', 'Automatic (original title)') : tr('Nombre asignado por Clear', 'Name assigned by Clear')}" maxlength="180" autocomplete="off"></div></label>
        </div>
      </div>
      ${state.formatError ? `<p class="inline-note" role="alert">${escapeHtml(state.formatError)}</p>` : ''}
      <div class="media-hint" role="status" aria-live="polite" data-role="media-hint"></div>
    </section>
  </div>`;
}

function directFileDescriptor(filename = '', contentType = '') {
  const extension = (String(filename).match(/\.([a-z0-9]{1,16})$/i)?.[1] || '').toLowerCase();
  const mime = String(contentType || '').toLowerCase();
  if (extension === 'pdf' || mime.includes('application/pdf')) return { extension: 'PDF', label: 'PDF', icon: 'pdf', kind: 'pdf' };
  if (['doc', 'docx', 'rtf', 'odt'].includes(extension) || mime.includes('word') || mime.includes('document')) return { extension: extension.toUpperCase() || 'DOC', label: 'Documento', icon: 'document', kind: 'document' };
  if (['ppt', 'pptx', 'odp'].includes(extension) || mime.includes('presentation') || mime.includes('powerpoint')) return { extension: extension.toUpperCase() || 'PPT', label: 'Presentación', icon: 'presentation', kind: 'presentation' };
  if (['zip', 'rar', '7z', 'tar', 'gz', 'bz2', 'xz', 'zst', 'cab', 'jar'].includes(extension) || mime.includes('zip') || mime.includes('compressed')) return { extension: extension.toUpperCase() || 'ZIP', label: 'Archivo comprimido', icon: 'archive', kind: 'archive' };
  if (['iso', 'img', 'vhd', 'vhdx'].includes(extension) || mime.includes('iso') || mime.includes('disk')) return { extension: extension.toUpperCase() || 'ISO', label: 'Imagen de disco', icon: 'disc', kind: 'disc' };
  if (['exe', 'msi', 'msix', 'appx', 'appxbundle'].includes(extension) || mime.includes('executable') || mime.includes('msdownload')) return { extension: extension.toUpperCase() || 'EXE', label: 'Aplicación', icon: 'package', kind: 'package' };
  if (['jpg', 'jpeg', 'png', 'webp', 'gif', 'bmp', 'svg', 'avif'].includes(extension) || mime.startsWith('image/')) return { extension: extension.toUpperCase() || 'IMG', label: 'Imagen', icon: 'image', kind: 'image' };
  if (['mp3', 'm4a', 'wav', 'flac', 'ogg', 'opus'].includes(extension) || mime.startsWith('audio/')) return { extension: extension.toUpperCase() || 'AUDIO', label: 'Audio', icon: 'audio', kind: 'audio' };
  if (['mp4', 'mkv', 'webm', 'mov', 'avi'].includes(extension) || mime.startsWith('video/')) return { extension: extension.toUpperCase() || 'VIDEO', label: 'Vídeo', icon: 'video', kind: 'video' };
  return { extension: extension.toUpperCase() || 'FILE', label: 'Archivo', icon: 'file', kind: 'generic' };
}

function httpFileVisual(descriptor) {
  return `<div class="http-file-visual file-${escapeHtml(descriptor.kind)}" role="img" aria-label="${escapeHtml(descriptor.label)}"><span class="http-file-sheet"><img class="http-file-sheet-image" src="./assets/http-file-sheet.webp" alt="" aria-hidden="true" draggable="false"><b>${escapeHtml(descriptor.extension)}</b></span></div>`;
}

function httpFilenameForQueue() {
  const directName = String(state.direct?.filename || 'descarga').trim() || 'descarga';
  const requested = String(state.filename || '').trim();
  if (!requested) return directName;
  if (/\.[a-z0-9]{1,16}$/i.test(requested) || !/\.[a-z0-9]{1,16}$/i.test(directName)) return requested;
  const extension = directName.match(/\.([a-z0-9]{1,16})$/i)?.[1] || '';
  return extension ? `${requested}.${extension}` : requested;
}

function httpCompactStateMarkup() {
  if (state.busy) {
    return `<section class="http-compact-state is-analyzing" aria-live="polite"><div class="http-state-icon"><span class="spinner"></span></div><div><small>ANALIZANDO</small><h2>Comprobando el archivo</h2><p>${escapeHtml(state.phase || 'Resolviendo el recurso y sus metadatos…')}</p></div></section>`;
  }
  if (state.error) {
    const errorContent = {
      html: [
        tr('El sitio envió una página web', 'The site sent a web page'),
        tr('Abre la página en tu navegador, usa su botón de descarga y copia el enlace directo al archivo.', 'Open the page in your browser, use its download button, and copy the direct file link.')
      ],
      access: [
        tr('El sitio no dio acceso al archivo', 'The site denied access to the file'),
        tr('Abre el enlace en tu navegador. Si pide iniciar sesión, hazlo allí y comprueba si el sitio ofrece un enlace directo.', 'Open the link in your browser. If it asks you to sign in, do that there and check whether the site offers a direct file link.')
      ],
      missing: [
        tr('No se encontró el archivo', 'The file was not found'),
        tr('El enlace podría haber cambiado o caducado. Copia uno nuevo desde el sitio.', 'The link may have changed or expired. Copy a new one from the site.')
      ]
    }[state.errorKind] || [
      tr('No se pudo comprobar el enlace', 'The link could not be checked'),
      tr('Verifica el enlace o pega otro para continuar.', 'Check the link or paste a different one to continue.')
    ];
    const [title, help] = errorContent;
    const placeholder = tr('Pega aquí el enlace directo', 'Paste the direct link here');
    return `<section class="http-compact-state is-error" aria-labelledby="http-error-title">
      <div class="http-error-intro" role="alert"><div class="http-state-icon" aria-hidden="true">${icon('link', 20)}</div><div class="http-state-copy"><h2 id="http-error-title">${title}</h2><p id="http-error-help">${help}</p></div></div>
      <form class="http-recovery-form" data-role="source-form">
        <label for="http-recovery-url" class="http-field-label">${tr('Enlace directo', 'Direct file link')}</label>
        <input id="http-recovery-url" type="url" class="url-input" data-role="url" placeholder="${placeholder}" aria-describedby="http-error-help" required autocomplete="off" spellcheck="false">
        <div class="http-state-actions">
          <button type="button" class="btn" data-action="close">${tr('Cancelar', 'Cancel')}</button>
          ${state.errorKind === 'generic' ? `<button type="button" class="btn" data-action="retry-analysis">${tr('Reintentar', 'Retry')}</button>` : ''}
          <button type="submit" class="btn primary strong">${tr('Comprobar enlace', 'Check link')}</button>
        </div>
      </form></section>`;
  }
  if (!state.direct) {
    return `<section class="http-compact-state is-analyzing" aria-live="polite"><div class="http-state-icon">${icon('link', 28)}</div><div><small>PREPARACIÓN HTTP</small><h2>Esperando el archivo</h2><p>El análisis comenzará automáticamente.</p></div></section>`;
  }
  const direct = state.direct;
  const descriptor = direct.descriptor || directFileDescriptor(direct.filename, direct.contentType);
  const knownSize = formatBytes(direct.contentLength);
  const sizeMarkup = knownSize ? `<span class="http-file-size">${escapeHtml(knownSize)}</span>` : '';
  const destinationLabel = displayWindowsPath(state.destination);
  const destination = `<div class="http-compact-control"><span class="http-field-label">Guardar en</span><div class="control split"><span data-role="destination-path" title="${escapeHtml(destinationLabel)}">${escapeHtml(destinationLabel)}</span><button type="button" class="btn" data-action="change-folder">Cambiar</button></div></div>`;
  return `<section class="http-compact-ready">
    <div class="http-file-anchor">${httpFileVisual(descriptor)}${sizeMarkup}</div>
    <div class="http-compact-fields"><label class="http-compact-control"><span class="http-field-label">Nombre</span><div class="control"><input data-role="filename" aria-label="Nombre del archivo" value="${escapeHtml(state.filenameTouched ? state.filename : (state.useOriginalFileNames ? direct.filename : ''))}" placeholder="${state.useOriginalFileNames ? '' : 'Nombre asignado por Clear'}" maxlength="180" autocomplete="off"></div></label>${destination}</div>
    <div class="http-compact-actions"><button type="button" class="btn" data-action="close">Cancelar</button><button type="button" class="btn primary strong" data-action="download" ${state.busy || state.submitted || state.error ? 'disabled' : ''}>Iniciar descarga</button></div>
  </section>`;
}

function directMarkup() {
  const destinationLabel = displayWindowsPath(state.destination);
  const destination = `<div class="control split"><span data-role="destination-path" title="${escapeHtml(destinationLabel)}">${escapeHtml(destinationLabel)}</span><button type="button" class="btn" data-action="change-folder">Cambiar</button></div>`;
  const filename = state.direct?.filename || 'Descarga';
  const extension = (filename.match(/\.([a-z0-9]{1,10})$/i)?.[1] || 'FILE').toUpperCase();
  const knownSize = formatBytes(state.direct?.contentLength);
  const sizeFact = knownSize ? `<div class="fact"><span>${tr('Tamaño', 'Size')}</span><strong data-role="file-size">${escapeHtml(knownSize)}</strong></div>` : '';
  let domain = platformInfo(state.source)[1];
  try { domain = new URL(state.direct?.url || state.source).hostname; } catch {}
  return `<div class="http-layout">
    <article class="panel accent-rail http-info"><div class="file-hero"><div class="file-poster"><div class="file-sheet" data-role="file-ext">.${escapeHtml(extension)}</div></div><div><div class="eyebrow">ARCHIVO DISPONIBLE</div><h2 class="file-title" data-role="file-name">${escapeHtml(filename)}</h2><div class="file-domain">${escapeHtml(domain)}</div></div></div>
      <div class="file-facts"><div class="fact"><span>Tipo de archivo</span><strong data-role="file-type">${escapeHtml(state.direct?.contentType || 'Archivo directo')}</strong></div><div class="fact"><span>Protocolo</span><strong>HTTPS/HTTP</strong></div>${sizeFact}<div class="fact"><span>Estado</span><strong>Listo para descargar</strong></div></div><div class="http-note">Se descargará como archivo original.</div></article>
    <article class="panel http-destination"><div class="panel-head"><div class="icon-box" data-role="destination-icon">${icon('folder')}</div><div><div class="panel-kicker">DESTINO</div><h3>Destino y opciones</h3></div></div><label class="field-group"><span class="field-label">Guardar en</span>${destination}</label><label class="field-group"><span class="field-label">Nombre del archivo</span><div class="control"><input data-role="filename" aria-label="Nombre del archivo" value="${escapeHtml(state.filenameTouched ? state.filename : '')}" placeholder="${state.useOriginalFileNames ? 'Automático (nombre original)' : 'Nombre asignado por Clear'}" maxlength="180" autocomplete="off"></div></label></article>
  </div>`;
}

function playlistFooterStatus() {
  const estimate = playlistSummary();
  const count = selectedItems().length;
  const selection = tr(`${count} seleccionados`, `${count} selected`);
  return estimate ? `${selection} · ${estimate}` : selection;
}

function playlistConfirmLabel() {
  const count = selectedItems().length;
  return tr(`Descargar (${count})`, `Download (${count})`);
}

function playlistIsAudio() {
  return !normalizedFormatLabel(state.playlistFormat).startsWith('video');
}

function playlistSelectionButton(all) {
  const count = selectedItems().length;
  return `<span class="check ${all ? 'on' : ''}" aria-hidden="true">${all ? icon('check', 14) : ''}</span><span data-role="selected-count">${tr(`${count} seleccionados`, `${count} selected`)}</span>`;
}

function playlistMarkup() {
  const allSelected = selectedItems().length === state.items.length && state.items.length > 0;
  const audio = playlistIsAudio();
  const videoCaps = PLAYLIST_FORMAT_OPTIONS.filter(([value]) => normalizedFormatLabel(value).startsWith('video'));
  const formatControl = audio
    ? selectField('playlist-format', tr('Formato', 'Format'), playlistFormatOptions())
    : selectField('playlist-format', tr('Resolución máxima · MP4', 'Maximum resolution · MP4'), videoCaps.map(([value]) => {
      const height = qualityFromText(value);
      return mediaOption(value, height && height !== 'best' ? height + 'p' : tr('Mejor disponible', 'Best available'), state.playlistFormat);
    }).join(''), { description: tr('Cada video conserva sus FPS de origen.', 'Each video keeps its source frame rate.') });
  const cover = safeThumbnail(state.analysis?.thumbnail || state.items.find((item) => item.thumbnail)?.thumbnail);
  const total = state.analysis?.playlist_total_count;
  const length = state.items.length;
  const durations = state.items.map((item) => item.expectedDurationSeconds);
  const minuteCount = durations.length && durations.every((value) => value > 0)
    ? Math.round(durations.reduce((sum, value) => sum + value, 0) / 60) : 0;
  const runtime = !minuteCount ? '' : (minuteCount >= 60 ? Math.floor(minuteCount / 60) + ' h ' : '') + (minuteCount % 60) + ' min';
  const limited = state.analysis?.playlist_truncated
    ? tr('Primeros ', 'First ') + length + (total > length ? tr(' de ', ' of ') + total : tr(' elementos', ' items'))
    : length + tr(' elementos', ' items');
  return `<div class="playlist-layout">
    <section class="playlist-main">
      <article class="panel playlist-summary">
        <div class="playlist-cover" aria-hidden="true">${cover ? `<img src="${escapeHtml(cover)}" data-role="thumbnail" alt="" decoding="async">` : playlistPrepLogo(24)}</div>
        <div class="playlist-copy"><h2 class="playlist-title" data-i18n-skip>${escapeHtml(state.analysis?.title || 'Playlist')}</h2>
        <div class="playlist-meta"><span data-i18n-skip>${escapeHtml(state.analysis?.creator || tr('Origen multimedia', 'Media source'))}</span> · ${limited}${runtime ? " · " + runtime : ""}</div></div>
      </article>
      <div class="panel playlist-list">
        <div class="playlist-prep-toolbar">
          <button type="button" class="select-all" data-action="select-all" aria-pressed="${allSelected}" aria-label="${tr('Seleccionar todo', 'Select all')}">${playlistSelectionButton(allSelected)}</button>
          <input type="search" data-role="playlist-filter" value="${escapeHtml(state.playlistFilter)}" placeholder="${tr('Buscar en la playlist…', 'Search in playlist…')}" aria-label="${tr('Buscar en la playlist', 'Search in playlist')}">
        </div>
        ${playlistListMarkup()}
      </div>
    </section>
    <aside class="panel playlist-side">
      <h3>${tr('Opciones de descarga', 'Download options')}</h3>
      ${choiceChips('playlist-type', tr('Contenido', 'Content'), [['video', 'Video'], ['audio', 'Audio']], audio ? 'audio' : 'video')}
      ${formatControl}
      ${state.playlistFormat === 'FLAC' ? `<p class="inline-note">${tr('FLAC no recupera calidad perdida en el audio de origen.', 'FLAC cannot restore audio quality lost in the source.')}</p>` : ''}
      <div class="field-group playlist-destination"><span class="field-label">${tr('Guardar en', 'Save to')}</span>${destinationControl()}</div>
      <label class="field-group"><span class="field-label">${tr('Nombre de la carpeta', 'Folder name')}</span><div class="control"><input data-role="playlist-folder" maxlength="120" value="${escapeHtml(state.playlistFolder)}" autocomplete="off"></div></label>
      <button type="button" class="btn playlist-size-button" data-action="refine-sizes" ${canRefineSizes() ? '' : 'hidden'}>${tr('Completar estimación de tamaño', 'Refine size estimate')}</button>
    </aside>
  </div>`;
}

function restoreControlFocus(role, value) {
  const candidates = [...root.querySelectorAll(`[data-role="${CSS.escape(role)}"]`)];
  const target = candidates.find((node) => node.value === value) || candidates.find((node) => node.checked) || candidates[0] || root.querySelector(`[data-action="${CSS.escape(role)}"]`);
  target?.focus({ preventScroll: true });
}

function changePlaylistFormat(value, role) {
  if (!PLAYLIST_FORMAT_OPTIONS.some(([format]) => format === value)) return;
  state.playlistFormat = value;
  if (playlistIsAudio()) state.playlistAudio = value;
  else state.playlistVideo = value;
  persistMediaDownloadPreferences('playlist');
  state.sizeGeneration += 1;
  state.sizeRefine = false;
  for (const item of state.items) primePlaylistSize(item);
  render();
  restoreControlFocus(role, role === 'playlist-type' ? playlistIsAudio() ? 'audio' : 'video' : value);
  startSizeAnalysis(state.sizeGeneration);
}

function render() {
  const contentScroll = root.querySelector('.content')?.scrollTop || 0;
  const listScroll = root.querySelector('[data-role="track-scroll"]')?.scrollTop || 0;
  const isPlaylist = state.kind === 'playlist' || state.analysis?.kind === 'playlist';
  const isDirect = Boolean(state.direct) && !isPlaylist;
  const earlyChoice = !isPlaylist && !isDirect ? currentEarlyChoice(state) : null;
  if (!isPlaylist && !isDirect && state.analysis && !earlyChoice) { normalizeMediaAvailability(); chooseFormat(); }
  const confirmBlocked = state.submitted || Boolean(state.error) || (!earlyChoice && (state.busy || Boolean(state.formatError) || (!state.analysis && !state.direct) || (isPlaylist && !selectedItems().length)));
  const title = isHttpPreparation || isDirect ? tr('Preparar descarga HTTP', 'Prepare HTTP download')
    : isPlaylist ? tr('Preparar playlist', 'Prepare playlist') : tr('Preparar contenido multimedia', 'Prepare media download');
  document.documentElement.lang = activeLocale();
  document.title = `${title} · Clear Download Manager`;
  const httpCompact = isHttpPreparation;
  const brandIconVariant = iconVariantForColor(state.appearance?.accent || loadStoredAppearance().accent);
  const body = httpCompact
    ? httpCompactStateMarkup()
    : state.error
    ? `<section class="state-message"><strong>${escapeHtml(state.error)}</strong><button type="button" class="btn" data-action="retry-analysis">Reintentar análisis</button></section>`
    : earlyChoice && state.analysis
      ? analysisProgressMarkup(true)
      : state.busy && state.analysisPreview && !state.analysis && !state.direct
      ? analysisProgressMarkup()
      : !state.analysis && !state.direct
      ? `<section class="state-message">${icon('link')}<h2>Preparar una descarga</h2><p>Pega un enlace multimedia, playlist o archivo directo y pulsa Analizar.</p></section>`
      : isPlaylist ? playlistMarkup() : isDirect ? directMarkup() : mediaMarkup();
  const confirmLabel = isPlaylist ? playlistConfirmLabel() : isDirect ? tr('Iniciar descarga', 'Start download') : tr('Descargar', 'Download');
  const titlebar = `<header class="titlebar" data-tauri-drag-region><div class="titlebar-left" data-tauri-drag-region><img class="cdm-brand-logo" data-cdm-brand-logo data-brand-icon-base="./assets/brand" src="./assets/brand/clear-download-manager-${brandIconVariant}.webp" alt="Clear Download Manager"><span>Clear Download Manager</span></div><div class="window-buttons">${httpCompact ? '' : `<button type="button" data-action="maximize" aria-label="Maximizar/restaurar" title="Maximizar/restaurar">${icon('maximize')}</button>`}<button type="button" data-action="close" aria-label="Cerrar" title="Cerrar">${icon('x')}</button></div></header>`;
  if (httpCompact) {
    root.innerHTML = `<section class="app-window http-compact-window" data-window-type="http" aria-labelledby="window-title">${titlebar}<main class="content http-compact-content"><h1 id="window-title" class="visually-hidden">${title}</h1>${body}</main></section>`;
  } else {
    const footerStatus = state.busy && state.analysisPreview ? tr('Comprobando más calidades…', 'Checking additional qualities…')
      : state.busy ? tr('Analizando contenido', 'Analyzing content')
      : state.error ? tr('No se puede confirmar esta fuente', 'This source cannot be confirmed')
      : isPlaylist && state.analysis ? playlistFooterStatus()
      : tr('Listo para confirmar', 'Ready to confirm');
    root.innerHTML = `<section class="app-window" data-window-type="${isPlaylist ? 'playlist' : 'multimedia'}" aria-labelledby="window-title">${titlebar}<h1 id="window-title" class="visually-hidden">${title}</h1><form class="url-row" data-role="source-form"><div>${platformLogo(state.source)}</div><input class="url-input" data-role="url" value="${escapeHtml(state.source)}" placeholder="Pega un enlace multimedia, playlist o archivo directo" aria-label="Enlace de descarga"><button type="submit" class="btn" data-action="analyze" ${state.busy ? 'disabled' : ''}>${state.busy ? 'Analizando…' : 'Analizar'}</button></form><main class="content" style="position:relative">${body}<div class="loading-overlay" data-role="loading-overlay" ${state.busy && !state.analysisPreview ? '' : 'hidden'}><div class="loading-card">${state.componentProgress ? renderOptionalComponentProgress(state.componentProgress) : `<div class="spinner"></div><strong data-role="loading-title">${escapeHtml(state.phase)}</strong><span data-role="loading-detail">Espera a que termine el análisis para confirmar la descarga.</span>`}</div></div></main><footer class="footer"><div class="status"><span class="status-dot"></span><span data-role="footer-status">${escapeHtml(footerStatus)}</span></div><div class="actions"><button type="button" class="btn" data-action="close">${tr('Cancelar', 'Cancel')}</button><button type="button" class="btn primary strong" data-action="download" ${confirmBlocked ? 'disabled' : ''}>${confirmLabel}</button></div></footer></section>`;
  }
  // HTTP and multimedia renderers share the same runtime catalog.  Applying
  // it after either branch prevents compact HTTP states from retaining the
  // legacy Spanish labels while a window is rebuilt.
  localizeDom(root, activeLocale());
  if (httpCompact && state.error && state.focusHttpError) {
    state.focusHttpError = false;
    state.focusHttpResult = false;
    root.querySelector('#http-recovery-url')?.focus({ preventScroll: true });
  } else if (httpCompact && !state.busy && state.direct && state.focusHttpResult) {
    state.focusHttpResult = false;
    root.querySelector('[data-role="filename"]')?.focus({ preventScroll: true });
  }
  const contentViewport = root.querySelector('.content');
  if (contentViewport && !state.busy) contentViewport.scrollTop = contentScroll;
  root.querySelector('.app-dot')?.remove();
  bindSubwindowThumbnailLifecycle();
  const titlebarNode = root.querySelector('.titlebar');
  titlebarNode?.addEventListener('pointerdown', (event) => {
    if (event.button !== 0 || event.target.closest('button, input, select, a, [data-action]')) return;
    event.preventDefault();
    void invoke('preparation_window_start_dragging', { label: windowLabel }).catch(() => {});
  });
  titlebarNode?.addEventListener('dblclick', (event) => {
    if (httpCompact) return;
    if (event.target.closest('button, input, select, a, [data-action]')) return;
    event.preventDefault();
    void invoke('preparation_window_action', { label: windowLabel, action: 'maximize' }).catch(() => {});
  });
  document.querySelectorAll('[data-action="preview"]').forEach((node) => {
    node.tabIndex = 0;
    const openMediaPreview = () => {
      if (node.dataset.previewOpening === '1' || !state.source || !state.analysis || state.busy) return;
      node.dataset.previewOpening = '1';
      void invoke('open_online_media_player', { url: state.source }).catch(showError).finally(() => { delete node.dataset.previewOpening; });
    };
    node.onclick = openMediaPreview;
    node.onkeydown = (event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); openMediaPreview(); } };
  });
  if (isPlaylist && !state.busy && !state.error) {
    bindVirtualList();
    const list = root.querySelector('[data-role="track-scroll"]');
    if (list && listScroll) { list.scrollTop = listScroll; renderVisibleRows(); }
  }
}

function paintRow(itemId) {
  const row = document.querySelector(`[data-track-id="${CSS.escape(String(itemId))}"]`);
  const item = state.items[Number(row?.dataset.trackIndex)];
  if (!row || !item) return;
  row.classList.toggle('selected', Boolean(item.selected));
  row.classList.toggle('is-selected', Boolean(item.selected));
  row.setAttribute('aria-selected', String(Boolean(item.selected)));
  const check = row.querySelector('.track-check');
  const input = row.querySelector('[data-role="item-check"]');
  if (input) input.checked = Boolean(item.selected);
  if (check) {
    check.classList.toggle('on', Boolean(item.selected));
    const visual = check.querySelector('span');
    if (visual) visual.innerHTML = item.selected ? icon('check', 14) : '';
    check.setAttribute('aria-label', `${item.selected ? tr('Excluir', 'Exclude') : tr('Incluir', 'Include')} ${item.title}`);
  }
}

function paintSummary() {
  const selected = selectedItems().length;
  const submit = document.querySelector('[data-action="download"]');
  if (submit) {
    submit.disabled = state.busy || Boolean(state.error) || !selected;
    submit.textContent = playlistConfirmLabel();
  }
  const refine = root.querySelector('[data-action="refine-sizes"]');
  if (refine) refine.hidden = !canRefineSizes();
  const summary = document.querySelector('[data-role="footer-status"]');
  if (summary && !state.busy && !state.error) summary.textContent = playlistFooterStatus();
  const selectAll = document.querySelector('[data-action="select-all"]');
  const allSelected = selected === state.items.length && state.items.length > 0;
  if (selectAll) {
    selectAll.setAttribute('aria-pressed', String(allSelected));
    selectAll.innerHTML = playlistSelectionButton(allSelected);
  }
}

function bindSubwindowThumbnailLifecycle() {
  root.querySelectorAll('img[data-role="thumbnail"], img[data-role="track-thumbnail"]').forEach((image) => {
    if (image.dataset.thumbnailLifecycleBound === '1') return;
    image.dataset.thumbnailLifecycleBound = '1';
    const markLoaded = () => {
      image.classList.add('loaded');
      image.dataset.thumbnailState = 'loaded';
    };
    const markFailed = () => {
      if (image.dataset.thumbnailPlaceholder === '1' || image.dataset.thumbnailFallback === '1') {
        image.classList.add('loaded', 'is-fallback');
        image.dataset.thumbnailState = 'failed';
        return;
      }
      image.dataset.thumbnailFallback = '1';
      image.dataset.thumbnailPlaceholder = '1';
      image.src = './assets/brand/clear-download-manager-celeste.webp';
    };
    image.addEventListener('load', markLoaded, { signal: abortController.signal });
    image.addEventListener('error', markFailed, { signal: abortController.signal });
    if (image.complete) {
      if (image.naturalWidth > 0) markLoaded();
      else markFailed();
    }
  });
}

function filterPlaylistRows() {
  const fold = (value) => String(value).normalize('NFD').replace(/\p{Diacritic}/gu, '').toLowerCase().trim();
  const query = fold(state.playlistFilter);
  state.playlistRows = query ? state.items.filter(({title, creator}) => fold(`${title} ${creator}`).includes(query)) : state.items;
  state.visibleStart = -1;
  const list = root.querySelector('[data-role="track-scroll"]');
  const empty = list?.querySelector('[data-role="no-playlist-matches"]');
  if (empty) empty.hidden = state.playlistRows.length > 0;
}

function renderVisibleRows() {
  const list = root.querySelector('[data-role="track-scroll"]');
  const content = root.querySelector('[data-role="track-content"]');
  if (!list || !content) return;
  const scale = Number.parseFloat(getComputedStyle(root).getPropertyValue('--ui-scale')) || 1;
  state.rowHeight = Number(getComputedStyle(list).getPropertyValue('--track-row-base')) * scale;
  const start = Math.max(0, Math.floor(list.scrollTop / state.rowHeight) - 3);
  const end = Math.min(state.playlistRows.length, start + Math.ceil(list.clientHeight / state.rowHeight) + 7);
  if (state.visibleStart === start && state.visibleEnd === end) return;
  state.visibleStart = start;
  state.visibleEnd = end;
  content.style.height = `${state.playlistRows.length * state.rowHeight}px`;
  content.style.paddingTop = `${start * state.rowHeight}px`;
  content.innerHTML = state.playlistRows.slice(start, end).map(playlistRow).join('');
  localizeDom(content, activeLocale());
  bindSubwindowThumbnailLifecycle();
  content.querySelectorAll('img[data-track-thumb-key]').forEach((image) => {
    image.addEventListener('error', () => { image.src = './assets/brand/clear-download-manager-celeste.webp'; image.classList.add('is-fallback'); }, { once: true, signal: abortController.signal });
  });
}

function bindVirtualList() {
  state.listController?.abort();
  state.listController = new AbortController();
  const list = document.querySelector('[data-role="track-scroll"]');
  if (!list) return;
  filterPlaylistRows();
  list.addEventListener('scroll', () => { renderVisibleRows(); }, { passive: true, signal: state.listController.signal });
  list.addEventListener('wheel', (event) => { if (list.scrollHeight > list.clientHeight) event.stopPropagation(); }, { passive: true, signal: state.listController.signal });
  window.addEventListener('resize', () => { state.visibleStart = -1; renderVisibleRows(); }, { passive: true, signal: state.listController.signal });
  renderVisibleRows();
}

function sourceLooksPlaylist(value) { return /[?&](?:list|playlist|album)=|\/playlist(?:[/?]|$)/i.test(String(value || '')); }

function preparationErrorKind(error) {
  const raw = String(error?.message || error || '');
  if (/html_direct_unsupported/i.test(raw)) return 'html';
  if (/^http_probe_status:(?:401|403)$/.test(raw.trim())) return 'access';
  if (/^http_probe_status:(?:404|410)$/.test(raw.trim())) return 'missing';
  return 'generic';
}

function recordPreparationError(error, source) {
  state.analysisPreview = null;
  resetEarlyChoice(state);
  state.errorKind = preparationErrorKind(error);
  state.focusHttpError = true;
  state.error = friendlyAnalysisError(error, source);
}

function friendlyAnalysisError(error, source = state.source) {
  const raw = String(error?.message || error || '').trim();
  const isTikTok = /tiktok\.com|\/tiktok\b/i.test(String(source || ''));
  if (/could not copy .*cookie|failed to copy .*cookie|cookie database|base de cookies/i.test(raw)) {
    return tr('No se pudo abrir la sesión de cookies del navegador. Se intentó continuar sin cookies.', 'Could not read the browser session. The app tried again without cookies.');
  }
  if (preparationErrorKind(error) === 'access') {
    return tr('El sitio no dio acceso al archivo. Comprueba el enlace desde tu navegador.', 'The site denied access to the file. Check the link in your browser.');
  }
  if (preparationErrorKind(error) === 'missing') {
    return tr('No se encontró el archivo. Copia un enlace nuevo desde el sitio.', 'The file was not found. Copy a new link from the site.');
  }
  if (/html_direct_unsupported/i.test(raw)) {
    return tr('El enlace devolvió una página web. Copia el enlace directo al archivo.', 'This link returned a web page. Copy the direct link to the file.');
  }
  if (isTikTok && /unexpected response|webpage request|yt-dlp|github\.com\/yt-dlp/i.test(raw)) {
    return tr('TikTok no entregó los metadatos. Comprueba que el video sea público y vuelve a intentarlo.', 'TikTok did not return metadata. Check that the video is public and try again.');
  }
  const short = raw.length > 700 ? `${raw.slice(0, 700)}…` : raw;
  return translateRuntimeText(short, activeLocale()) || tr('No se pudo analizar el enlace.', 'The link could not be analyzed.');
}

function normalizeDirectInspection(result) {
  const filename = result?.suggested_filename || 'descarga';
  state.direct = {
    filename,
    url: result?.normalized_url || state.source,
    contentType: result?.content_type || '',
    contentLength: Number(result?.content_length || 0) || null,
    host: result?.host || '',
    descriptor: directFileDescriptor(filename, result?.content_type || '')
  };
  state.analysis = null;
  state.analysisPreview = null;
  resetEarlyChoice(state);
  state.kind = 'direct';
  if (!state.filenameTouched) state.filename = '';
}

async function analyzeSource() {
  const source = String(state.source || '').trim();
  if (!source) return;
  state.closeRequested = false;
  const requestId = state.analysisRequestId + 1;
  state.analysisRequestId = requestId;
  state.activeAnalysisRequestId = requestId;
  state.sizeGeneration += 1;
  state.sizeQueue = [];
  state.error = '';
  state.errorKind = '';
  state.focusHttpError = false;
  state.componentProgress = null;
  state.analysis = null;
  state.analysisPreview = null;
  resetEarlyChoice(state);
  state.analysisSource = '';
  state.formatError = '';
  state.direct = null;
  state.playlistFilter = '';
  state.playlistFolder = '';
  state.sizeRefine = false;
  analysisCache.clear();
  state.busy = true;
  state.phase = tr('Analizando la fuente…', 'Analyzing source…');
  render();
  const generation = state.sizeGeneration;
  try {
    const inspected = await invoke('inspect_download_url', { url: source });
    if (!analysisIsCurrent(requestId, generation)) return;
    if (inspected?.kind === 'http_error') throw new Error(`http_probe_status:${Number(inspected?.http_status)}`);
    const inspectedContentType = String(inspected?.content_type || '').split(';')[0].trim().toLowerCase();
    const inspectedIsHtml = inspected?.kind === 'html_page'
      || ['text/html', 'application/xhtml+xml'].includes(inspectedContentType);
    if (inspectedIsHtml) throw new Error('html_direct_unsupported');
    const shouldResolveMedia = !isHttpPreparation && (
      inspected?.requires_media_resolver
      || inspected?.kind === 'media'
      || inspected?.kind === 'generic_url'
      || sourceLooksPlaylist(source)
    );
    if (shouldResolveMedia) {
      state.phase = sourceLooksPlaylist(source)
        ? tr('Analizando elementos de la playlist…', 'Analyzing playlist items…')
        : tr('Resolviendo metadatos multimedia…', 'Resolving media metadata…');
      state.analysisSource = inspected?.normalized_url || source;
      const media = await invokeMediaAnalysisWithRetry(state.analysisSource, generation, requestId);
      if (!analysisIsCurrent(requestId, generation)) return;
      state.analysisPreview = null;
      state.analysis = media;
      state.kind = media?.kind === 'playlist' ? 'playlist' : 'media';
      if (state.kind === 'playlist') resetEarlyChoice(state);
      state.title = String(media?.title || 'Contenido multimedia');
      state.creator = String(media?.creator || tr('Origen multimedia', 'Media source'));
      state.playlistFolder = String(media?.title || '').slice(0, 120);
      state.items = Array.isArray(media?.items) ? media.items.slice(0, PLAYLIST_LIMIT).map(mapPlaylistItem) : [];
      state.busy = false;
      render();
      if (state.kind === 'playlist') startSizeAnalysis(generation);
      return;
    }
    if (!analysisIsCurrent(requestId, generation)) return;
    normalizeDirectInspection(inspected);
  } catch (error) {
    if (analysisIsCurrent(requestId, generation)) recordPreparationError(error, source);
  } finally {
    if (analysisIsCurrent(requestId, generation)) {
      state.busy = false;
      if (state.error) render();
      else if (state.direct) render();
    }
  }
}

function selectedFormatForItem(result) {
  const formats = Array.isArray(result?.formats) ? result.formats : [];
  const label = normalizedFormatLabel(state.playlistFormat);
  if (/original|flac|opus|mp3/.test(label)) return formats.find((format) => format.id === 'bestaudio/best')
    || formats.find((format) => format.audio_only);
  if (label.includes('m4a')) return formats.find((format) => /m4a/i.test(`${format.ext || ''} ${format.label || ''}`)) || formats.find((format) => format.audio_only);
  if (label.includes('video')) {
    const cap = Number(qualityFromText(label)) || Infinity;
    // Playlists use a resolution cap, not an exact per-item promise.
    const choices = videoChoices(result?.video_choices, 'video_mp4').filter((row) => row.height <= cap);
    const matching = choices.filter((row) => row.height === choices[0]?.height);
    return matching.length === 1 ? matching[0] : null;
  }
  return formats.find((format) => format.audio_only) || formats[0];
}

function canRefineSizes() {
  return !state.sizeRefine && state.items.some((item) => item.selected && item.sourceUrl && item.sizeStatus === 'pending' && !state.sizeQueue.includes(item));
}

function pumpSizeAnalysis(generation) {
  if (generation !== state.sizeGeneration || state.closeRequested) return;
  while (state.sizeWorkers < 2 && state.sizeQueue.length) {
    const item = state.sizeQueue.shift();
    if (!item.selected || !item.sourceUrl || item.sizeStatus !== 'pending') continue;
    const url = item.selectedSourceUrl || item.sourceUrl;
    item.sizeStatus = 'analyzing';
    state.sizeWorkers += 1;
    const cached = analysisCache.get(url);
    const task = cached
      ? Promise.resolve(cached)
      : invokeMediaAnalysisWithRetry(url, generation).then((result) => {
        if (result && generation === state.sizeGeneration) {
          analysisCache.set(url, result);
          while (analysisCache.size > 160) analysisCache.delete(analysisCache.keys().next().value);
        }
        return result;
      });
    task.then((result) => {
      if (generation !== state.sizeGeneration) return;
      if (primePlaylistSize(item, result)) return;
      const format = state.playlistFormat === 'MP3 320 kbps' ? null : selectedFormatForItem(result);
      const bytes = Number(format?.filesize);
      item.filesize = Number.isSafeInteger(bytes) && bytes > 0 ? bytes : null;
      item.sizeBasis = item.filesize ? 'source' : '';
      // Playlist jobs select tracks by generic rules, not exact format IDs.
      item.sizeEstimated = true;
      item.sizeStatus = item.filesize ? 'known' : 'unknown';
    }).catch(() => { if (generation === state.sizeGeneration) item.sizeStatus = 'unknown'; }).finally(() => {
      state.sizeWorkers = Math.max(0, state.sizeWorkers - 1);
      if (generation === state.sizeGeneration) paintSummary();
      if (!state.closeRequested) {
        const current = state.sizeGeneration;
        window.setTimeout(() => pumpSizeAnalysis(current), 80);
      }
    });
  }
}

function startSizeAnalysis(generation = state.sizeGeneration) {
  if (generation !== state.sizeGeneration) return;
  const candidates = state.items.filter((item) => item.selected && item.sourceUrl && item.sizeStatus === 'pending');
  state.sizeQueue = state.sizeRefine ? candidates : candidates.slice(0, AUTOMATIC_SIZE_LIMIT);
  paintSummary();
  if (state.sizeQueue.length) window.setTimeout(() => pumpSizeAnalysis(generation), 150);
}

async function chooseDestination() {
  if (previewMode) return;
  try {
    const scope = state.direct || isHttpPreparation ? null : mediaDestinationScope();
    const value = await chooseDestinationDirectory(invoke, scope);
    if (value) {
      if (scope) { state.mediaDirectories[scope] = String(value); render(); restoreControlFocus('change-folder', ''); return; }
      state.destination = String(value);
      const label = displayWindowsPath(state.destination);
      document.querySelectorAll('[data-role="destination-path"]').forEach((node) => {
        if (node.classList.contains('download-path')) node.outerHTML = downloadPathMarkup(state.destination);
        else { node.textContent = label; node.title = label; }
      });
    }
  } catch (error) { showError(error); }
}

function updateComponentInstallProgress(progress = {}) {
  const label = optionalComponentProgressLabel(progress);
  if (!label) return;
  state.componentProgress = { ...progress };
  state.phase = label;
  state.busy = true;
  render();
}

function showError(error) {
  recordPreparationError(error, state.source);
  state.busy = false;
  state.submitted = false;
  state.componentProgress = null;
  render();
}

async function confirmDownload() {
  const isPlaylist = state.kind === 'playlist' || state.analysis?.kind === 'playlist';
  const earlyChoice = !isPlaylist && !state.direct ? currentEarlyChoice(state) : null;
  if (state.submitted || state.error || (!earlyChoice && (state.busy || (!state.analysis && !state.direct) || (isPlaylist && !selectedItems().length)))) return;
  state.formatError = '';
  const format = !earlyChoice && !isPlaylist && !state.direct ? chooseFormat() : null;
  if (!earlyChoice && !isPlaylist && !state.direct && (!format || outputModeIsAudio() !== Boolean(format.audio_only))) {
    state.formatError = state.formatError || tr('Selecciona una calidad disponible.', 'Select an available quality.');
    render();
    return;
  }
  state.submitted = true;
  state.busy = true; state.phase = tr('Añadiendo a la cola…', 'Adding to queue…'); render();
  try {
    if (earlyChoice) {
      await invoke('queue_media_download_secure', {
        url: state.analysisSource, title: state.earlyPreview?.title || 'Contenido multimedia',
        thumbnail: state.earlyPreview?.thumbnail || null, formatSelector: '',
        outputMode: earlyChoice.outputMode, expectedDurationSeconds: Number(state.analysis?.duration_seconds || 0) || null,
        filename: state.filenameTouched && state.filename.trim() ? state.filename.trim() : null,
        useBraveCookies: false, cookiesPath: null, earlyChoiceToken: earlyChoice.token,
        analysisRequestId: state.activeAnalysisRequestId, preparationGeneration
      });
      await closePreparationAndReturnToMain();
      return;
    } else if (state.kind === 'playlist') {
      const items = selectedItems().map((item) => ({ sourceId: item.sourceId, sourceUrl: item.sourceUrl, metadataUrl: item.metadataUrl, selectedSourceUrl: item.selectedSourceUrl, resolutionState: item.resolutionState || 'ready', providerId: item.providerId, title: item.title, creator: item.creator, thumbnail: item.thumbnail, durationLabel: item.durationLabel, expectedDurationSeconds: item.expectedDurationSeconds }));
      await invokeWithOptionalComponent(invoke, 'queue_playlist_selection', { playlistTitle: state.analysis?.title || 'Playlist', folderName: state.playlistFolder.trim() || null, items, format: state.playlistFormat }, { onProgress: updateComponentInstallProgress });
    } else if (state.direct) {
      await invoke('queue_http_download', { url: state.direct.url, filename: state.filenameTouched && state.filename.trim() ? httpFilenameForQueue() : null, extensionFilename: (state.useHandoffFilename && handoffFilename) || state.direct.filename, extensionMime: null, extensionExpectedExtension: null });
    } else {
      const selectedSelector = state.videoQuality !== 'best' && selectorHasUnsafeBestFallback(state.selectedFormat, state.videoQuality)
        ? videoSelectorForQuality(state.videoQuality)
        : (state.selectedFormat || format?.id || videoSelectorForQuality(state.videoQuality));
      await invokeWithOptionalComponent(invoke, 'queue_media_download_secure', { url: state.source, title: state.analysis?.title || 'Contenido multimedia', thumbnail: state.analysis?.thumbnail || null, formatSelector: constrainedVideoSelector(state.outputMode, state.videoQuality, state.videoFrameRate, { exactHeight: !outputModeIsAudio() && state.videoQuality !== 'best' }) || selectedSelector, outputMode: state.outputMode, expectedDurationSeconds: Number(state.analysis?.duration_seconds || 0) || null, filename: state.filenameTouched && state.filename.trim() ? state.filename.trim() : null, useBraveCookies: Boolean(state.sessionConsent), cookiesPath: state.cookiesPath || null }, { onProgress: updateComponentInstallProgress });
    }
    state.busy = false;
    // The preparation surface is only for choosing options. Once confirmed,
    // close it and reveal the real manager so there is no fake "sent" screen
    // and no extra click for the user.
    await invoke('preparation_window_action', { label: windowLabel, action: 'close' }).catch(() => {});
    await invoke('wake_main_window').catch(() => invoke('show_main_window').catch(() => {}));
  } catch (error) {
    if (/download_location_cancelled/.test(String(error?.message || error))) {
      state.busy = Boolean(earlyChoice && !state.analysis && !state.error);
      state.submitted = false;
      state.phase = '';
      render();
      return;
    }
    showError(error);
  }
}

document.addEventListener('submit', (event) => {
  if (!event.target.matches('[data-role="source-form"]')) return;
  event.preventDefault();
  if (state.busy) return;
  const nextSource = String(event.target.querySelector('[data-role="url"]')?.value || '').trim();
  if (!nextSource) return;
  if (isHttpPreparation) {
    state.focusHttpResult = true;
    if (nextSource !== state.source) {
      state.filename = '';
      state.filenameTouched = false;
      state.useHandoffFilename = false;
    }
  }
  state.source = nextSource;
  void analyzeSource();
}, { signal: abortController.signal });
document.addEventListener('click', (event) => {
  const actionNode = event.target.closest?.('[data-action]');
  const action = actionNode?.dataset.action;
  if (action === 'install-optional-component') { resolveOptionalComponentPrompt(true); return; }
  if (action === 'dismiss-optional-component') { resolveOptionalComponentPrompt(false); return; }
  if (['maximize', 'close'].includes(action)) {
    if (action === 'close') {
      if (state.closeRequested) return;
      state.closeRequested = true;
      state.sizeGeneration += 1;
      state.analysisRequestId += 1;
      state.activeAnalysisRequestId = 0;
      state.sizeQueue = [];
      state.listController?.abort();
    }
    void invoke('preparation_window_action', { label: windowLabel, action }).catch(showError);
    return;
  }
  if (action === 'download') { void confirmDownload(); return; }
  if (action === 'show-all-qualities' && state.analysis && !state.submitted) { resetEarlyChoice(state); render(); return; }
  if (action === 'explain-fps') { showMediaHint(fpsUnavailableMessage(Number(actionNode.dataset.fps))); return; }
  if (action === 'retry-analysis') { void analyzeSource(); return; }
  if (action === 'refine-sizes') {
    state.sizeRefine = true;
    startSizeAnalysis();
    root.querySelector('[data-action="download"]')?.focus({preventScroll:true});
    return;
  }
  if (action === 'change-folder') { void chooseDestination(); return; }
  if (action === 'preview-track') {
    const preview = actionNode;
    const item = state.items.find((entry) => String(entry.id) === String(preview.closest('[data-track-id]')?.dataset.trackId));
    if (item?.sourceUrl) { preview.disabled = true; void invoke('open_online_media_player', { url: item.sourceUrl }).catch(showError).finally(() => { preview.disabled = false; }); }
    return;
  }
  if (!actionNode) {
    const row = event.target.closest?.('[data-track-id]');
    if (row && !event.target.closest('button,input,.track-check')) {
      const input = row.querySelector('[data-role="item-check"]');
      if (input) {
        input.checked = !input.checked;
        input.dispatchEvent(new Event('change', { bubbles: true }));
      }
    }
    return;
  }
  if (action === 'select-all') {
    const selectAll = actionNode;
    const next = selectAll.getAttribute('aria-pressed') !== 'true';
    state.items.forEach((item) => { item.selected = next; });
    document.querySelectorAll('[data-track-id]').forEach((row) => {
      const item = state.items.find((entry) => String(entry.id) === String(row.dataset.trackId));
      row.classList.toggle('selected', Boolean(item?.selected)); row.classList.toggle('is-selected', Boolean(item?.selected));
      row.setAttribute('aria-selected', String(Boolean(item?.selected)));
      const input = row.querySelector('[data-role="item-check"]'); if (input) input.checked = Boolean(item?.selected);
      const visual = row.querySelector('.track-check'); if (visual) { visual.classList.toggle('on', Boolean(item?.selected)); visual.querySelector('span').innerHTML = item?.selected ? icon('check', 14) : ''; }
    });
    paintSummary(); if (next) startSizeAnalysis();
  }
}, { signal: abortController.signal });

document.addEventListener('keydown', (event) => {
  if (!['Enter', ' '].includes(event.key) || event.target.closest('button,input,.track-check')) return;
  const row = event.target.closest?.('[data-track-id]');
  if (!row) return;
  event.preventDefault();
  const input = row.querySelector('[data-role="item-check"]');
  if (input) {
    input.checked = !input.checked;
    input.dispatchEvent(new Event('change', { bubbles: true }));
  }
}, { signal: abortController.signal });

document.addEventListener('change', (event) => {
  if (event.target.matches('[data-role="early-choice"]')) {
    if (selectEarlyChoice(state,event.target.value)) render();
    return;
  }
  if (event.target.matches('[data-role="item-check"]')) {
    const item = state.items.find((entry) => String(entry.id) === String(event.target.closest('[data-track-id]')?.dataset.trackId));
    if (item) { item.selected = event.target.checked; paintRow(item.id); paintSummary(); if (item.selected) startSizeAnalysis(); }
  }
  if (['media-type', 'output', 'fps', 'quality'].includes(event.target.dataset.role)) {
    const role = event.target.dataset.role;
    const value = event.target.value;
    if (role === 'media-type') state.outputMode = value === 'audio' ? state.audioMode : state.videoMode;
    if (role === 'output' && MEDIA_OUTPUT_MODES.has(value)) {
      state.outputMode = value;
      if (outputModeIsAudio()) state.audioMode = value;
      else state.videoMode = value;
    }
    if (role === 'fps') state.videoFrameRate = value;
    if (role === 'quality') state.videoQuality = normalizeVideoQuality(value);
    state.selectedFormat = '';
    state.formatError = '';
    normalizeMediaAvailability();
    chooseFormat();
    persistMediaDownloadPreferences();
    render();
    restoreControlFocus(role, value);
  }
  if (event.target.matches('[data-role="playlist-format"]')) changePlaylistFormat(event.target.value, 'playlist-format');
  if (event.target.matches('[data-role="playlist-type"]')) changePlaylistFormat(event.target.value === 'audio' ? state.playlistAudio : state.playlistVideo, 'playlist-type');
}, { signal: abortController.signal });

document.addEventListener('input', (event) => {
  if (event.target.matches('[data-role="playlist-filter"]')) {
    state.playlistFilter = event.target.value;
    filterPlaylistRows();
    const list = root.querySelector('[data-role="track-scroll"]');
    if (list) list.scrollTop = 0;
    renderVisibleRows();
  }
  if (event.target.matches('[data-role="playlist-folder"]')) state.playlistFolder = event.target.value;
  if (event.target.matches('[data-role="filename"]')) {
    state.filename = String(event.target.value || '').slice(0, 180);
    state.filenameTouched = true;
  }
}, { signal: abortController.signal });

window.addEventListener('storage', () => {
  if (document.documentElement.lang !== activeLocale()) render();
}, { signal: abortController.signal });

window.addEventListener('beforeunload', () => {
  window.clearTimeout(subwindowEntryStartTimer);
  window.clearTimeout(subwindowEntryFinishTimer);
  state.sizeGeneration += 1;
  state.analysisRequestId += 1;
  state.activeAnalysisRequestId = 0;
  state.closeRequested = true;
  state.sizeQueue = [];
  state.listController?.abort();
  abortController.abort();
  unlistenFirstUsableAnalysis?.();
}, { once: true });

let unlistenFirstUsableAnalysis;
async function bindFirstUsableAnalysis() {
  const listen = window.__TAURI__?.event?.listen;
  if (typeof listen !== 'function' || isHttpPreparation) return;
  try {
    const unlisten = await listen('media-analysis-first-usable', ({ payload }) => {
      if (analysisIsCurrent(payload?.requestId, payload?.generation)
        && acceptFirstUsableAnalysis(state, payload)) render();
    });
    if (state.closeRequested) unlisten();
    else unlistenFirstUsableAnalysis = unlisten;
  } catch { /* final snapshot remains the fallback */ }
}

async function bootstrap() {
  void bindDestinationPickerState();
  await Promise.race([bindFirstUsableAnalysis(), new Promise(resolve => window.setTimeout(resolve, 500))]);
  try {
    const [languages, preference] = await Promise.all([
      invoke('get_system_ui_languages').catch(() => null),
      invoke('get_experience_settings').catch(() => null)
    ]);
    if (Array.isArray(languages) && languages.length) setSystemLocale(languages);
    if (['system', 'en', 'es'].includes(preference?.locale)) saveLocale(preference.locale);
  } catch {}
  document.documentElement.lang = activeLocale();
  applyAppearance(loadStoredAppearance(), { updateNativeIcon: false });
  await bindAppearanceSync({
    getAppearance: () => state.appearance || loadStoredAppearance(),
    onAppearance: (next) => { state.appearance = next; storeAppearanceLocally(next); applyAppearance(next, { updateNativeIcon: false }); },
    onSystemTheme: () => { applyAppearance(state.appearance || loadStoredAppearance(), { updateNativeIcon: false }); }
  });
  try { state.appearance = await invoke('get_appearance_settings'); applyAppearance(state.appearance || loadStoredAppearance(), { updateNativeIcon: false }); } catch { state.appearance = loadStoredAppearance(); }
  try {
    const session = await invoke('media_session_settings');
    state.sessionConsent = Boolean(session?.useBraveCookies);
    state.cookiesPath = String(session?.cookiesPath || '');
  } catch {}
  try {
    const settings = await invoke('desktop_settings');
    if (settings?.downloads_dir) state.destination = settings.downloads_dir;
    state.useOriginalFileNames = settings?.downloadBehavior?.useOriginalFileNames !== false;
    state.askForDownloadLocation = Boolean(settings?.downloadBehavior?.askForDownloadLocation);
    state.mediaDirectories = { audio: settings?.mediaAudioDirectory, video: settings?.mediaVideoDirectory };
  } catch {}
  render();
  markSubwindowLifecycle('dom-rendered');
  // Preparation windows are created hidden. Ask the native owner to show the
  // window before starting the shell entry so the animation cannot be spent
  // entirely behind an invisible native surface. The bounded timer is only a
  // one-shot safety net for a failed/hung show request.
  armSubwindowEntryFailSafe();
  if (!previewMode) {
    await invoke('show_preparation_window', { label: windowLabel })
      .then(() => markSubwindowLifecycle('native-show'))
      .catch(() => markSubwindowLifecycle('native-show-failed'));
  } else {
    markSubwindowLifecycle('native-show-preview');
  }
  scheduleSubwindowEntry();
  if (state.source) await analyzeSource();
}

bootstrap().catch(showError);
