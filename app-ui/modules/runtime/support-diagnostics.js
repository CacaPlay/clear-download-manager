// Clipboard diagnostics are a support DTO, not a dump of runtime state.
// Never add raw URLs, filesystem paths, source IDs, selectors or server text.
export const VISUAL_THUMBNAIL_LIMIT = 20;
const number = (value) => typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : null;
const flag = (value) => typeof value === 'boolean' ? value : null;
const choice = (value, values) => values.includes(value) ? value : null;
const color = (value) => typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value) ? value : null;
const version = (value) => typeof value === 'string'
  ? value.split(/\r?\n/, 1)[0].match(/\b(?:\d{4}\.\d{2}\.\d{2}|\d{1,3}\.\d{1,3}(?:\.\d{1,3})?)\b/)?.[0] || null
  : null;
const instant = (value) => typeof value === 'string' && /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/.test(value) ? value : null;
const selectFields = (source, keys, normalize) => Object.fromEntries(keys.map(key => [key, normalize(source?.[key])]));

const THUMBNAIL_PROVIDERS = ['YouTube', 'Deezer', 'Cover Art Archive', 'local', 'other', 'unknown'];
const UI_FONTS = ['Inter', 'Segoe UI Variable Text', 'Segoe UI Variable Display', 'Segoe UI Variable', 'Segoe UI',
  'DejaVu Sans', 'ui-sans-serif', 'system-ui', '-apple-system', 'BlinkMacSystemFont', 'sans-serif'];
const thumbnailNumbers = ['declaredWidth', 'declaredHeight', 'naturalWidth', 'naturalHeight', 'renderedWidth', 'renderedHeight'];

export function sanitizeVisualDiagnostics(snapshot = {}) {
  const fonts = typeof snapshot.fontFamily === 'string'
    ? snapshot.fontFamily.split(',').map(item => item.trim().replace(/^["']|["']$/g, '')).filter(item => UI_FONTS.includes(item))
    : [];
  return {
    capturedAt: instant(snapshot.capturedAt),
    viewport: selectFields(snapshot.viewport, ['width', 'height'], number),
    cssViewport: selectFields(snapshot.cssViewport, ['width', 'height'], number),
    ...selectFields(snapshot, ['devicePixelRatio', 'visualViewportScale', 'webViewZoom', 'windowsScaleHint', 'resolvedScale', 'thumbnailCacheVersion'], number),
    effectiveFontSize: typeof snapshot.effectiveFontSize === 'string' && /^\d+(?:\.\d+)?px$/.test(snapshot.effectiveFontSize) ? snapshot.effectiveFontSize : null,
    fontFamily: fonts.join(', '),
    thumbnails: (Array.isArray(snapshot.thumbnails) ? snapshot.thumbnails : []).slice(-VISUAL_THUMBNAIL_LIMIT).map(image => ({
      provider: choice(image?.provider, THUMBNAIL_PROVIDERS) || 'other',
      ...selectFields(image, thumbnailNumbers, number),
      cacheState: choice(image?.cacheState, ['loaded', 'failed', 'pending'])
    }))
  };
}

export function buildSupportDiagnostics(state, visual) {
  const runtime = state.runtimeStatus;
  const media = state.mediaRuntimeStatus;
  const updater = state.updaterStatus;
  const extension = state.extensionBridgeStatus;
  const appearance = state.appearance;
  return {
    generatedAt: new Date().toISOString(),
    application: {
      version: version(runtime?.version),
      mode: choice(runtime?.mode, ['local']),
      download_engine: choice(runtime?.download_engine, ['rust-http-sequential-v3']),
      torrent_engine: choice(runtime?.torrent_engine, ['aria2c', 'libtorrent']),
      aria2_version: version(runtime?.aria2_version),
      ...selectFields(runtime, ['aria2_available', 'media_available', 'server_dependency', 'loopback_only'], flag)
    },
    multimedia: {
      ...selectFields(media, ['available', 'yt_dlp', 'ffmpeg', 'ffprobe'], flag),
      ...selectFields(media, ['yt_dlp_version', 'ffmpeg_version', 'ffprobe_version'], version)
    },
    updater: {
      ...selectFields(updater, ['enabled', 'configured', 'storeManaged'], flag),
      currentVersion: version(updater?.currentVersion),
      channel: choice(updater?.channel, ['stable', 'beta', 'preview', 'nightly']),
      provider: choice(updater?.provider, ['github-releases', 'microsoft-store'])
    },
    extension: {
      ...selectFields(extension, ['prepared', 'configured', 'registered', 'automaticRegistration', 'appRunning'], flag),
      protocolVersion: number(extension?.protocolVersion),
      supportedBrowsers: (Array.isArray(extension?.supportedBrowsers) ? extension.supportedBrowsers : [])
        .filter(browser => ['Google Chrome', 'Microsoft Edge', 'Chromium', 'Brave', 'Firefox'].includes(browser))
    },
    startup: { ...selectFields(state.startupStatus, ['supported', 'enabled'], flag), mode: choice(state.startupStatus?.mode, ['background']) },
    windowBehavior: {
      closeAction: choice(state.windowBehavior?.closeAction, ['tray', 'exit']),
      minimizeAction: choice(state.windowBehavior?.minimizeAction, ['taskbar'])
    },
    appearance: {
      theme: choice(appearance?.theme, ['system', 'dark', 'light']),
      iconColorMode: choice(appearance?.iconColorMode, ['accent', 'custom']),
      density: choice(appearance?.density, ['compact', 'balanced', 'spacious']),
      thumbnailSize: choice(appearance?.thumbnailSize, ['medium', 'large', 'xlarge']),
      motionMode: choice(appearance?.motionMode, ['system', 'reduced', 'off']),
      surfaceMode: choice(appearance?.surfaceMode, ['solid', 'mica']),
      radius: choice(appearance?.radius, ['sharp', 'standard', 'soft']),
      ...selectFields(appearance, ['accent', 'iconColor', 'progressActive', 'progressCompleted', 'progressPaused', 'progressError'], color),
      ...selectFields(appearance, ['tone', 'intensity', 'contrast', 'scale', 'textScale', 'appearanceRevision'], number),
      ...selectFields(appearance, ['autoScale', 'motion', 'progressActiveCustomized', 'progressCompletedCustomized', 'progressPausedCustomized', 'progressErrorCustomized'], flag)
    },
    mediaPreferences: {
      outputMode: choice(state.selectedOutputMode, ['video_mp4', 'video_webm', 'video_mkv', 'audio_best', 'audio_mp3', 'audio_mp3_v0', 'audio_m4a', 'audio_opus', 'audio_flac', 'audio_flac_hires', 'audio_flac_max', 'source']),
      videoQuality: choice(state.selectedVideoQuality, ['best', '2160', '1440', '1080', '720', '480', '360', '240', '144']),
      playlistFormat: choice(state.selectedPlaylistFormat, ['Original / mejor audio disponible', 'M4A', 'Opus', 'MP3 320 kbps', 'MP3 V0', 'Vídeo · MP4 720p', 'Vídeo · MP4 480p', 'Vídeo · MP4 1080p', 'Vídeo · mejor disponible'])
    },
    visual: sanitizeVisualDiagnostics(visual)
  };
}
