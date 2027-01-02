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
  if (!Number.isSafeInteger(payload?.preparationGeneration) || payload.preparationGeneration <= 0
    || payload.preparationGeneration !== state.preparationGeneration) return false;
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
  const seen = new Set();
  const semantic = new Set();
  const exact = Array.isArray(payload.exactChoices) ? payload.exactChoices : [];
  state.earlyChoices = exact.filter(choice => {
    if (!/^[a-f0-9]{64}$/.test(choice?.token || '') || seen.has(choice.token)
      || !['video_mp4','video_webm','video_mkv'].includes(choice.outputMode)
      || !heights.includes(choice.height) || ![null,30,60].includes(choice.frameRate)) return false;
    const key = `${choice.outputMode}:${choice.height}:${choice.frameRate ?? 'auto'}`;
    if (semantic.has(key)) return false;
    seen.add(choice.token);
    semantic.add(key);
    return true;
  }).slice(0,64).map(({token,outputMode,height,frameRate}) => ({token,outputMode,height,frameRate}));
  state.earlyChoiceContext = {requestId:payload.requestId,generation:payload.generation,preparationGeneration:payload.preparationGeneration};
  state.earlyPreview = state.analysisPreview;
  state.earlyChoiceToken = '';
  return true;
}

function earlyContextCurrent(state) {
  return Boolean(state?.earlyChoiceContext && !state.closeRequested && !state.error
    && !state.sessionConsent && !state.cookiesPath
    && state.earlyChoiceContext.requestId === state.activeAnalysisRequestId
    && state.earlyChoiceContext.generation === state.sizeGeneration
    && state.earlyChoiceContext.preparationGeneration === state.preparationGeneration);
}

export function currentEarlyChoice(state) {
  if (!earlyContextCurrent(state)) return null;
  return (state.earlyChoices || []).find(choice => choice.token === state.earlyChoiceToken) || null;
}
export function selectEarlyChoice(state,token) {
  if (!earlyContextCurrent(state) || state.submitted
    || !(state.earlyChoices || []).some(choice => choice.token === token)) return false;
  state.earlyChoiceToken=token;
  return true;
}
export function resetEarlyChoice(state) {
  state.earlyChoices=[];
  state.earlyChoiceToken='';
  state.earlyChoiceContext=null;
  state.earlyPreview=null;
}
