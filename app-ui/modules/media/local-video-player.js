import { isCompletedLocalVideo } from '../../download-manager/core/model.js';

export const LOCAL_VIDEO_PLAYER_KEY = 'cdm.local-video-player.v1';
export const LOCAL_VIDEO_PLAYERS = Object.freeze([
  ['ask', 'localVideoPlayerAsk'],
  ['builtin', 'localVideoPlayerBuiltIn'],
  ['windows', 'localVideoPlayerWindows']
]);
const isPlayerChoice = (value) => value === 'builtin' || value === 'windows';

export function loadLocalVideoPlayerPreference() {
  try {
    const stored = globalThis.localStorage.getItem(LOCAL_VIDEO_PLAYER_KEY);
    if (isPlayerChoice(stored)) return stored;
  } catch {}
  return 'ask';
}

export function saveLocalVideoPlayerPreference(value) {
  if (isPlayerChoice(value)) globalThis.localStorage.setItem(LOCAL_VIDEO_PLAYER_KEY, value);
  else if (value === 'ask') globalThis.localStorage.removeItem(LOCAL_VIDEO_PLAYER_KEY);
}

function askPlayer(translate) {
  const dialog = document.createElement('dialog');
  dialog.className = 'optional-component-dialog local-video-player-dialog';
  dialog.setAttribute('aria-labelledby', 'local-video-player-title');
  dialog.setAttribute('aria-describedby', 'local-video-player-note');

  const title = document.createElement('h2');
  title.id = 'local-video-player-title';
  title.textContent = translate('localVideoPlayerDialog');
  const note = document.createElement('p');
  note.id = 'local-video-player-note';
  note.textContent = translate('localVideoPlayerNote');
  const actions = document.createElement('form');
  actions.method = 'dialog';
  actions.className = 'optional-component-dialog-actions';
  for (const [value, key] of [...LOCAL_VIDEO_PLAYERS.slice(1), ['cancel', 'localVideoPlayerCancel']]) {
    const button = document.createElement('button');
    button.type = 'submit';
    button.value = value;
    button.textContent = translate(key);
    if (value === 'cancel') button.autofocus = true;
    actions.append(button);
  }
  dialog.append(title, note, actions);
  document.body.append(dialog);

  return new Promise((resolve, reject) => {
    dialog.addEventListener('close', () => {
      const choice = dialog.returnValue;
      dialog.remove();
      resolve(choice);
    }, { once: true });
    try { dialog.showModal(); }
    catch (error) { dialog.remove(); reject(error); }
  });
}

const WINDOWS_PLAYER_ERRORS = Object.freeze({
  WINDOWS_VIDEO_HANDLER_IS_CDM: 'localVideoPlayerWindowsSelfAssociation',
  WINDOWS_VIDEO_FILE_MISSING: 'localVideoPlayerWindowsMissingFile',
  WINDOWS_VIDEO_OPEN_FAILED: 'localVideoPlayerWindowsOpenFailed'
});

let choosingPlayer = false;

export async function openDownloadedMedia(jobId, job, { invoke, translate, choose = askPlayer }) {
  if (!isCompletedLocalVideo(job)) return invoke('open_media_player', { jobId });
  const preferred = loadLocalVideoPlayerPreference();
  const open = async (choice) => {
    if (choice !== 'windows') return invoke('open_media_player', { jobId });
    try {
      return await invoke('open_local_video_with_windows', { path: job.destination });
    } catch (error) {
      const code = error?.message || error;
      const key = Object.hasOwn(WINDOWS_PLAYER_ERRORS, code) && WINDOWS_PLAYER_ERRORS[code];
      if (key) throw new Error(translate(key));
      throw error;
    }
  };

  if (preferred !== 'ask') return open(preferred);
  if (choosingPlayer) return;
  choosingPlayer = true;
  try {
    const choice = await choose(translate);
    if (!isPlayerChoice(choice)) return;
    // Failed launches shouldn't make the user fall back to Settings to try the other player.
    await open(choice);
    saveLocalVideoPlayerPreference(choice);
  } finally {
    choosingPlayer = false;
  }
}
