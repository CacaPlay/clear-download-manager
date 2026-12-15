import { progressMarkup } from './shared.js';
import { patchProgressContent } from '../progress-live.js';
import { escapeHtml, formatBytes, formatEta, formatSpeed } from '../core/model.js';
import { dmFileAsset } from './icons.js';
import { torrentActionIcon, torrentFileGlyphType, torrentPayloadGlyphType } from './torrent-visuals.js';
import { bindTorrentResize } from './torrent-resize.js';
import { formatTorrentSwarm, torrentDetailsCopy } from './torrent-details.js';

const copy = {
  en: {
    showDetails: 'Show details', hideDetails: 'Hide details', add: 'Add torrent', engine: 'Components', jobs: 'Transfers', pause: 'Pause', resume: 'Resume', retry: 'Retry', remove: 'Remove torrent', saveSelection: 'Save selection', saving: 'Saving…', saveError: 'Could not save the selection. Make sure the torrent is stopped and try again.', saveHelp: 'Resume the torrent to verify and continue with the selected files. Existing data is kept.', folder: 'Open folder', search: 'Search torrents', state: 'Transfer state', all: 'All states', noMatches: 'No matching torrents', noJobs: 'No torrents yet', emptyHint: 'Add a .torrent file or magnet link.',
    files: 'Files', connections: 'Connections', trackers: 'Trackers', limits: 'Transfer limits', loading: 'Reading torrent details…',
    error: 'Torrent details could not be read.', pending: 'File list will appear when the engine has verified the metadata.',
    unavailable: 'No file list is available.', unsupported: 'This torrent format does not support a file list here.',
    filePriority: 'Priority', priorityName: (file) => `Priority: ${file}`, priorityValues: { low: 'Low', normal: 'Normal', high: 'High' },
    prioritySaved: 'File priority saved.', priorityError: 'Could not save the file priority.',
    trackersNone: 'No declared trackers are available.', trackersNote: 'Declared tracker origins. Current tracker health is not reported.',
    file: 'File', name: 'Name', size: 'Size', percentage: 'Progress', speed: 'Speed', eta: 'ETA', actions: 'Actions', info: 'Info', savedTo: 'Save location', statusLabel: 'Status', selected: 'Selected', yes: 'Yes', no: 'No', tracker: 'Tracker', tier: 'Tier', resizePanels: 'Resize transfers and details', resizeColumn: 'Resize column', verify: 'Verify files', verifying: 'Verifying locally…', verifyError: 'Could not verify files right now.', verification: {verified:'All pieces match. Files were not modified.', missing:'At least one file is missing or inaccessible.', mismatch:'At least one file does not match the torrent.'},
    pieces: 'Verified pieces', pieceCoverage: (full, partial, total) => `${full} full, ${partial} partial groups of ${total}`, phases: {metadata:'Fetching metadata', checking:'Checking files', no_peers:'Looking for peers', waiting:'Connected, waiting for data'},
    waiting: 'Waiting for data', connecting: 'Finding peers', checking: 'Checking files', downloaded: 'Downloaded', activity: 'Activity', ratio: 'Share ratio', noSamples: 'No speed samples yet.', noConnectedPeers: 'No peers are connected right now. A web seed may still supply data.', downloadRate: 'Download speed',
    status: { queued: 'Queued', running: 'Downloading', seeding: 'Seeding', paused: 'Paused', completed: 'Completed', cancelled: 'Cancelled', failed: 'Failed' }
  },
  es: {
    showDetails: 'Mostrar detalles', hideDetails: 'Ocultar detalles', add: 'Añadir torrent', engine: 'Complementos', jobs: 'Transferencias', pause: 'Pausar', resume: 'Reanudar', retry: 'Reintentar', remove: 'Eliminar torrent', saveSelection: 'Guardar selección', saving: 'Guardando…', saveError: 'No se pudo guardar la selección. Comprueba que el torrent esté detenido e inténtalo de nuevo.', saveHelp: 'Reanuda el torrent para verificar y continuar con los archivos elegidos. Los datos existentes se conservan.', folder: 'Abrir carpeta', search: 'Buscar torrents', state: 'Estado de la transferencia', all: 'Todos los estados', noMatches: 'No hay torrents que coincidan', noJobs: 'Todavía no hay torrents', emptyHint: 'Añade un archivo .torrent o un enlace magnet.',
    files: 'Archivos', connections: 'Conexiones', trackers: 'Rastreadores', limits: 'Límites de transferencia', loading: 'Leyendo los detalles del torrent…',
    error: 'No se pudieron leer los detalles del torrent.', pending: 'La lista de archivos aparecerá cuando el motor verifique los metadatos.',
    unavailable: 'No hay una lista de archivos disponible.', unsupported: 'Este formato de torrent no admite una lista de archivos aquí.',
    filePriority: 'Prioridad', priorityName: (file) => `Prioridad: ${file}`, priorityValues: { low: 'Baja', normal: 'Normal', high: 'Alta' },
    prioritySaved: 'Prioridad del archivo guardada.', priorityError: 'No se pudo guardar la prioridad del archivo.',
    trackersNone: 'No hay rastreadores declarados disponibles.', trackersNote: 'Orígenes de los rastreadores declarados. No se informa de su estado actual.',
    file: 'Archivo', name: 'Nombre', size: 'Tamaño', percentage: 'Progreso', speed: 'Velocidad', eta: 'Restante', actions: 'Acciones', info: 'Información', savedTo: 'Destino', statusLabel: 'Estado', selected: 'Seleccionado', yes: 'Sí', no: 'No', tracker: 'Rastreador', tier: 'Nivel', resizePanels: 'Ajustar altura de transferencias y detalles', resizeColumn: 'Ajustar ancho de columna', verify: 'Verificar archivos', verifying: 'Verificando en el disco…', verifyError: 'No se pudieron verificar los archivos ahora mismo.', verification: {verified:'Todas las piezas coinciden. No se modificaron los archivos.', missing:'Falta al menos un archivo o no es accesible.', mismatch:'Al menos un archivo no coincide con el torrent.'},
    pieces: 'Piezas verificadas', pieceCoverage: (full, partial, total) => `${full} grupos completos y ${partial} parciales de ${total}`, phases: {metadata:'Obteniendo metadatos', checking:'Verificando archivos', no_peers:'Buscando pares', waiting:'Conectado, esperando datos'},
    waiting: 'Esperando datos', connecting: 'Buscando pares', checking: 'Verificando archivos', downloaded: 'Descargado', activity: 'Actividad', ratio: 'Ratio de compartición', noSamples: 'Todavía no hay muestras de velocidad.', noConnectedPeers: 'No hay pares conectados ahora mismo. Una semilla web todavía puede aportar datos.', downloadRate: 'Velocidad de descarga',
    status: { queued: 'En cola', running: 'Descargando', seeding: 'Compartiendo', paused: 'En pausa', completed: 'Completado', cancelled: 'Cancelado', failed: 'Fallido' }
  }
};
const labelsFor = (locale) => copy[String(locale).toLowerCase().startsWith('en') ? 'en' : 'es'];
const tabs = ['files', 'connections', 'trackers', 'info', 'activity'];
const transferAction = { running: 'pause', paused: 'resume', failed: 'retry' };
const actionIcon = { pause: 'pause', resume: 'play', retry: 'retry' };
const esc = escapeHtml;
const message = (text) => `<p class="dm-torrent-message">${esc(text)}</p>`;
const viewStatus = (job) => job.status === 'running' && job.stage === 'Compartiendo' ? 'seeding' : job.status;
const displayStatus = (job) => {
  const state = viewStatus(job);
  if (state !== 'running') return state;
  if (job.stage === 'Validando') return 'checking';
  if (job.stage === 'Obteniendo metadatos') return 'metadata';
  if (job.stage === 'Buscando pares') return 'no_peers';
  if (job.stage === 'Pares conectados') return 'waiting_with_peers';
  if (job.speedBps > 0) return state;
  if (['Analizando', 'Conectando'].includes(job.stage)) return 'connecting';
  return 'waiting';
};
const statusOf = (job, labels, telemetry) => {
  const phase = viewStatus(job) === 'running' && telemetry?.phase;
  if (phase && Object.hasOwn(labels.phases, phase)) return labels.phases[phase];
  const fallback = displayStatus(job);
  if (fallback === 'waiting_with_peers') return labels.phases.waiting;
  return labels.phases[fallback] || labels[fallback] || labels.status[viewStatus(job)] || '—';
};
const sizeOf = (value) => Number.isSafeInteger(value) && value >= 0 ? formatBytes(value) : '—';

