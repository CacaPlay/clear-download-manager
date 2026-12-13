import { escapeHtml } from '../core/model.js';
import { dialogShell } from './shared.js';

const EDITABLE = ['queued', 'running', 'paused', 'failed'];

const COPY = {
  en: {
    title: 'Torrent details', connections: 'Active connections', seeders: 'Connected seeders',
    uploadRate: 'Upload speed', uploaded: 'Uploaded · reported total',
    help: 'Connected seeders are not the total in the swarm. A dash means the torrent engine did not report a value.',
    limits: 'Transfer limits', peers: 'Maximum peers', peersDefault: 'Engine default',
    seedTime: 'Seed after completion (minutes)', seedOff: 'Off', download: 'Download cap (KiB/s)', upload: 'Upload cap (KiB/s)', uploadDefault: 'Unlimited',
    timing: 'Limits apply the next time this transfer starts. Pause and resume to apply them to a running torrent.',
    validation: 'Use whole numbers: 1–256 peers, up to 1,048,576 KiB/s and up to 1,440 minutes. Leave seeding blank or at zero to turn it off.',
    loading: 'Reading transfer details…', unavailable: 'Could not read torrent details.',
    save: 'Save limits', saveFailed: 'Could not save the torrent limits.', saved: 'Limits saved.', close: 'Close'
  },
  es: {
    title: 'Detalles del torrent', connections: 'Conexiones activas', seeders: 'Semillas conectadas',
    uploadRate: 'Velocidad de subida', uploaded: 'Subido · total informado',
    help: 'Las semillas conectadas no son el total del enjambre. Un guion indica que el motor de torrents no informó el dato.',
    limits: 'Límites de transferencia', peers: 'Máximo de pares', peersDefault: 'Valor predeterminado',
    seedTime: 'Compartir al terminar (minutos)', seedOff: 'Desactivado', download: 'Límite de descarga (KiB/s)', upload: 'Límite de subida (KiB/s)', uploadDefault: 'Sin límite',
    timing: 'Los límites se aplican al próximo inicio de esta transferencia. Si está en marcha, pausa y reanuda para aplicarlos.',
    validation: 'Usa números enteros: 1–256 pares, hasta 1.048.576 KiB/s y hasta 1.440 minutos. Deja el tiempo vacío o a cero para no compartir al terminar.',
    loading: 'Leyendo los detalles de transferencia…', unavailable: 'No se pudieron leer los detalles del torrent.',
    save: 'Guardar límites', saveFailed: 'No se pudieron guardar los límites del torrent.', saved: 'Límites guardados.', close: 'Cerrar'
  }
};

export function torrentDetailsCopy(locale) {
  return COPY[String(locale || '').toLowerCase().startsWith('en') ? 'en' : 'es'];
}

function positiveInteger(text) {
  const value = String(text ?? '').trim();
  if (!value) return null;
  if (!/^\d+$/.test(value)) return NaN;
  const number = Number(value);
  return Number.isSafeInteger(number) ? number : NaN;
}

export function parseTorrentLimits(peers, upload, download = '', seed = '') {
  const maxPeers = positiveInteger(peers);
  const uploadKiB = positiveInteger(upload);
  if (maxPeers !== null && !(maxPeers >= 1 && maxPeers <= 256)) return null;
  const downloadKiB = positiveInteger(download);
  const seedMinutes = positiveInteger(seed);
  if (seedMinutes !== null && !(seedMinutes >= 0 && seedMinutes <= 1440)) return null;
  if ([uploadKiB, downloadKiB].some(value => value !== null && !(value >= 0 && value <= 1048576))) return null;
  return { maxPeers, uploadBytesPerSecond: uploadKiB ? uploadKiB * 1024 : null, downloadBytesPerSecond: downloadKiB ? downloadKiB * 1024 : null, seedMinutes: seedMinutes || null };
}

export function formatTorrentSwarm(details, locale) {
  const swarm = details?.status === 'running' ? details.swarm : null;
  const number = new Intl.NumberFormat(locale, { maximumFractionDigits: 2 });
  const valid = (value) => Number.isSafeInteger(value) && value >= 0;
  const count = (value) => valid(value) ? number.format(value) : '—';
  const bytes = (value, suffix = '') => {
    if (!valid(value)) return '—';
    const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB'];
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) { value /= 1024; unit += 1; }
    return `${number.format(value)} ${units[unit]}${suffix}`;
  };
  return {
    connections: count(swarm?.connections),
    seeders: count(swarm?.seeders),
    uploadRate: bytes(swarm?.uploadBytesPerSecond, '/s'),
    uploaded: bytes(swarm?.uploadedBytes)
  };
}

