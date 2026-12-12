export function classifyPreviewFailure(error) {
  const code = error?.code;
  const message = String(error?.message ?? error ?? '').toLowerCase();
  if (code === 'PREVIEW_TIMEOUT' || /timed? out|timeout|sin respuesta|super[oó] el tiempo|super[oó] \d+ segundos|tard[oó] demasiado/u.test(message)) return 'timeout';
  if (code === 1 || /preparation_cancelled|operaci[oó]n de preparaci[oó]n ya no est[aá] activa|aborted/u.test(message)) return 'cancelled';
  if (/\bhttp(?: error| status(?: code)?|\/)?.{0,12}\b(?:401|403)\b|access denied|login required|sign in to confirm|private video|authentication required/u.test(message)) return 'denied';
  if (code === 2 || /\bhttp(?: error| status(?: code)?|\/)?.{0,12}\b(?:429|5\d{2})\b|network error|connection reset|dns|nombre del host/u.test(message)) return 'network';
  if (code === 3 || code === 4 || code === 'PREVIEW_NO_STREAM'
    || /requested format is not available|no expuso un flujo|no ofrece una vista previa reproducible|not supported/u.test(message)) return 'unsupported';
  return 'internal';
}

export function selectPreviewAttempt(attempted, candidates) {
  for (const candidate of candidates) {
    if (!candidate?.video) continue;
    const key = JSON.stringify([candidate.video, candidate.audio || '']);
    if (attempted.has(key)) continue;
    attempted.add(key);
    return candidate;
  }
  return null;
}

export function previewFailureMessage(kind, language, official) {
  const en = language === 'en';
  const messages = {
    denied: en ? 'The provider refused access to this stream.' : 'El proveedor negó el acceso a este flujo.',
    network: en ? 'A connection error interrupted the preview.' : 'Un error de conexión interrumpió la vista previa.',
    timeout: en ? 'The preview did not respond in time.' : 'La vista previa no respondió a tiempo.',
    cancelled: en ? 'The preview was cancelled.' : 'La vista previa se canceló.',
    unsupported: en ? 'No compatible stream could be played in the app.' : 'No se pudo reproducir un flujo compatible en la app.',
    internal: en ? 'The app could not prepare this preview.' : 'La app no pudo preparar esta vista previa.'
  };
  const fallback = official ? (en ? 'You can open the official link.' : 'Puedes abrir el enlace oficial.') : '';
  return [messages[kind] || messages.internal, fallback].filter(Boolean).join(' ');
}