export function torrentWorkspaceJobs(jobs) {
  return jobs.filter((job) => job.kind === 'torrent').sort((a, b) => (b.addedOrder ?? b.id) - (a.addedOrder ?? a.id));
}

function metrics(fields) {
  return `<dl class="dm-torrent-metrics">${fields.map(([label, value]) =>
    `<div><dt>${esc(label)}</dt><dd data-i18n-skip>${esc(value)}</dd></div>`).join('')}</dl>`;
}

function activityMarkup(samples, labels, locale) {
  if (!samples.length) return message(labels.noSamples);
  const last = samples.at(-1);
  const max = Math.max(1, ...samples.flatMap(({down, up}) => [down ?? 0, up ?? 0]));
  const start = last.time - 300000;
  const line = key => {
    const segments = [];
    let inSegment = false;
    for (const sample of samples) {
      if (sample[key] == null) { inSegment = false; continue; }
      const x = 3 + (sample.time - start) * 394 / 300000;
      const y = 77 - sample[key] * 74 / max;
      segments.push(`${inSegment ? 'L' : 'M'}${x.toFixed(2)} ${y.toFixed(2)}`);
      inSegment = true;
    }
    const newest = last[key];
    const dot = newest == null ? '' : `<circle class="is-${key}" cx="397" cy="${(77 - newest * 74 / max).toFixed(2)}" r="2"/>`;
    return `<path class="is-${key}" d="${segments.join(' ')}"/>${dot}`;
  };
  const rates = formatTorrentSwarm({status:'running',swarm:{uploadBytesPerSecond:last.up}}, locale);
  const downRate = last.down === 0 ? '0 B/s' : last.down == null ? '—' : formatSpeed(last.down);
  return metrics([[labels.downloadRate, downRate], [torrentDetailsCopy(locale).uploadRate, rates.uploadRate]])
    + `<svg class="dm-torrent-activity" viewBox="0 0 400 80" preserveAspectRatio="none" aria-hidden="true"><path class="axis" d="M3 3H397M3 40H397M3 77H397"/>${line('down')}${line('up')}</svg>`;
}