export function torrentDetailsDialog(job, locale = 'es') {
  if (job?.kind !== 'torrent') return '';
  const copy = torrentDetailsCopy(locale);
  const stats = ['connections', 'seeders', 'uploadRate', 'uploaded'].map((key) =>
    `<div><dt>${copy[key]}</dt><dd data-dm-swarm-value="${key}">—</dd></div>`
  ).join('');
  const body = `<section class="dm-torrent-transfer" data-dm-torrent-transfer="${escapeHtml(job.id)}">
    <strong class="dm-torrent-transfer-name">${escapeHtml(job.title)}</strong>
    <dl class="dm-connection-list">${stats}</dl>
    <p>${copy.help}</p>
    <form id="dm-torrent-transfer-form" novalidate>
      <fieldset disabled aria-describedby="dm-torrent-transfer-timing">
        <legend>${copy.limits}</legend>
        <div class="dm-torrent-inputs">
          <div><label for="dm-torrent-limit-download">${copy.download}</label><input id="dm-torrent-limit-download" inputmode="numeric" placeholder="${copy.peersDefault}" maxlength="7" autocomplete="off"></div>
          <div><label for="dm-torrent-limit-peers">${copy.peers}</label><input id="dm-torrent-limit-peers" inputmode="numeric" placeholder="${copy.peersDefault}" maxlength="3" autocomplete="off"></div>
          <div><label for="dm-torrent-limit-upload">${copy.upload}</label><input id="dm-torrent-limit-upload" inputmode="numeric" placeholder="${copy.uploadDefault}" maxlength="7" autocomplete="off"></div>
          <div><label for="dm-torrent-seed-time">${copy.seedTime}</label><input id="dm-torrent-seed-time" inputmode="numeric" placeholder="${copy.seedOff}" maxlength="4" autocomplete="off"></div>
        </div>
        <p id="dm-torrent-transfer-timing">${copy.timing}</p>
      </fieldset>
      <p data-dm-torrent-transfer-status role="status">${copy.loading}</p>
    </form>
  </section>`;
  const footer = `<button type="button" data-dm-modal-close>${copy.close}</button><button type="submit" class="dm-primary-button" form="dm-torrent-transfer-form" disabled>${copy.save}</button>`;
  return dialogShell('torrent-details', copy.title, body, footer);
}

export function bindTorrentDetails(root, context, locale = 'es') {
  const section = root.querySelector('[data-dm-torrent-transfer]');
  if (!section) return;
  const id = Number(section.dataset.dmTorrentTransfer);
  const copy = torrentDetailsCopy(locale);
  const form = section.querySelector('form');
  const peers = section.querySelector('#dm-torrent-limit-peers');
  const seed = section.querySelector('#dm-torrent-seed-time');
  const download = section.querySelector('#dm-torrent-limit-download');
  const upload = section.querySelector('#dm-torrent-limit-upload');
  const fieldset = form.querySelector('fieldset');
  const submit = section.closest('.dm-modal').querySelector('button[form="dm-torrent-transfer-form"]');
  const status = section.querySelector('[data-dm-torrent-transfer-status]');
  const fields = new Map([...section.querySelectorAll('[data-dm-swarm-value]')].map((node) => [node.dataset.dmSwarmValue, node]));
  let initialized = false;
  let saving = false;
  let editable = false;
  let readFailed = false;

  function enableFields() {
    fieldset.disabled = !initialized || !editable || saving || readFailed;
    submit.disabled = fieldset.disabled;
  }

  function paintStats(details) {
    for (const [key, value] of Object.entries(formatTorrentSwarm(details, locale))) {
      const field = fields.get(key);
      if (field && field.textContent !== value) field.textContent = value;
    }
  }

  async function refresh() {
    if (!section.isConnected) return;
    try {
      if (document.visibilityState !== 'hidden') {
        const details = await context.invoke('torrent_transfer_details', { id });
        if (!section.isConnected) return;
        const recovered = readFailed || !initialized;
        readFailed = false;
        if (recovered) status.textContent = '';
        paintStats(details);
        editable = EDITABLE.includes(details.status);
        if (!initialized) {
          peers.value = details.limits?.maxPeers ?? '';
          seed.value = details.limits?.seedMinutes ?? '';
          download.value = details.limits?.downloadBytesPerSecond ? details.limits.downloadBytesPerSecond / 1024 : '';
          upload.value = details.limits?.uploadBytesPerSecond ? details.limits.uploadBytesPerSecond / 1024 : '';
          initialized = true;
        }
        enableFields();
      }
    } catch {
      if (!section.isConnected) return;
      paintStats(null);
      readFailed = true;
      enableFields();
      if (status.textContent !== copy.unavailable) status.textContent = copy.unavailable;
    } finally {
      if (section.isConnected) window.setTimeout(refresh, 1800);
    }
  }

  form.addEventListener('submit', async (event) => {
    event.preventDefault();
    if (!initialized || !editable || saving || readFailed) return;
    const settings = parseTorrentLimits(peers.value, upload.value, download.value, seed.value);
    if (!settings) { status.textContent = copy.validation; return; }
    saving = true;
    enableFields();
    try {
      const saved = await context.invoke('set_torrent_transfer_limits', { id, settings });
      peers.value = saved.maxPeers ?? '';
      seed.value = saved.seedMinutes ?? '';
      download.value = saved.downloadBytesPerSecond ? saved.downloadBytesPerSecond / 1024 : '';
      upload.value = saved.uploadBytesPerSecond ? saved.uploadBytesPerSecond / 1024 : '';
      status.textContent = copy.saved;
    } catch {
      status.textContent = copy.saveFailed;
    } finally {
      saving = false;
      enableFields();
      if (section.isConnected && !submit.disabled) submit.focus({ preventScroll: true });
    }
  });
  void refresh();
}
