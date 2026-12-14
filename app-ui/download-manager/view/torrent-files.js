import { escapeHtml, formatBytes } from '../core/model.js';

const TEXT = {
  en: {
    title: 'New torrent download', input: 'Magnet link or .torrent file', paste: 'Paste magnet link', choose: 'Choose torrent file',
    placeholder: 'Paste a magnet link or choose a .torrent file…',
    review: 'Review files', reviewing: 'Reading file list…', list: 'Files in this torrent', all: 'Select all', clear: 'Clear selection',
    selected: (n, total) => `${n} of ${total} files selected`,
    pieces: 'Shared pieces may create partial data for neighboring unchecked files.',
    unsupported: 'This local torrent uses a format or file layout not supported by the current engine.',
    invalid: 'The file list could not be read. Choose another .torrent file.',
    changed: 'The .torrent file changed. Review its files again before adding it.',
    chooseOne: 'Select at least one file.', empty: 'Paste a magnet link or choose a .torrent file.',
    onlyTorrent: 'Torrents only accepts magnet links and local .torrent files.', clipEmpty: 'The clipboard is empty.', chooseError: 'Could not open the selected .torrent file.',
    reuseFiles: 'Reuse existing files…', reuseFolder: 'Change source folder…', reuseClear: 'Clear',
    reuseHelp: 'Choose the folder that contains the paths shown above. CDM copies the matching files into its download folder, then verifies the pieces. Your originals stay untouched; the copy needs extra space.',
    reuseSeed: 'Share for 30 minutes after verification and download', reuseCopying: 'Copying existing files…', reuseAdd: 'Add and verify',
    reuseWrongFolder: 'No matching files were found at the expected paths. Choose the folder containing the file or top-level torrent folder.',
    reuseTooLarge: 'An existing file is larger than this torrent expects. Check that you chose the right folder.',
    reuseSpace: 'Not enough free space to copy the existing files. Your originals were not changed.',
    reuseError: 'CDM could not copy the existing files safely. Your originals were not changed.',
    pending: 'Adding…', add: 'Add to queue', cancel: 'Cancel', added: 'Torrent added', queueError: 'Could not add the torrent.'
  },
  es: {
    title: 'Nueva descarga torrent', input: 'Enlace magnet o archivo .torrent', paste: 'Pegar enlace magnet', choose: 'Elegir archivo torrent',
    placeholder: 'Pega un enlace magnet o elige un archivo .torrent…',
    review: 'Revisar archivos', reviewing: 'Leyendo la lista de archivos…', list: 'Archivos en este torrent', all: 'Seleccionar todo', clear: 'Quitar selección',
    selected: (n, total) => `${n} de ${total} archivos seleccionados`,
    pieces: 'Las piezas compartidas pueden crear archivos parciales de los elementos vecinos sin marcar.',
    unsupported: 'El formato o la estructura de este torrent no es compatible con el motor actual.',
    invalid: 'No se pudo leer la lista. Elige otro archivo .torrent.',
    changed: 'Cambió el archivo .torrent. Vuelve a revisar sus archivos antes de añadirlo.',
    chooseOne: 'Selecciona al menos un archivo.', empty: 'Pega un enlace magnet o elige un archivo .torrent.',
    onlyTorrent: 'Torrents solo acepta enlaces magnet y archivos .torrent locales.', clipEmpty: 'El portapapeles está vacío.', chooseError: 'No se pudo abrir el archivo .torrent seleccionado.',
    reuseFiles: 'Reutilizar archivos existentes…', reuseFolder: 'Cambiar carpeta de origen…', reuseClear: 'Quitar',
    reuseHelp: 'Elige la carpeta que contiene las rutas de arriba. CDM copia los archivos coincidentes a su carpeta de descargas y verifica las piezas. Tus originales quedan intactos; la copia necesita espacio adicional.',
    reuseSeed: 'Compartir 30 minutos al terminar de verificar y descargar', reuseCopying: 'Copiando archivos existentes…', reuseAdd: 'Añadir y verificar',
    reuseWrongFolder: 'No hay archivos coincidentes en las rutas esperadas. Elige la carpeta que contiene el archivo o la carpeta principal del torrent.',
    reuseTooLarge: 'Un archivo existente es más grande de lo que indica el torrent. Comprueba que elegiste la carpeta correcta.',
    reuseSpace: 'No hay espacio suficiente para copiar los archivos. Los originales no se modificaron.',
    reuseError: 'CDM no pudo copiar los archivos de forma segura. Los originales no se modificaron.',
    pending: 'Añadiendo…', add: 'Añadir a la cola', cancel: 'Cancelar', added: 'Torrent añadido', queueError: 'No se pudo añadir el torrent.'
  },
};

