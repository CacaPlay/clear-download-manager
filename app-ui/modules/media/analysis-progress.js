// Informational first-usable snapshot. Keep it isolated from the final
// selectable analysis and preference state. Late or mismatched events cannot
// change output mode, quality, FPS, filename, or queue eligibility.
function publicThumbnail(value) {
  if (typeof value !== 'string' || value.length > 4096) return '';
  try {
    const url = new URL(value);
    return url.protocol === 'https:' && !url.username && !url.password ? url.toString() : '';
  } catch { return ''; }
}

export function acceptFirstUsableAnalysis(state, payload) {
  if (!state?.busy || state.closeRequested || state.analysis || state.error || state.analysisPreview) return false;
  if (!Number.isSafeInteger(payload?.requestId) || payload.requestId !== state.activeAnalysisRequestId
    || !Number.isSafeInteger(payload?.generation) || payload.generation !== state.sizeGeneration) return false;
  const preview = payload.preview;
  const title = typeof preview?.title === 'string' ? preview.title.trim().slice(0, 400) : '';
  const heights = [...new Set((Array.isArray(preview?.availableVideoHeights) ? preview.availableVideoHeights : [])
    .filter(height => Number.isInteger(height) && height > 0 && height <= 16384))]
    .sort((a,b) => b-a).slice(0,16);
  const audioAvailable = preview?.audioAvailable === true;
  if (!title || (!heights.length && !audioAvailable)) return false;
  // No URLs except the existing safe thumbnail display path; no stream
  // information, IDs, profile, or selectors may populate final analysis.
  state.analysisPreview = {
    title, creator: typeof preview.creator === 'string' ? preview.creator.slice(0,200) : '',
    thumbnail: publicThumbnail(preview.thumbnail),
    durationLabel: typeof preview.durationLabel === 'string' ? preview.durationLabel.slice(0,64) : '',
    availableVideoHeights: heights, audioAvailable
  };
  return true;
}