function table(headers, rows) {
  return `<table><thead><tr>${headers.map((value) => `<th scope="col">${esc(value)}</th>`).join('')}</tr></thead><tbody>${rows.map((row) => `<tr>${row.map((value) => `<td data-i18n-skip>${esc(value)}</td>`).join('')}</tr>`).join('')}</tbody></table>`;
}

export function torrentPieceMarkup(map, locale) {
  if (typeof map !== 'string' || !/^[012]{1,96}$/.test(map)) return '';
  const labels = labelsFor(locale);
  const full = [...map].filter(cell => cell === '2').length;
  const partial = [...map].filter(cell => cell === '1').length;
  const note = labels.pieceCoverage(full, partial, map.length);
  return `<figure class="dm-torrent-pieces"><figcaption>${labels.pieces}</figcaption><div class="dm-torrent-piece-track" role="img" aria-label="${esc(note)}" title="${esc(note)}">${[...map].map(cell => `<i class="piece-${cell}"></i>`).join('')}</div></figure>`;
}

export function torrentPanelMarkup(tab, details, locale) {
  const labels = labelsFor(locale);
  if (tab === 'connections') {
    const copy = torrentDetailsCopy(locale);
    return metrics(Object.entries(formatTorrentSwarm(details, locale)).map(([key, value]) => [copy[key], value]))
      + message(details.status === 'running' && details.swarm?.connections === 0 ? labels.noConnectedPeers : copy.help);
  }
  if (tab === 'trackers') {
    if (details.trackerStatus !== 'available' || !details.trackers?.length) return message(labels.trackersNone);
    return message(labels.trackersNote) + table([labels.tracker, labels.tier], details.trackers.map((item) => [item.endpoint, item.tier]));
  }
  if (details.filesStatus !== 'available' || !details.files?.length) return message(labels[details.filesStatus] || labels.unavailable);
  const editable = /^[a-f0-9]{64}$/.test(details.selectionFingerprint || '');
  const priorityFingerprint = /^[a-f0-9]{64}$/.test(details.priorityFingerprint || '') ? details.priorityFingerprint : '';
  const hasPriorities = details.files.some(item => Object.hasOwn(labels.priorityValues, item.priority));
  const headers = `<thead><tr>${[labels.file, labels.size, labels.selected, ...(hasPriorities ? [labels.filePriority] : [])].map(label => `<th scope="col">${label}</th>`).join('')}</tr></thead>`;
  const rows = details.files.map((item) => {
    const path = esc(item.path);
    const size = esc(sizeOf(item.bytes));
    const selection = editable
      ? `<input type="checkbox" name="torrent-file" value="${esc(item.index)}" aria-label="${path}" data-i18n-skip ${item.selected ? 'checked' : ''}>`
      : typeof item.selected === 'boolean' ? (item.selected ? labels.yes : labels.no) : '—';
    const known = Object.hasOwn(labels.priorityValues, item.priority);
    const priority = known && priorityFingerprint
      ? `<select data-dm-torrent-file-priority="${esc(item.index)}" data-fingerprint="${priorityFingerprint}" data-saved="${item.priority}" aria-label="${esc(labels.priorityName(item.path))}">${Object.entries(labels.priorityValues).map(([value,label]) => `<option value="${value}"${value === item.priority ? ' selected' : ''}>${label}</option>`).join('')}</select>`
      : known ? labels.priorityValues[item.priority] : '—';
    return `<tr><td><span class="dm-torrent-file-name">${dmFileAsset(torrentFileGlyphType(item.path), 'is-torrent-detail-file')}<span tabindex="0" data-i18n-skip title="${path}">${path}</span></span></td><td data-i18n-skip>${size}</td><td>${selection}</td>${hasPriorities ? `<td class="dm-torrent-file-priority">${priority}</td>` : ''}</tr>`;
  }).join('');
  const files = `<table class="dm-torrent-file-table${hasPriorities ? ' has-file-priorities' : ''}">${headers}<tbody>${rows}</tbody></table>`;
  if (editable) {
    return `<form class="dm-torrent-change-files" data-fingerprint="${details.selectionFingerprint}">
      ${files}
      <div class="dm-torrent-file-tools">${message(labels.saveHelp)}<button type="submit" class="dm-primary-button" disabled>${labels.saveSelection}</button></div>
    </form>`;
  }
  return files + (details.verificationAvailable ? `<div class="dm-torrent-file-tools"><button type="button" data-dm-torrent-verify>${torrentActionIcon('shield')} ${labels.verify}</button><p role="status" data-dm-torrent-verify-result></p></div>` : '');

}