export function torrentFileCopy(locale) {
  return TEXT[String(locale || '').toLowerCase().startsWith('en') ? 'en' : 'es'];
}

export function torrentSourceKind(source) {
  const value = String(source || '').trim();
  if (/^magnet:\?/i.test(value)) return 'magnet';
  if (/^(?:[a-z]:[\\/]|\\\\|\/(?!\/))/i.test(value) && /\.torrent$/i.test(value)) return 'file';
  return null;
}

export function canReviewTorrentSource(source) {
  return torrentSourceKind(source) === 'file';
}

export function displayTorrentSource(source) {
  const value = String(source || '');
  if (!canReviewTorrentSource(value)) return value;
  if (value.toUpperCase().startsWith('\\\\?\\UNC\\')) return `\\\\${value.slice(8)}`;
  return value.startsWith('\\\\?\\') && /^[a-z]:/i.test(value.slice(4)) ? value.slice(4) : value;
}

export function resetTorrentReview(state) {
  state.browserTorrentLabel = '';
  state.torrentAdoption = null;
  state.torrentFilesPreview = null;
  state.torrentSelectedFiles = new Set();
  state.torrentFilesBusy = false;
  state.torrentFilesError = '';
  state.torrentSelectionStale = false;
  state.torrentFilesRequest = (state.torrentFilesRequest || 0) + 1;
}

export function setTorrentSource(state, source) {
  resetTorrentReview(state);
  state.torrentSource = source;
}

export function currentTorrentPreview(source, preview) {
  return preview && preview.source === String(source || '').trim() && Array.isArray(preview.files) && preview.files.length ? preview : null;
}

export function fileSelectionPayload(source, preview, selected) {
  const current = currentTorrentPreview(source, preview);
  if (!current) return null;
  const chosen = current.files.filter((file) => selected?.has(file.index)).map((file) => file.index);
  if (!chosen.length || chosen.length !== selected.size) throw new Error('torrent_selection_invalid');
  return { fingerprint:current.fingerprint, indexes:chosen.sort((a,b)=>a-b) };
}

export function torrentFileListMarkup(state) {
  const preview = currentTorrentPreview(state.torrentSource, state.torrentFilesPreview);
  if (!preview) return '';
  const t = torrentFileCopy(state.locale);
  const selected = state.torrentSelectedFiles || new Set();
  const adopt = preview.can_reuse_existing ? state.torrentAdoption : null;
  const busy = state.torrentBusy ? ' disabled' : '';
  const entries = preview.files.map(({index,path,bytes}) => {
    const checked = selected.has(index) ? ' checked' : '';
    return `<label><input type="checkbox" data-dm-torrent-select-file="${escapeHtml(index)}"${checked}${busy}><span title="${escapeHtml(path)}">${escapeHtml(path)}</span><small>${escapeHtml(formatBytes(bytes))}</small></label>`;
  }).join('');
  return `<section class="dm-torrent-files" data-dm-torrent-file-list aria-labelledby="dm-torrent-files-title">
    <div class="dm-torrent-file-heading"><strong id="dm-torrent-files-title">${t.list}</strong>
      <button type="button" data-dm-torrent-select-all${busy}>${t.all}</button><button type="button" data-dm-torrent-select-none${busy}>${t.clear}</button>
    </div>
    <div class="dm-torrent-file-scroll">${entries}</div>
    <div class="dm-torrent-file-summary">
      <span data-dm-torrent-selected-count role="status">${t.selected(selected.size,preview.files.length)}</span>
      <p>${t.pieces}</p>
    </div>
    ${preview.can_reuse_existing ? `<div class="dm-torrent-adoption">
      <div class="dm-torrent-file-toolbar">
        <button type="button" data-dm-torrent-adopt${busy}>${adopt ? t.reuseFolder : t.reuseFiles}</button>
        ${adopt ? `<button type="button" data-dm-torrent-adopt-clear${busy}>${t.reuseClear}</button>` : ''}
      </div>
      ${adopt ? `<p class="dm-torrent-adoption-path">${escapeHtml(adopt.directory)}</p>
        <p>${t.reuseHelp}</p>
        <label class="dm-torrent-adoption-seed"><input type="checkbox" data-dm-torrent-adopt-seed${adopt.seedForThirtyMinutes ? ' checked' : ''}${busy}> ${t.reuseSeed}</label>` : ''}
    </div>` : ''}
  </section>`;
}
