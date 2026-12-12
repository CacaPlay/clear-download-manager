import { escapeHtml, formatBytes, formatSpeed } from '../core/model.js';
import { dmIcon } from './icons.js';
import { formatTorrentSwarm, torrentDetailsCopy } from './torrent-details.js';

const copy = {
  en: {
    navigation: 'Open navigation', add: 'Add torrent', engine: 'Components', jobs: 'Transfers', pause: 'Pause', resume: 'Resume', retry: 'Retry', remove: 'Remove torrent', saveSelection: 'Save selection', saving: 'Saving…', saveError: 'Could not save the selection. Make sure the torrent is stopped and try again.', saveHelp: 'Resume the torrent to verify and continue with the selected files. Existing data is kept.', folder: 'Open folder', search: 'Search torrents', state: 'Transfer state', all: 'All states', noMatches: 'No matching torrents', noJobs: 'No torrents yet', emptyHint: 'Add a .torrent file or magnet link.',
    files: 'Files', connections: 'Connections', trackers: 'Trackers', limits: 'Transfer limits', loading: 'Reading torrent details…',
    error: 'Torrent details could not be read.', pending: 'File list will appear when the engine has verified the metadata.',
    unavailable: 'No file list is available.', unsupported: 'This torrent format does not support a file list here.',
    trackersNone: 'No declared trackers are available.', trackersNote: 'Declared tracker origins. Current tracker health is not reported.',
    file: 'File', size: 'Size', selected: 'Selected', yes: 'Yes', no: 'No', tracker: 'Tracker', tier: 'Tier', verify: 'Verify files', verifying: 'Verifying locally…', verifyError: 'Could not verify files right now.', verification: {verified:'All pieces match. Files were not modified.', missing:'At least one file is missing or inaccessible.', mismatch:'At least one file does not match the torrent.'},
    status: { queued: 'Queued', running: 'Downloading', seeding: 'Seeding', paused: 'Paused', completed: 'Completed', cancelled: 'Cancelled', failed: 'Failed' }
  },
  es: {
    navigation: 'Abrir navegación', add: 'Añadir torrent', engine: 'Complementos', jobs: 'Transferencias', pause: 'Pausar', resume: 'Reanudar', retry: 'Reintentar', remove: 'Eliminar torrent', saveSelection: 'Guardar selección', saving: 'Guardando…', saveError: 'No se pudo guardar la selección. Comprueba que el torrent esté detenido e inténtalo de nuevo.', saveHelp: 'Reanuda el torrent para verificar y continuar con los archivos elegidos. Los datos existentes se conservan.', folder: 'Abrir carpeta', search: 'Buscar torrents', state: 'Estado de la transferencia', all: 'Todos los estados', noMatches: 'No hay torrents que coincidan', noJobs: 'Todavía no hay torrents', emptyHint: 'Añade un archivo .torrent o un enlace magnet.',
    files: 'Archivos', connections: 'Conexiones', trackers: 'Rastreadores', limits: 'Límites de transferencia', loading: 'Leyendo los detalles del torrent…',
    error: 'No se pudieron leer los detalles del torrent.', pending: 'La lista de archivos aparecerá cuando el motor verifique los metadatos.',
    unavailable: 'No hay una lista de archivos disponible.', unsupported: 'Este formato de torrent no admite una lista de archivos aquí.',
    trackersNone: 'No hay rastreadores declarados disponibles.', trackersNote: 'Orígenes de los rastreadores declarados. No se informa de su estado actual.',
    file: 'Archivo', size: 'Tamaño', selected: 'Seleccionado', yes: 'Sí', no: 'No', tracker: 'Rastreador', tier: 'Nivel', verify: 'Verificar archivos', verifying: 'Verificando en el disco…', verifyError: 'No se pudieron verificar los archivos ahora mismo.', verification: {verified:'Todas las piezas coinciden. No se modificaron los archivos.', missing:'Falta al menos un archivo o no es accesible.', mismatch:'Al menos un archivo no coincide con el torrent.'},
    status: { queued: 'En cola', running: 'Descargando', seeding: 'Compartiendo', paused: 'En pausa', completed: 'Completado', cancelled: 'Cancelado', failed: 'Fallido' }
  }
};
const labelsFor = (locale) => copy[String(locale).toLowerCase().startsWith('en') ? 'en' : 'es'];
const tabs = ['files', 'connections', 'trackers'];
const transferAction = { running: 'pause', paused: 'resume', failed: 'retry' };
const actionIcon = { pause: 'pause', resume: 'play', retry: 'retry' };
const esc = escapeHtml;
const message = (text) => `<p class="dm-torrent-message">${esc(text)}</p>`;
const viewStatus = (job) => job.status === 'running' && job.stage === 'Compartiendo' ? 'seeding' : job.status;
const statusOf = (job, labels) => labels.status[viewStatus(job)] || '—';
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
  if (/^[a-f0-9]{64}$/.test(details.selectionFingerprint || '')) {
    const rows = details.files.map(item => `<tr><td data-i18n-skip>${esc(item.path)}</td><td>${esc(sizeOf(item.bytes))}</td>
      <td><input type="checkbox" name="torrent-file" value="${esc(item.index)}" aria-label="${esc(item.path)}" data-i18n-skip ${item.selected ? 'checked' : ''}></td></tr>`).join('');
    return `<form class="dm-torrent-change-files" data-fingerprint="${details.selectionFingerprint}">
      <table><thead><tr>${[labels.file, labels.size, labels.selected].map(label => `<th scope="col">${label}</th>`).join('')}</tr></thead><tbody>${rows}</tbody></table>
      <div class="dm-torrent-file-tools">${message(labels.saveHelp)}<button type="submit" class="dm-primary-button" disabled>${labels.saveSelection}</button></div>
    </form>`;
  }
  const files = table([labels.file, labels.size, labels.selected], details.files.map((item) => [
    item.path, sizeOf(item.bytes), typeof item.selected === 'boolean' ? (item.selected ? labels.yes : labels.no) : '—'
  ]));
  return files + (details.verificationAvailable ? `<div class="dm-torrent-file-tools"><button type="button" data-dm-torrent-verify>${dmIcon('shield', 16)} ${labels.verify}</button><p role="status" data-dm-torrent-verify-result></p></div>` : '');

}

