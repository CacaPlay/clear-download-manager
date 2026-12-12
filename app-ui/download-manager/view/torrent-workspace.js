import { escapeHtml, formatBytes, formatSpeed } from '../core/model.js';
import { dmIcon } from './icons.js';
import { formatTorrentSwarm, torrentDetailsCopy } from './torrent-details.js';

const copy = {
  en: {
    navigation: 'Open navigation', add: 'Add torrent', engine: 'Components', jobs: 'Transfers', noJobs: 'No torrents yet',
    files: 'Files', connections: 'Connections', trackers: 'Trackers', limits: 'Transfer limits', loading: 'Reading torrent details…',
    error: 'Torrent details could not be read.', pending: 'File list will appear when the engine has verified the metadata.',
    unavailable: 'No file list is available.', unsupported: 'This torrent format does not support a file list here.',
    trackersNone: 'No declared trackers are available.', trackersNote: 'Declared tracker origins. Current tracker health is not reported.',
    file: 'File', size: 'Size', selected: 'Selected', yes: 'Yes', no: 'No', tracker: 'Tracker', tier: 'Tier',
    status: { queued: 'Queued', running: 'Downloading', paused: 'Paused', completed: 'Completed', cancelled: 'Cancelled', failed: 'Failed' }
  },
  es: {
    navigation: 'Abrir navegación', add: 'Añadir torrent', engine: 'Complementos', jobs: 'Transferencias', noJobs: 'Todavía no hay torrents',
    files: 'Archivos', connections: 'Conexiones', trackers: 'Rastreadores', limits: 'Límites de transferencia', loading: 'Leyendo los detalles del torrent…',
    error: 'No se pudieron leer los detalles del torrent.', pending: 'La lista de archivos aparecerá cuando el motor verifique los metadatos.',
    unavailable: 'No hay una lista de archivos disponible.', unsupported: 'Este formato de torrent no admite una lista de archivos aquí.',
    trackersNone: 'No hay rastreadores declarados disponibles.', trackersNote: 'Orígenes de los rastreadores declarados. No se informa de su estado actual.',
    file: 'Archivo', size: 'Tamaño', selected: 'Seleccionado', yes: 'Sí', no: 'No', tracker: 'Rastreador', tier: 'Nivel',
    status: { queued: 'En cola', running: 'Descargando', paused: 'En pausa', completed: 'Completado', cancelled: 'Cancelado', failed: 'Fallido' }
  }
};
const labelsFor = (locale) => copy[String(locale).toLowerCase().startsWith('en') ? 'en' : 'es'];
const tabs = ['files', 'connections', 'trackers'];
const esc = escapeHtml;
const message = (text) => `<p class="dm-torrent-message">${esc(text)}</p>`;
const statusOf = (job, labels) => labels.status[job.status] || '—';
const sizeOf = (value) => Number.isSafeInteger(value) && value >= 0 ? formatBytes(value) : '—';

export function torrentWorkspaceJobs(jobs) {
  return jobs.filter((job) => job.kind === 'torrent').sort((a, b) => (b.addedOrder ?? b.id) - (a.addedOrder ?? a.id));
}

function table(headers, rows) {
  return `<table><thead><tr>${headers.map((value) => `<th scope="col">${esc(value)}</th>`).join('')}</tr></thead><tbody>${rows.map((row) => `<tr>${row.map((value) => `<td data-i18n-skip>${esc(value)}</td>`).join('')}</tr>`).join('')}</tbody></table>`;
}

export function torrentPanelMarkup(tab, details, locale) {
  const labels = labelsFor(locale);
  if (tab === 'connections') {
    const copy = torrentDetailsCopy(locale);
    return `<dl class="dm-torrent-metrics">${Object.entries(formatTorrentSwarm(details, locale)).map(([key, value]) => `<div><dt>${copy[key]}</dt><dd>${esc(value)}</dd></div>`).join('')}</dl>${message(copy.help)}`;
  }
  if (tab === 'trackers') {
    if (details.trackerStatus !== 'available' || !details.trackers?.length) return message(labels.trackersNone);
    return message(labels.trackersNote) + table([labels.tracker, labels.tier], details.trackers.map((item) => [item.endpoint, item.tier]));
  }
  if (details.filesStatus !== 'available' || !details.files?.length) return message(labels[details.filesStatus] || labels.unavailable);
  return table([labels.file, labels.size, labels.selected], details.files.map((item) => [
    item.path, sizeOf(item.bytes), typeof item.selected === 'boolean' ? (item.selected ? labels.yes : labels.no) : '—'
  ]));
}

export function torrentWorkspaceHeading(locale) {
  const labels = labelsFor(locale);
  return `<header class="dm-torrent-heading"><button type="button" class="dm-mobile-menu" data-dm-toggle="sidebar" aria-label="${labels.navigation}">${dmIcon('queue')}</button><h1>Torrents</h1><button type="button" title="${labels.engine}" data-dm-open-complements>${labels.engine}</button><button type="button" class="dm-primary-button" data-dm-add-torrent>${dmIcon('plus', 16)} ${labels.add}</button></header>`;
}