export function torrentWorkspaceMarkup(locale) {
  const labels = labelsFor(locale);
  const columns = ['name', 'statusLabel', 'size', 'percentage', 'speed', 'eta', 'actions'];
  return `<section class="dm-torrent-workspace"><h1 class="dm-visually-hidden">Torrents</h1>
    <section class="dm-torrent-jobs" id="dm-torrent-transfers" aria-label="${labels.jobs}">
      <div class="dm-torrent-filters"><label class="dm-torrent-search">${torrentActionIcon('search')}<input type="search" data-dm-torrent-search aria-label="${labels.search}" placeholder="${labels.search}" maxlength="120"></label>
      <select data-dm-torrent-filter aria-label="${labels.state}"><option value="all">${labels.all}</option>${Object.entries(labels.status).map(([status, name]) => `<option value="${status}">${name}</option>`).join('')}</select>
      <div class="dm-torrent-toolbar" role="group" aria-label="${labels.actions}">
        <button type="button" data-dm-torrent-toolbar="resume" aria-label="${labels.resume}" title="${labels.resume}" disabled>${torrentActionIcon('play')}</button>
        <button type="button" data-dm-torrent-toolbar="pause" aria-label="${labels.pause}" title="${labels.pause}" disabled>${torrentActionIcon('pause')}</button>
      </div><span data-dm-torrent-count title="${labels.jobs}"></span><button type="button" aria-expanded="false" aria-controls="dm-torrent-inspector" data-dm-torrent-toggle-details disabled>${labels.showDetails}</button><button type="button" class="dm-primary-button" data-dm-add-torrent>${torrentActionIcon('plus')} ${labels.add}</button></div>
      <div class="dm-torrent-queue-scroll"><table class="dm-torrent-queue" aria-label="${labels.jobs}">
        <colgroup>${columns.map(column => `<col data-col="${column}">`).join('')}</colgroup>
        <thead><tr>${columns.map((column, i) => `<th scope="col" data-col="${column}"><span>${labels[column]}</span>${i < columns.length - 2 ? `<span class="dm-torrent-column-grip" role="separator" tabindex="0" aria-orientation="vertical" aria-label="${labels.resizeColumn}: ${labels[column]}" data-dm-torrent-column-resize></span>` : ''}</th>`).join('')}</tr></thead>
        <tbody data-dm-torrent-jobs></tbody></table></div>
      <div data-dm-torrent-empty><strong data-dm-torrent-empty-title>${labels.noJobs}</strong><p>${labels.emptyHint}</p></div>
    </section>
    <div class="dm-torrent-split-grip" role="separator" tabindex="0" aria-orientation="horizontal" aria-controls="dm-torrent-transfers" aria-label="${labels.resizePanels}" data-dm-torrent-split hidden></div>
    <section class="dm-torrent-inspector" id="dm-torrent-inspector" data-dm-torrent-inspector hidden>
      <header><h2 data-dm-torrent-title data-i18n-skip></h2><details class="dm-torrent-action-menu"><summary aria-label="${labels.actions}" title="${labels.actions}">⋯</summary><div class="dm-torrent-inspector-actions"><button type="button" data-dm-torrent-folder hidden>${torrentActionIcon('folder')}${labels.folder}</button><button type="button" data-dm-torrent-open-limits>${labels.limits}</button><button type="button" data-dm-delete-job aria-label="${labels.remove}" title="${labels.remove}">${torrentActionIcon('trash')} ${labels.remove}</button></div></details></header>
      <div class="dm-torrent-tabs" role="tablist" aria-label="Torrents">${tabs.map((tab) => `<button id="dm-torrent-tab-${tab}" type="button" role="tab" aria-selected="false" tabindex="-1" aria-controls="dm-torrent-panel" data-dm-torrent-tab="${tab}">${labels[tab]}</button>`).join('')}</div>
      <div class="dm-torrent-panel" id="dm-torrent-panel" role="tabpanel" tabindex="0"></div>
    </section>
  </section>`;
}

export function updateTorrentWorkspace(root, jobs, state) {
  const workspace = root.querySelector('.dm-torrent-workspace');
  if (!workspace?.updateTorrentJobs) return;
  workspace.updateTorrentJobs(jobs, state);
}