export function torrentWorkspaceHeading(locale) {
  const labels = labelsFor(locale);
  return `<header class="dm-torrent-heading"><button type="button" class="dm-mobile-menu" data-dm-toggle="sidebar" aria-label="${labels.navigation}">${dmIcon('queue')}</button><h1>Torrents</h1><button type="button" title="${labels.engine}" data-dm-open-complements>${labels.engine}</button><button type="button" class="dm-primary-button" data-dm-add-torrent>${dmIcon('plus', 16)} ${labels.add}</button></header>`;
}

export function torrentWorkspaceMarkup(locale) {
  const labels = labelsFor(locale);
  return `<section class="dm-torrent-workspace">
    <section class="dm-torrent-jobs" aria-labelledby="dm-torrent-jobs-label"><header><h2 id="dm-torrent-jobs-label">${labels.jobs}</h2><span data-dm-torrent-count></span></header>
      <div class="dm-torrent-filters"><input type="search" data-dm-torrent-search aria-label="${labels.search}" placeholder="${labels.search}" maxlength="120">
      <select data-dm-torrent-filter aria-label="${labels.state}"><option value="all">${labels.all}</option>${Object.entries(labels.status).map(([status, name]) => `<option value="${status}">${name}</option>`).join('')}</select></div>
      <ul data-dm-torrent-jobs></ul><div data-dm-torrent-empty><strong data-dm-torrent-empty-title>${labels.noJobs}</strong><p>${labels.emptyHint}</p></div></section>
    <section class="dm-torrent-inspector" data-dm-torrent-inspector hidden>
      <header><h2 data-dm-torrent-title data-i18n-skip></h2><div class="dm-torrent-inspector-actions"><button type="button" data-dm-torrent-folder hidden>${dmIcon('folder', 16)}${labels.folder}</button><button type="button" data-dm-torrent-open-limits>${labels.limits}</button><button type="button" data-dm-delete-job aria-label="${labels.remove}" title="${labels.remove}">${dmIcon('trash', 17)}</button></div></header>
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
  const title = workspace.querySelector('[data-dm-torrent-title]');
  const panel = workspace.querySelector('.dm-torrent-panel');
  const tabButtons = [...workspace.querySelectorAll('[data-dm-torrent-tab]')];
  const limitButton = workspace.querySelector('[data-dm-torrent-open-limits]');
  const nodes = new Map();
  const pending = state.torrentWorkspacePendingStatus ??= new Set();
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
    folder.hidden = !job?.destination;
    remove.dataset.dmDeleteJob = job?.id ?? '';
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
    const torrents = torrentWorkspaceJobs(jobs);
    const query = search.value.trim().toLocaleLowerCase(locale);
    const statusFilter = filter.value;
    visible = torrents.filter(job => (statusFilter === 'all' || viewStatus(job) === statusFilter)
      && (!query || job.title.toLocaleLowerCase(locale).includes(query)));
    const keep = new Set(visible.map((job) => job.id));
    const active = document.activeElement;
    const restoreFocus = list.contains(active) ? active : null;
    for (const [id, node] of nodes) if (!keep.has(id)) { node.remove(); nodes.delete(id); }
    let next = list.firstElementChild;
    for (const job of visible) {
      let node = nodes.get(job.id);
      if (!node) {
        node = document.createElement('li');
        node.innerHTML = `<button type="button" data-dm-workspace-torrent="${job.id}"><strong data-i18n-skip></strong><span></span><small></small><progress max="100" aria-hidden="true" hidden></progress></button><button type="button" class="dm-torrent-row-action" data-dm-torrent-status="${job.id}" hidden></button>`;
        nodes.set(job.id, node);
      }
      if (node !== next) list.insertBefore(node, next);
      next = node.nextElementSibling;
      const [summary, control] = node.children;
      const [name, status, progress, meter] = summary.children;
      const action = transferAction[job.status];
      if (!action && document.activeElement === control) summary.focus({ preventScroll: true });
      control.hidden = !action;
      if (action) {
        if (control.dataset.action !== action) {
          control.dataset.action = action;
          control.innerHTML = dmIcon(actionIcon[action], 17);
        }
        const label = `${labels[action]}: ${job.title}`;
        if (control.getAttribute('aria-label') !== label) control.setAttribute('aria-label', label);
        if (control.title !== labels[action]) control.title = labels[action];
        control.setAttribute('aria-disabled', String(pending.has(job.id)));
      }
      const knownProgress = (job.totalBytes != null || job.progress > 0) && !job.indeterminate;
      const pct = viewStatus(job) === 'seeding' ? '100%' : knownProgress ? `${Math.round(job.progress)}%` : '';
      meter.hidden = !['running', 'paused'].includes(job.status) || !pct;
      meter.dataset.state = job.status;
      const amount = viewStatus(job) === 'seeding' ? 100 : job.progress;
      if (!meter.hidden && meter.value !== amount) meter.value = amount;
      const speed = job.status === 'running' && job.speedBps > 0 ? formatSpeed(job.speedBps) : '';
      const fields = [[name, job.title], [status, statusOf(job, labels)], [progress, [pct, speed].filter(Boolean).join(' · ')]];
      for (const [element, value] of fields) if (element.textContent !== value) element.textContent = value;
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
    if (restoreFocus && !list.contains(document.activeElement)) {
      (restoreFocus.isConnected && !restoreFocus.hidden ? restoreFocus : nodes.get(currentId)?.firstElementChild || root.querySelector('.dm-torrent-heading [data-dm-add-torrent]'))?.focus({ preventScroll: true });
    }
  };
  list.addEventListener('click', async (event) => {
    const control = event.target.closest('[data-dm-torrent-status]');
    if (control) {
      const id = Number(control.dataset.dmTorrentStatus);
      const status = visible.find((job) => job.id === id)?.status;
      if (pending.has(id) || !transferAction[status]) return;
      pending.add(id);
      control.setAttribute('aria-disabled', 'true');
      try {
        await setStatus(id, status === 'running' ? 'paused' : 'running');
      } catch (error) {
        context.onToast?.(String(error), 'error');
      } finally {
        pending.delete(id);
        root.ownerDocument.querySelector(`[data-dm-torrent-status="${id}"]`)?.setAttribute('aria-disabled', 'false');
      }
      return;
    }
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
  function reflectFileChanges(form) {
    const boxes = [...form.querySelectorAll('input[name="torrent-file"]')];
    form.querySelector('[type=submit]').disabled = form.dataset.saving === '1'
      || !boxes.some(box => box.checked) || boxes.every(box => box.checked === box.defaultChecked);
  }
  panel.addEventListener('change', event => {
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
  folder.addEventListener('click', async () => {
    const path = visible.find(job => job.id === currentId)?.destination;
    if (!path) return;
    try { await context.invoke('reveal_local_file', { path }); }
    catch (error) { context.onToast?.(String(error), 'error'); }
  });
  limitButton.addEventListener('click', () => { if (currentId) openLimits(currentId); });
  workspace.updateTorrentJobs(state.liveJobs || []);
}