export function torrentWorkspaceMarkup(locale) {
  const labels = labelsFor(locale);
  return `<section class="dm-torrent-workspace">
    <section class="dm-torrent-jobs" aria-labelledby="dm-torrent-jobs-label"><h2 id="dm-torrent-jobs-label">${labels.jobs}</h2><ul data-dm-torrent-jobs></ul><p data-dm-torrent-empty>${labels.noJobs}</p></section>
    <section class="dm-torrent-inspector" data-dm-torrent-inspector hidden>
      <header><h2 data-dm-torrent-title data-i18n-skip></h2><button type="button" data-dm-torrent-open-limits>${labels.limits}</button></header>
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

export function bindTorrentWorkspace(root, context, state, openLimits) {
  const workspace = root.querySelector('.dm-torrent-workspace');
  if (!workspace) return;
  const { locale } = state;
  const labels = labelsFor(locale);
  const list = workspace.querySelector('[data-dm-torrent-jobs]');
  const empty = workspace.querySelector('[data-dm-torrent-empty]');
  const inspector = workspace.querySelector('[data-dm-torrent-inspector]');
  const title = workspace.querySelector('[data-dm-torrent-title]');
  const panel = workspace.querySelector('.dm-torrent-panel');
  const tabButtons = [...workspace.querySelectorAll('[data-dm-torrent-tab]')];
  const limitButton = workspace.querySelector('[data-dm-torrent-open-limits]');
  const nodes = new Map();
  let visible = [];
  let currentId;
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
    if (!workspace.isConnected || !currentId) return;
    if (detailsInFlight) { refreshRequested = true; return; }
    const request = generation;
    const tab = currentTab;
    const id = currentId;
    detailsInFlight = true;
    let poll = tab === 'connections' || document.visibilityState === 'hidden';
    try {
      if (document.visibilityState !== 'hidden') {
        const details = await context.invoke(tab === 'connections' ? 'torrent_transfer_details' : 'torrent_manifest_details', { id });
        if (workspace.isConnected && request === generation) paint(torrentPanelMarkup(tab, details, locale));
        poll ||= details?.filesStatus === 'pending';
      }
    } catch {
      if (workspace.isConnected && request === generation) paint(`<p role="status" class="dm-torrent-message">${labels.error}</p>`);
    } finally {
      detailsInFlight = false;
      if (!workspace.isConnected || !currentId) return;
      if (refreshRequested) { refreshRequested = false; void refresh(); }
      else if (poll && request === generation && currentStatus === 'running') timer = setTimeout(refresh, tab === 'connections' ? 2200 : 5000);
    }
  }

  function select(job, tab = state.torrentWorkspaceTab) {
    const oldId = currentId;
    const oldTab = currentTab;
    const oldStatus = currentStatus;
    currentId = job?.id;
    currentStatus = job?.status;
    currentTab = tabs.includes(tab) ? tab : 'files';
    state.torrentWorkspaceId = currentId;
    state.torrentWorkspaceTab = currentTab;
    inspector.hidden = !job;
    for (const [id, node] of nodes) node.firstElementChild.setAttribute('aria-pressed', String(id === currentId));
    if (!job) { generation += 1; clearTimeout(timer); return; }
    if (title.textContent !== job.title) title.textContent = job.title;
    for (const control of tabButtons) {
      const selected = currentTab === control.dataset.dmTorrentTab;
      control.setAttribute('aria-selected', String(selected));
      control.tabIndex = selected ? 0 : -1;
    }
    panel.setAttribute('aria-labelledby', `dm-torrent-tab-${currentTab}`);
    if (oldId !== currentId || oldTab !== currentTab || oldStatus !== currentStatus) {
      generation += 1;
      if (oldId !== currentId || oldTab !== currentTab) { panel.scrollTop = 0; paint(message(labels.loading)); }
      void refresh();
    }
  }

  workspace.updateTorrentJobs = (jobs) => {
    visible = torrentWorkspaceJobs(jobs);
    const keep = new Set(visible.map((job) => job.id));
    const restoreFocus = document.activeElement?.closest('[data-dm-workspace-torrent]');
    for (const [id, node] of nodes) if (!keep.has(id)) { node.remove(); nodes.delete(id); }
    let next = list.firstElementChild;
    for (const job of visible) {
      let node = nodes.get(job.id);
      if (!node) {
        node = document.createElement('li');
        node.innerHTML = `<button type="button" data-dm-workspace-torrent="${job.id}"><strong data-i18n-skip></strong><span></span><small></small></button>`;
        nodes.set(job.id, node);
      }
      if (node !== next) list.insertBefore(node, next);
      next = node.nextElementSibling;
      const [name, status, progress] = node.firstElementChild.children;
      const pct = Number.isFinite(job.progress) && !job.indeterminate ? `${Math.round(job.progress)}%` : '';
      const speed = job.status === 'running' && job.speedBps > 0 ? formatSpeed(job.speedBps) : '';
      const fields = [[name, job.title], [status, statusOf(job, labels)], [progress, [pct, speed].filter(Boolean).join(' · ')]];
      for (const [element, value] of fields) if (element.textContent !== value) element.textContent = value;
    }
    empty.hidden = Boolean(visible.length);
    select(visible.find((job) => job.id === state.torrentWorkspaceId) || visible[0]);
    if (restoreFocus && document.activeElement !== restoreFocus) {
      (restoreFocus.isConnected ? restoreFocus : nodes.get(currentId)?.firstElementChild || root.querySelector('.dm-torrent-heading [data-dm-add-torrent]'))?.focus({ preventScroll: true });
    }
  };
  list.addEventListener('click', (event) => {
    const button = event.target.closest('[data-dm-workspace-torrent]');
    if (button) select(visible.find((job) => job.id === Number(button.dataset.dmWorkspaceTorrent)));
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
  limitButton.addEventListener('click', () => { if (currentId) openLimits(currentId); });
  workspace.updateTorrentJobs(state.liveJobs || []);
}
