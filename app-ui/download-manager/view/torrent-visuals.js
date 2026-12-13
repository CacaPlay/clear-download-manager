import { fileExtension, kindFromExtension } from '../core/model.js';

export function torrentFileGlyphType(path) {
  return kindFromExtension(fileExtension(path)) || 'generic';
}

export function torrentPayloadGlyphType(job = {}, files = []) {
  const payload = files.filter(file => file.selected !== false);
  if (payload.length) {
    const kinds = payload.map(file => torrentFileGlyphType(file.path));
    if (kinds.every(kind => kind === kinds[0])) return kinds[0];
    // A large payload plus a readme shouldn't look like a generic bundle.
    if (payload.every(file => Number.isFinite(file.bytes) && file.bytes > 0)) {
      const bytes = payload.reduce((total, file) => total + file.bytes, 0);
      const dominant = payload.findIndex(file => file.bytes / bytes >= 0.85);
      if (dominant >= 0) return kinds[dominant];
    }
    return 'generic';
  }
  return [job.outputPath, job.destination, job.title].map(torrentFileGlyphType).find(type => type !== 'generic') || 'generic';
}

// Thin rounded outlines for actions; two-tone artwork is reserved for file types.
const paths = Object.freeze({
  search: '<circle cx="9" cy="9" r="4.8"/><path d="m12.7 12.7 3.3 3.3"/>',
  plus: '<path d="M10 4v12M4 10h12"/>',
  folder: '<path d="M2.75 6.6c0-.9.7-1.6 1.6-1.6h3.8l1.55 1.9h5.94c.89 0 1.61.72 1.61 1.61v5.4c0 .88-.72 1.59-1.61 1.59H4.35c-.89 0-1.6-.71-1.6-1.59z"/>',
  play: '<path fill="currentColor" stroke="none" d="M6.7 5.8c0-.69.76-1.1 1.34-.74l6.66 4.19a.88.88 0 0 1 0 1.5l-6.66 4.19a.87.87 0 0 1-1.34-.74z"/>',
  pause: '<rect fill="currentColor" stroke="none" x="6" y="4.7" width="2.4" height="10.6" rx="1"/><rect fill="currentColor" stroke="none" x="11.6" y="4.7" width="2.4" height="10.6" rx="1"/>',
  retry: '<path d="M15.9 8.2a6.15 6.15 0 1 0-.8 6.49M16 4.4v4.1h-4.1"/>',
  trash: '<path d="M4.3 6.1h11.4M8 6.1V4.8c0-.55.45-1 1-1h2c.55 0 1 .45 1 1v1.3m2.7.1-.67 8.11c-.07.9-.5 1.39-1.4 1.39H7.37c-.9 0-1.33-.49-1.4-1.39L5.3 6.2m3.15 3v3.2m3.1-3.2v3.2"/>',
  shield: '<path d="m10 3 5.7 2.3v4.25c0 3.5-2.52 5.84-5.7 7.37-3.18-1.53-5.7-3.87-5.7-7.37V5.3Z"/><path d="m7.45 10 1.65 1.65 3.2-3.2"/>'
});

export function torrentActionIcon(name) {
  const path = Object.hasOwn(paths, name) ? paths[name] : '';
  return '<svg class="dm-torrent-action-icon" width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + path + '</svg>';
}
