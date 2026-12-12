export const MEDIA_OUTPUT_OPTIONS = [
  ['video_mp4', 'MP4 · vídeo'],
  ['video_webm', 'WebM · vídeo'],
  ['video_mkv', 'MKV · vídeo'],
  ['audio_best', 'Mejor audio disponible'],
  ['audio_mp3', 'MP3 320 kbps'],
  ['audio_m4a', 'M4A'],
  ['audio_opus', 'Opus'],
  ['audio_flac', 'FLAC']
];

export const VIDEO_FRAME_RATES = [
  ['auto', 'Original · automático'],
  ['30', '30 FPS (incluye 29,97)'],
  ['60', '60 FPS (incluye 59,94)']
];

export function videoChoices(rows, mode) {
  return (Array.isArray(rows) ? rows : []).filter((row) =>
    row?.output_mode === mode && Number.isInteger(row.height) && row.height > 0 && row.height <= 8640
    && (row.frame_rate == null || row.frame_rate === 30 || row.frame_rate === 60)
  ).sort((a, b) => b.height - a.height || Number(a.frame_rate || 0) - Number(b.frame_rate || 0));
}

export function constrainedVideoSelector(mode, quality, frameRate, { exactHeight = false } = {}) {
  if (!['video_mp4', 'video_webm', 'video_mkv'].includes(mode)) return '';
  const fps = frameRate === '30' ? '[fps>=29][fps<=31]' : frameRate === '60' ? '[fps>=59][fps<=61]' : '';
  // Leave existing provider-specific MP4/MKV selection intact in Auto.
  if (!fps && !exactHeight && mode !== 'video_webm') return '';
  const numeric = Number(quality);
  const exact = exactHeight && /^\d{1,4}$/.test(String(quality)) && numeric > 0 && numeric <= 8640;
  const height = exact ? `[height=${numeric}]`
    : /^(?:144|240|360|480|720|1080|1440|2160)$/.test(quality) ? `[height<=${quality}]` : '';
  const videoExt = mode === 'video_mp4' ? '[ext=mp4]' : mode === 'video_webm' ? '[ext=webm]' : '';
  const audioExt = mode === 'video_mp4' ? '[ext=m4a]' : mode === 'video_webm' ? '[ext=webm]' : '';
  const filters = videoExt + height + fps;
  return `bv${filters}+ba${audioExt}/b${filters}`;
}