export function bindTorrentWorkspace(root, context, state, openLimits, setStatus) {
  const workspace = root.querySelector('.dm-torrent-workspace');
  if (!workspace) return;
  const { locale } = state;
  const labels = labelsFor(locale);
  const list = workspace.querySelector('[data-dm-torrent-jobs]');
  const empty = workspace.querySelector('[data-dm-torrent-empty]');
  const count = workspace.querySelector('[data-dm-torrent-count]');
  const search = workspace.querySelector('[data-dm-torrent-search]');
  const filter = workspace.querySelector('[data-dm-torrent-filter]');
  const folder = workspace.querySelector('[data-dm-torrent-folder]');
  const remove = workspace.querySelector('[data-dm-delete-job]');
  search.value = state.torrentWorkspaceSearch || '';
  filter.value = Object.hasOwn(labels.status, state.torrentWorkspaceFilter) ? state.torrentWorkspaceFilter : 'all';
  const inspector = workspace.querySelector('[data-dm-torrent-inspector]');
  const detailsToggle = workspace.querySelector('[data-dm-torrent-toggle-details]');
  const split = workspace.querySelector('[data-dm-torrent-split]');
  const syncResize = bindTorrentResize(workspace, state);
  const title = workspace.querySelector('[data-dm-torrent-title]');
  const panel = workspace.querySelector('.dm-torrent-panel');
  const tabButtons = [...workspace.querySelectorAll('[data-dm-torrent-tab]')];
  const limitButton = workspace.querySelector('[data-dm-torrent-open-limits]');
  const nodes = new Map();
  const payloadGlyphs = state.torrentPayloadGlyphs ??= new Map();
  const glyphProbeAfter = state.torrentGlyphProbeAfter ??= new Map();
  const activitySamples = state.torrentActivitySamples ??= new Map();
  let glyphTimer;
  let glyphInFlight = false;
  const now = () => performance.now();
  function cachePayloadGlyph(id, job, details) {
    if (details?.filesStatus !== 'available' || !details.files?.length) return false;
    const type = torrentPayloadGlyphType(job, details.files);
    payloadGlyphs.set(id, type);
    paintJobGlyph(nodes.get(id), type);
    return true;
  }
  function scheduleGlyphLookup() {
    if (glyphTimer || glyphInFlight || !workspace.isConnected || document.visibilityState === 'hidden') return;
    const due = () => visible.find(job => !payloadGlyphs.has(job.id) && torrentPayloadGlyphType(job) === 'generic'
      && (glyphProbeAfter.get(job.id) ?? 0) <= now()
      && !(job.id === currentId && ['files', 'trackers'].includes(currentTab)));
    if (!due()) return;
    glyphTimer = setTimeout(async () => {
      glyphTimer = null;
      if (!workspace.isConnected || document.visibilityState === 'hidden') return;
      const job = due();
      if (!job) return;
      glyphInFlight = true;
      try {
        const details = await context.invoke('torrent_manifest_details', { id: job.id });
        if (workspace.isConnected && nodes.has(job.id) && !cachePayloadGlyph(job.id, job, details)) {
          glyphProbeAfter.set(job.id, details?.filesStatus === 'pending' && job.status === 'running' ? now() + 12000 : Infinity);
        }
      } catch {
        glyphProbeAfter.set(job.id, now() + 30000);
      } finally {
        glyphInFlight = false;
        scheduleGlyphLookup();
      }
    }, 100);
  }
  function paintJobGlyph(node, type) {
    const slot = node?.querySelector('.dm-torrent-payload-icon');
    if (!slot || slot.dataset.kind === type) return;
    slot.dataset.kind = type;
    slot.innerHTML = dmFileAsset(type, 'is-torrent-payload');
  }
  const progressMarkupByCell = new WeakMap();
  const progressSource = document.createElement('div');
  progressSource.className = 'dm-torrent-progress';
  const pending = state.torrentWorkspacePendingStatus ??= new Set();
  let visible = [];
  let currentId;
  let currentJob;
  let currentStatus;
  let currentTab;
  let generation = 0;
  let timer;
  let latestMarkup;
  let detailsInFlight = false;
  let refreshRequested = false;

  const paint = (markup) => {
    if (markup === latestMarkup) return;
    latestMarkup = markup;
    panel.innerHTML = markup;
  };

  async function refresh() {
    clearTimeout(timer);
    if (!workspace.isConnected || !currentId || inspector.hidden) return;
    if (detailsInFlight) { refreshRequested = true; return; }
    const request = generation;
    const tab = currentTab;
    const id = currentId;
    detailsInFlight = true;
    const live = ['connections', 'info', 'activity'].includes(tab);
    let poll = live || document.visibilityState === 'hidden';
    try {
      if (document.visibilityState !== 'hidden') {
        const details = await context.invoke(live ? 'torrent_transfer_details' : 'torrent_manifest_details', { id });
        if (workspace.isConnected && request === generation) {
          cachePayloadGlyph(id, currentJob, details);
          if (live && details.status === 'running') {
            const samples = activitySamples.get(id) || [];
            const time = now();
            if (!samples.length || time - samples.at(-1).time >= 1900) {
              const down = currentJob.speedBps ?? null;
              const up = details.swarm?.uploadBytesPerSecond ?? null;
              if (down != null || up != null) {
                samples.push({time, down, up});
                while (samples.length > 150 || samples[0]?.time < time - 300000) samples.shift();
                activitySamples.set(id, samples);
              }
            }
          }
          if (tab === 'info') {
            const swarm = formatTorrentSwarm(details, locale);
            const uploaded = details.swarm?.uploadedBytes;
            const downloaded = currentJob.downloadedBytes;
            const ratio = downloaded > 0 && Number.isSafeInteger(uploaded) && uploaded >= 0
              ? new Intl.NumberFormat(locale, {maximumFractionDigits: 2}).format(uploaded / downloaded) : '—';
            paint(metrics([[labels.statusLabel, statusOf(currentJob, labels, details.swarm)],
              [labels.downloaded, sizeOf(downloaded)], [labels.size, sizeOf(currentJob.finalSize ?? currentJob.totalBytes)],
              [labels.eta, currentJob.speedBps > 0 ? formatEta(currentJob.etaSeconds) : '—'],
              [torrentDetailsCopy(locale).uploaded, swarm.uploaded], [labels.ratio, ratio],
              [torrentDetailsCopy(locale).seeders, swarm.seeders], [labels.savedTo, currentJob.destination || '—']]) + torrentPieceMarkup(details.swarm?.pieceMap, locale));
          } else if (tab === 'activity') paint(activityMarkup(activitySamples.get(id) || [], labels, locale));
          else paint(torrentPanelMarkup(tab, details, locale));
        }
        poll ||= details?.filesStatus === 'pending';
      }
    } catch {
      if (workspace.isConnected && request === generation) paint(`<p role="status" class="dm-torrent-message">${labels.error}</p>`);
    } finally {
      detailsInFlight = false;
      if (!workspace.isConnected || !currentId || inspector.hidden) return;
      if (refreshRequested) { refreshRequested = false; void refresh(); }
      else if (poll && request === generation && currentStatus === 'running') timer = setTimeout(refresh, live ? 2200 : 5000);
    }
  }

  function select(job, tab = state.torrentWorkspaceTab) {
    const oldId = currentId;
    const oldTab = currentTab;
    const oldStatus = currentStatus;
    currentId = job?.id;
    currentJob = job;
    currentStatus = job?.status;
    currentTab = tabs.includes(tab) ? tab : 'files';
    state.torrentWorkspaceId = currentId;
    state.torrentWorkspaceTab = currentTab;
    const hideDetails = !job || state.torrentDetailsOpen !== true;
    detailsToggle.disabled = !job;
    detailsToggle.setAttribute('aria-expanded', String(!hideDetails));
    detailsToggle.textContent = hideDetails ? labels.showDetails : labels.hideDetails;
    if (inspector.hidden !== hideDetails) {
      inspector.hidden = split.hidden = hideDetails;
      syncResize();
      if (hideDetails) {
        closeActions();
        generation += 1;
        clearTimeout(timer);
      }
    }
    folder.hidden = !job?.destination;
    remove.dataset.dmDeleteJob = job?.id ?? '';
    for (const [id, node] of nodes) {
      const selected = String(id === currentId);
      if (node.dataset.selected !== selected) {
        node.dataset.selected = selected;
        node.querySelector('[data-dm-workspace-torrent]').setAttribute('aria-pressed', selected);
      }
    }
    updateToolbar();
    if (hideDetails) { generation += 1; clearTimeout(timer); return; }
    if (title.textContent !== job.title) title.textContent = job.title;
    for (const control of tabButtons) {
      const selected = currentTab === control.dataset.dmTorrentTab;
      control.setAttribute('aria-selected', String(selected));
      control.tabIndex = selected ? 0 : -1;
    }
    panel.setAttribute('aria-labelledby', `dm-torrent-tab-${currentTab}`);
    if (oldId !== currentId || oldStatus !== currentStatus) {
      if (glyphProbeAfter.get(currentId) === Infinity) glyphProbeAfter.delete(currentId);
    }
    if (oldId !== currentId || oldTab !== currentTab || oldStatus !== currentStatus) {
      generation += 1;
      if (oldId !== currentId || oldTab !== currentTab) { panel.scrollTop = 0; paint(message(labels.loading)); }
      void refresh();
    }
  }

  workspace.updateTorrentJobs = (jobs) => {
    const torrents = torrentWorkspaceJobs(jobs);
    const query = search.value.trim().toLocaleLowerCase(locale);
    const statusFilter = filter.value;
    visible = torrents.filter(job => (statusFilter === 'all' || viewStatus(job) === statusFilter)
      && (!query || job.title.toLocaleLowerCase(locale).includes(query)));
    const keep = new Set(visible.map((job) => job.id));
    const existing = new Set(torrents.map((job) => job.id));
    for (const cache of [payloadGlyphs, glyphProbeAfter, activitySamples]) {
      for (const id of cache.keys()) if (!existing.has(id)) cache.delete(id);
    }
    const displayedRows = String(Math.min(visible.length, 20));
    if (workspace.style.getPropertyValue('--dm-torrent-visible-rows') !== displayedRows) {
      workspace.style.setProperty('--dm-torrent-visible-rows', displayedRows);
      requestAnimationFrame(() => { if (workspace.isConnected) syncResize(); });
    }
    const active = document.activeElement;
    const restoreFocus = list.contains(active) ? active : null;
    for (const [id, node] of nodes) if (!keep.has(id)) { node.remove(); nodes.delete(id); }
    let next = list.firstElementChild;
    for (const job of visible) {
      let node = nodes.get(job.id);
      if (!node) {
        node = document.createElement('tr');
        node.innerHTML = `<td><button type="button" data-dm-workspace-torrent="${esc(job.id)}">
          <span class="dm-torrent-payload-icon" aria-hidden="true"></span><strong data-i18n-skip></strong></button></td>
          <td data-dm-torrent-state><span class="dm-torrent-row-state"><i aria-hidden="true"></i><span></span></span></td>
          <td class="dm-torrent-queue-size">—</td><td><div class="dm-torrent-progress"></div></td>
          <td class="dm-torrent-queue-speed"></td><td class="dm-torrent-queue-eta"></td>
          <td class="dm-torrent-queue-actions"><button type="button" class="dm-torrent-row-action" data-dm-torrent-status="${esc(job.id)}" hidden></button>
          <button type="button" class="dm-torrent-row-action" data-dm-torrent-row-folder="${esc(job.id)}" hidden>${torrentActionIcon('folder')}</button></td>`;
        nodes.set(job.id, node);
      }
      if (node !== next) list.insertBefore(node, next);
      next = node.nextElementSibling;
      const [entry, statusCell, size, progress, speed, eta, controls] = node.children;
      const summary = entry.firstElementChild;
      const name = summary.lastElementChild;
      const status = statusCell.firstElementChild;
      paintJobGlyph(node, payloadGlyphs.get(job.id) || torrentPayloadGlyphType(job));
      const [control, rowFolder] = controls.children;
      const action = transferAction[job.status];
      if ((!action && document.activeElement === control) || ((job.status !== 'completed' || !job.destination) && document.activeElement === rowFolder)) summary.focus({ preventScroll: true });
      control.hidden = !action;
      rowFolder.hidden = job.status !== 'completed' || !job.destination;
      rowFolder.setAttribute('aria-label', `${labels.folder}: ${job.title}`);
      rowFolder.title = labels.folder;
      if (action) {
        if (control.dataset.action !== action) {
          control.dataset.action = action;
          control.innerHTML = torrentActionIcon(actionIcon[action]);
        }
        const label = `${labels[action]}: ${job.title}`;
        if (control.getAttribute('aria-label') !== label) control.setAttribute('aria-label', label);
        if (control.title !== labels[action]) control.title = labels[action];
        control.setAttribute('aria-disabled', String(pending.has(job.id)));
      }
      const stateName = viewStatus(job);
      const display = displayStatus(job);
      if (node.dataset.state !== stateName) node.dataset.state = stateName;
      if (status.dataset.phase !== display) status.dataset.phase = display;
      const completed = stateName === 'completed' || stateName === 'seeding';
      const progressCell = progress.firstElementChild;
      const markup = progressMarkup(completed ? { ...job, status: 'completed', progress: 100, progressEstimated: false, totalBytesEstimated: false } : job, true, locale);
      if (progressMarkupByCell.get(progressCell) !== markup) {
        progressSource.innerHTML = markup;
        patchProgressContent(progressCell, progressSource, String(job.id));
        progressMarkupByCell.set(progressCell, markup);
      }
      const fields = [[name, job.title], [status.lastElementChild, statusOf(job, labels)],
        [size, sizeOf(job.finalSize ?? job.totalBytes)],
        [speed, stateName === 'running' ? formatSpeed(job.speedBps) : '—'],
        [eta, stateName === 'running' && job.speedBps > 0 ? formatEta(job.etaSeconds) : '—']];
      for (const [element, value] of fields) if (element.textContent !== value) element.textContent = value;
      name.title = job.title;
    }
    const total = visible.length === torrents.length ? String(torrents.length) : `${visible.length} / ${torrents.length}`;
    const emptyTitle = empty.querySelector('[data-dm-torrent-empty-title]');
    const emptyCopy = torrents.length || query || statusFilter !== 'all' ? labels.noMatches : labels.noJobs;
    if (emptyTitle.textContent !== emptyCopy) emptyTitle.textContent = emptyCopy;
    empty.querySelector('p').hidden = emptyCopy !== labels.noJobs;
    if (count.textContent !== total) count.textContent = total;
    list.hidden = !visible.length;
    empty.hidden = Boolean(visible.length);
    select(visible.find((job) => job.id === state.torrentWorkspaceId) || visible[0]);
    scheduleGlyphLookup();
    if (restoreFocus && !list.contains(document.activeElement)) {
      (restoreFocus.isConnected && !restoreFocus.hidden ? restoreFocus : nodes.get(currentId)?.querySelector('[data-dm-workspace-torrent]') || root.querySelector('.dm-torrent-filters [data-dm-add-torrent]'))?.focus({ preventScroll: true });
    }
  };
  const toolbarButtons = [...workspace.querySelectorAll('[data-dm-torrent-toolbar]')];
  function updateToolbar() {
    const action = transferAction[currentStatus];
    for (const button of toolbarButtons) {
      const requested = button.dataset.dmTorrentToolbar;
      button.disabled = !currentId || pending.has(currentId) || (action !== requested && !(requested === 'resume' && action === 'retry'));
    }
  }
  async function changeStatus(id) {
    const status = visible.find((job) => job.id === id)?.status;
    if (pending.has(id) || !transferAction[status]) return;
    pending.add(id);
    const selector = `[data-dm-torrent-status="${id}"]`;
    list.querySelector(selector)?.setAttribute('aria-disabled', 'true');
    updateToolbar();
    try {
      await setStatus(id, status === 'running' ? 'paused' : 'running');
    } catch (error) {
      context.onToast?.(String(error), 'error');
    } finally {
      pending.delete(id);
      root.ownerDocument.querySelector(selector)?.setAttribute('aria-disabled', 'false');
      updateToolbar();
    }
  }
  async function revealJob(id) {
    const path = visible.find((job) => job.id === id)?.destination;
    if (!path) return;
    try { await context.invoke('reveal_local_file', { path }); }
    catch (error) { context.onToast?.(String(error), 'error'); }
  }
  for (const button of toolbarButtons) button.addEventListener('click', () => void changeStatus(currentId));
  list.addEventListener('click', (event) => {
    const control = event.target.closest('[data-dm-torrent-status]');
    if (control) { void changeStatus(Number(control.dataset.dmTorrentStatus)); return; }
    const completed = event.target.closest('[data-dm-torrent-row-folder]');
    if (completed) { void revealJob(Number(completed.dataset.dmTorrentRowFolder)); return; }
    const button = event.target.closest('tr')?.querySelector('[data-dm-workspace-torrent]');
    if (button) select(visible.find((job) => job.id === Number(button.dataset.dmWorkspaceTorrent)));
  });
  const actionsMenu = inspector.querySelector('.dm-torrent-action-menu');
  const actionsToggle = actionsMenu.querySelector('summary');
  const doc = workspace.ownerDocument;
  const onOutside = event => {
    if (!event.composedPath().includes(actionsMenu)) closeActions();
  };
  const onEscape = event => {
    if (!workspace.isConnected) { closeActions(); return; }
    if (event.key !== 'Escape') return;
    event.stopPropagation();
    closeActions(true);
  };
  function closeActions(restoreFocus = false) {
    actionsMenu.open = false;
    doc.removeEventListener('pointerdown', onOutside, true);
    doc.removeEventListener('keydown', onEscape, true);
    if (restoreFocus && actionsToggle.isConnected) actionsToggle.focus({ preventScroll: true });
  }
  function openActions() {
    actionsMenu.open = true;
    doc.addEventListener('pointerdown', onOutside, true);
    doc.addEventListener('keydown', onEscape, true);
  }
  detailsToggle.addEventListener('click', () => {
    state.torrentDetailsOpen = inspector.hidden;
    select(currentJob);
    if (!inspector.hidden) void refresh();
  });
  actionsToggle.addEventListener('click', (event) => {
    event.preventDefault();
    event.stopPropagation();
    if (actionsMenu.open) closeActions();
    else openActions();
  });
  actionsToggle.addEventListener('keydown', (event) => {
    if (!['Enter', ' '].includes(event.key)) return;
    event.preventDefault();
    actionsToggle.click();
  });
  list.addEventListener('contextmenu', event => {
    const button = event.target.closest('tr')?.querySelector('[data-dm-workspace-torrent]');
    if (!button) return;
    const job = visible.find(item => item.id === Number(button.dataset.dmWorkspaceTorrent));
    if (!job) return;
    event.preventDefault();
    state.torrentDetailsOpen = true;
    select(job);
    void refresh();
    openActions();
    actionsToggle.focus({ preventScroll: true });
  });
  actionsMenu.addEventListener('click', event => {
    if (event.target.closest('button')) closeActions(true);
  });
  for (const [i, control] of tabButtons.entries()) {
    control.addEventListener('click', () => select(visible.find((job) => job.id === currentId), control.dataset.dmTorrentTab));
    control.addEventListener('keydown', (event) => {
      const next = { ArrowLeft: (i - 1 + tabs.length) % tabs.length, ArrowRight: (i + 1) % tabs.length, Home: 0, End: tabs.length - 1 }[event.key];
      if (next == null) return;
      event.preventDefault();
      tabButtons[next].focus();
      tabButtons[next].click();
    });
  }
  function reflectFileChanges(form) {
    const boxes = [...form.querySelectorAll('input[name="torrent-file"]')];
    form.querySelector('[type=submit]').disabled = form.dataset.saving === '1'
      || !boxes.some(box => box.checked) || boxes.every(box => box.checked === box.defaultChecked);
  }
  panel.addEventListener('change', async event => {
    const control = event.target.closest('[data-dm-torrent-file-priority]');
    if (control && currentId && !control.disabled) {
      const index = Number(control.dataset.dmTorrentFilePriority);
      const priority = control.value;
      if (!Number.isSafeInteger(index) || index < 1 || !Object.hasOwn(labels.priorityValues, priority)) return;
      control.disabled = true;
      const request = generation;
      try {
        await context.invoke('set_torrent_file_priority', { id: currentId, fingerprint: control.dataset.fingerprint, index, priority });
        if (request === generation && control.isConnected) {
          control.dataset.saved = priority;
          context.onToast?.(labels.prioritySaved, 'success');
        }
      } catch {
        if (request === generation && control.isConnected) {
          control.value = control.dataset.saved;
          context.onToast?.(labels.priorityError, 'error');
        }
      } finally {
        if (control.isConnected) {
          control.disabled = false;
          if (request === generation) control.focus({ preventScroll: true });
        }
      }
      return;
    }
    const form = event.target.closest('.dm-torrent-change-files');
    if (form) reflectFileChanges(form);
  });
  panel.addEventListener('click', async event => {
    const button = event.target.closest('[data-dm-torrent-verify]');
    if (!button || !currentId || button.getAttribute('aria-disabled') === 'true') return;
    const result = panel.querySelector('[data-dm-torrent-verify-result]');
    button.setAttribute('aria-disabled', 'true');
    result.textContent = labels.verifying;
    try {
      const state = await context.invoke('verify_torrent_payload', { id: currentId });
      if (result.isConnected) result.textContent = labels.verification[state] || labels.verifyError;
    } catch {
      if (result.isConnected) result.textContent = labels.verifyError;
    } finally {
      if (button.isConnected) button.setAttribute('aria-disabled', 'false');
    }
  });
  panel.addEventListener('submit', async event => {
    const form = event.target.closest('.dm-torrent-change-files');
    if (!form) return;
    event.preventDefault();
    const button = form.querySelector('[type=submit]');
    if (button.disabled || form.dataset.saving === '1' || !currentId) return;
    const indexes = [...new FormData(form).getAll('torrent-file')].map(Number);
    const id = currentId;
    const request = generation;
    form.dataset.saving = '1';
    button.disabled = true;
    button.textContent = labels.saving;
    form.querySelectorAll('input').forEach(input => { input.disabled = true; });
    try {
      await context.invoke('set_torrent_file_selection', { id, selection: { fingerprint: form.dataset.fingerprint, indexes } });
      if (!workspace.isConnected || request !== generation) return;
      await refresh();
      panel.focus({ preventScroll: true });
    } catch {
      context.onToast?.(labels.saveError, 'error');
    } finally {
      if (form.isConnected) {
        delete form.dataset.saving;
        form.querySelectorAll('input').forEach(input => { input.disabled = false; });
        button.textContent = labels.saveSelection;
        reflectFileChanges(form);
      }
    }
  });

  function filterQueue() {
    state.torrentWorkspaceSearch = search.value;
    state.torrentWorkspaceFilter = filter.value;
    workspace.updateTorrentJobs(state.liveJobs || []);
  }
  search.addEventListener('input', filterQueue);
  filter.addEventListener('change', filterQueue);
  folder.addEventListener('click', () => void revealJob(currentId));
  limitButton.addEventListener('click', () => { if (currentId) openLimits(currentId); });
  workspace.updateTorrentJobs(state.liveJobs || []);
}
