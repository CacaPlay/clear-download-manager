import { isCompletedLocalVideo } from '../../download-manager/core/model.js';

export const LOCAL_VIDEO_PLAYER_KEY = 'cdm.local-video-player.v1';
export const LOCAL_VIDEO_PLAYERS = Object.freeze([
  ['ask', 'localVideoPlayerAsk'],
  ['builtin', 'localVideoPlayerBuiltIn'],
  ['windows', 'localVideoPlayerWindows']
]);
export const localVideoPlayerLabelKey = (key) => key === 'localVideoPlayerWindows'
  && !/^Win/i.test(globalThis.navigator?.userAgentData?.platform || globalThis.navigator?.platform || '')
  ? 'localVideoPlayerSystem' : key;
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

  const title = document.createElement('h2');
  title.id = 'local-video-player-title';
  title.textContent = translate('localVideoPlayerDialog');
  const form = document.createElement('form');
  form.method = 'dialog';
  const choices = document.createElement('div');
  choices.className = 'local-video-player-choices';
  const actions = document.createElement('div');
  actions.className = 'optional-component-dialog-actions local-video-player-actions';
  const confirmButtons = [];
  for (const [value, key] of LOCAL_VIDEO_PLAYERS.slice(1)) {
    const option = document.createElement('label');
    const radio = document.createElement('input');
    radio.type = 'radio';
    radio.name = 'local-video-player';
    radio.value = value;
    radio.autofocus = value === 'builtin';
    radio.addEventListener('change', () => {
      for (const button of confirmButtons) button.disabled = false;
    });
    const label = document.createElement('span');
    label.textContent = translate(localVideoPlayerLabelKey(key));
    option.append(radio, label);
    choices.append(option);
  }
  for (const [key, remember] of [['localVideoPlayerOnce', false], ['localVideoPlayerAlways', true]]) {
    const button = document.createElement('button');
    button.type = 'button';
    button.disabled = true;
    button.textContent = translate(key);
    button.addEventListener('click', () => {
      const choice = form.elements.namedItem('local-video-player').value;
      if (isPlayerChoice(choice)) dialog.close(`${remember ? 'always' : 'once'}:${choice}`);
    });
    confirmButtons.push(button);
    actions.append(button);
  }
  const cancel = document.createElement('button');
  cancel.type = 'button';
  cancel.className = 'local-video-player-cancel';
  cancel.textContent = translate('localVideoPlayerCancel');
  cancel.addEventListener('click', () => dialog.close());
  form.append(choices, actions, cancel);
  form.addEventListener('submit', (event) => event.preventDefault());
  dialog.append(title, form);
  document.body.append(dialog);

  return new Promise((resolve, reject) => {
    dialog.addEventListener('close', () => {
      const [mode, choice] = dialog.returnValue.split(':');
      dialog.remove();
      resolve({ choice, remember: mode === 'always' });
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
      if (key) throw new Error(translate(key === 'localVideoPlayerWindowsOpenFailed'
        ? localVideoPlayerLabelKey('localVideoPlayerWindows') === 'localVideoPlayerSystem'
          ? 'localVideoPlayerSystemOpenFailed' : key
        : key));
      throw error;
    }
  };

  if (preferred !== 'ask') return open(preferred);
  if (choosingPlayer) return;
  choosingPlayer = true;
  try {
    const { choice, remember } = (await choose(translate)) || {};
    if (!isPlayerChoice(choice)) return;
    // Failed launches shouldn't make the user fall back to Settings to try the other player.
    await open(choice);
    if (remember === true) saveLocalVideoPlayerPreference(choice);
  } finally {
    choosingPlayer = false;
  }
}
