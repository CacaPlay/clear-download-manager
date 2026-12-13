import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { detectSystemLocale, setSystemLocale } from '../../app-ui/modules/i18n/index.js';
import { localizeNotificationText, translateRuntimeText } from '../../app-ui/modules/i18n/runtime.js';

const originalNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
const originalLocalStorage = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
const storage = new Map();
Object.defineProperty(globalThis, 'navigator', {
  configurable: true,
  value: { languages: ['es-MX', 'en-US'], language: 'es-MX' }
});
Object.defineProperty(globalThis, 'localStorage', {
  configurable: true,
  value: {
    getItem: (key) => storage.get(key) ?? null,
    setItem: (key, value) => storage.set(key, String(value)),
    removeItem: (key) => storage.delete(key)
  }
});

test('System language uses Windows preferred UI language ahead of WebView2 language', () => {
  setSystemLocale(['en-US', 'es-MX']);
  assert.equal(detectSystemLocale(), 'en');
});

test('System language falls back to the browser when the native language query fails', () => {
  setSystemLocale([]);
  assert.equal(detectSystemLocale(), 'es');
});

test('new notifications are translated in the selected interface language', () => {
  assert.equal(localizeNotificationText('Ajustes guardados', 'en'), 'Settings saved');
  assert.equal(localizeNotificationText('Settings saved', 'es'), 'Ajustes guardados');
  assert.equal(
    localizeNotificationText('component download failed: Network', 'es'),
    'No se pudo verificar o instalar el componente. Comprueba la conexión e inténtalo más tarde.'
  );
});

test('static notifications remain translated in both supported interface languages', () => {
  const notifications = [
    ['Introduce una velocidad entera válida', 'Enter a valid whole-number speed'],
    ['Preferencia de descarga guardada', 'Download preference saved'],
    ['Catálogo de componentes verificado', 'Component catalog verified'],
    ['La descarga ya no se puede cancelar en esta fase.', 'The download can no longer be canceled at this stage.'],
    ['Idioma guardado', 'Language saved'],
    ['Preferencia guardada', 'Preference saved'],
    ['Colores predeterminados restaurados', 'Default colors restored'],
    ['Preferencias multimedia guardadas', 'Media preferences saved'],
    ['El motor local no respondió. La interfaz seguirá disponible.', 'The local engine did not respond. The interface will remain available.'],
    ['La preparación multimedia se abre como ventana nativa en la aplicación de escritorio.', 'Media preparation opens in a native window in the desktop app.'],
    ['Pega un enlace HTTP o HTTPS válido.', 'Paste a valid HTTP or HTTPS link.'],
    ['Descarga capturada desde el navegador.', 'Download captured from the browser.'],
    ['Elige la carpeta y confirma la descarga en la ventana HTTP.', 'Choose a folder and confirm the download in the HTTP window.'],
    ['Solicitud recibida desde la extensión del navegador.', 'Request received from the browser extension.']
  ];
  for (const [spanish, english] of notifications) {
    assert.equal(localizeNotificationText(spanish, 'en'), english, `English notification: ${spanish}`);
    assert.equal(localizeNotificationText(english, 'es'), spanish, `Spanish notification: ${english}`);
  }
});

test('the toast insertion path localizes dynamic messages before showing them', () => {
  const main = fs.readFileSync(path.join(process.cwd(), 'app-ui/main.js'), 'utf8');
  assert.match(main, /item\.textContent\s*=\s*localizeNotificationText\(/);
});

test('every literal toast in the application has an English translation', () => {
  const files = [
    'app-ui/main.js',
    'app-ui/modules/runtime/index.js',
    'app-ui/modules/playlists/index.js',
    'app-ui/modules/downloads/index.js',
    'app-ui/modules/extension/index.js'
  ];
  for (const file of files) {
    const source = fs.readFileSync(path.join(process.cwd(), file), 'utf8');
    const literalToast = /showToast\(\s*(['"])(.*?)\1/g;
    for (const match of source.matchAll(literalToast)) {
      assert.notEqual(translateRuntimeText(match[2], 'en'), match[2], `${file} has an untranslated toast: ${match[2]}`);
    }
  }
});

test.after(() => {
  if (originalNavigator) Object.defineProperty(globalThis, 'navigator', originalNavigator);
  else delete globalThis.navigator;
  if (originalLocalStorage) Object.defineProperty(globalThis, 'localStorage', originalLocalStorage);
  else delete globalThis.localStorage;
});

test('first run follows Windows but never overrides an explicit interface language', async () => {
  const { saveLocale, loadLocale, resolveLocale } = await import('../../app-ui/modules/i18n/index.js');
  setSystemLocale(['en-US', 'es-DO']);
  assert.equal(resolveLocale(saveLocale('system')), 'en');
  assert.equal(resolveLocale(saveLocale('es')), 'es');
  setSystemLocale(['es-DO', 'en-US']);
  assert.equal(resolveLocale(saveLocale('en')), 'en');
  assert.equal(resolveLocale(loadLocale()), 'en');
  saveLocale('system');
});

test('fresh or incomplete appearance follows system while explicit modes stay explicit', async () => {
  const { loadStoredAppearance } = await import('../../app-ui/modules/appearance/index.js');
  const key = 'cdm.desktop.appearance.v2';
  storage.delete(key);
  assert.equal(loadStoredAppearance().theme, 'system');
  storage.set(key, JSON.stringify({ textScale: 110 }));
  assert.equal(loadStoredAppearance().theme, 'system');
  storage.set(key, JSON.stringify({ theme: 'dark' }));
  assert.equal(loadStoredAppearance().theme, 'dark');
  storage.delete(key);
});

test('startup and batch review app copy is bilingual and keeps terms in whole phrases', () => {
  for (const [es, en] of [
    ['Iniciando gestor local de descargas…', 'Starting local download manager…'],
    ['Recargar la interfaz', 'Reload interface'],
    ['Revisar enlaces', 'Review links'],
    ['Formato y calidad', 'Format and quality'],
    ['Fotogramas por segundo', 'Frame rate'],
    ['Original · automático', 'Original · automatic'],
    ['30 y 60 FPS requieren una pista original compatible; no se convierten.', '30 and 60 FPS require a compatible source stream. Frame rates are not converted.']
  ]) {
    assert.equal(translateRuntimeText(es, 'en'), en);
    assert.equal(translateRuntimeText(en, 'es'), es);
  }
});

test('Windows Test NSIS uses the OS language with English first and no stable hooks', () => {
  const { bundle } = JSON.parse(fs.readFileSync('src-tauri/tauri.conf.json', 'utf8'));
  const { bundle: testBundle } = JSON.parse(fs.readFileSync('src-tauri/tauri.test.conf.json', 'utf8'));
  assert.deepEqual(bundle.windows.nsis.languages, ['English', 'Spanish']);
  assert.equal(testBundle.windows.nsis.displayLanguageSelector, false);
  assert.equal(testBundle.windows.nsis.installerHooks, './windows/hooks-test.nsh');
});

test('inherited opt-out preserves provider titles and their accessible labels', async () => {
  const { localizeDom } = await import('../../app-ui/modules/i18n/runtime.js');
  const attribute = (skip) => ({
    closest: () => skip ? {} : null,
    attrs: new Map([['title', 'Ajustes']]),
    tagName: 'SPAN',
    hasAttribute(key) { return this.attrs.has(key); },
    getAttribute(key) { return this.attrs.get(key); },
    setAttribute(key, value) { this.attrs.set(key, value); }
  });
  const skipped = attribute(true);
  const ordinary = attribute(false);
  const nodes = [skipped, ordinary].map((parentElement) => ({ parentElement, nodeValue: 'Ajustes' }));
  const originalDocument = globalThis.document;
  const originalNodeFilter = globalThis.NodeFilter;
  try {
    globalThis.NodeFilter = { SHOW_TEXT: 4 };
    globalThis.document = {
      createTreeWalker() {
        let i = -1;
        return {
          nextNode() { return nodes[++i]; },
          get currentNode() { return nodes[i]; }
        };
      }
    };
    localizeDom({ querySelectorAll: () => [skipped, ordinary] }, 'en');
    assert.equal(nodes[0].nodeValue, 'Ajustes');
    assert.equal(skipped.getAttribute('title'), 'Ajustes');
    assert.equal(nodes[1].nodeValue, 'Settings');
    assert.equal(ordinary.getAttribute('title'), 'Settings');
  } finally {
    globalThis.document = originalDocument;
    globalThis.NodeFilter = originalNodeFilter;
  }
});

test('the main render pipeline receives the resolved language, not the literal system mode', () => {
  const main = fs.readFileSync('app-ui/main.js', 'utf8');
  const composition = main.slice(main.indexOf('configureComposition({'), main.indexOf('function formatBytes('));
  assert.match(composition, /locale:\s*\(\)\s*=>\s*resolveLocale\(currentLocale\(\)\)/);
  assert.match(main, /experienceSettings: \{[^\n]+locale: initialLocale \}/);
});

test('English player and download settings do not leak these audited labels', () => {
  for (const [es, en] of [
    ['Limitar a 1 MB/s', 'Limit to 1 MB/s'],
    ['Quitar límite', 'Remove limit'],
    ['Se aplicará a descargas nuevas y reanudadas.', 'Applies to new and resumed downloads.'],
    ['Posición de reproducción', 'Playback position'],
    ['Retroceder 10 segundos', 'Go back 10 seconds'],
    ['Mostrar lista de la playlist', 'Show playlist'],
    ['Esta reproducción es solo una muestra. La descarga final puede tener una calidad mayor.', 'This playback is only a preview. The final download may be higher quality.']
  ]) {
    assert.equal(translateRuntimeText(es, 'en'), en);
  }
});

test('player labels and native state messages translate as complete phrases', () => {
  for (const [es, en] of [
    ['Reproducir o pausar', 'Play or pause'],
    ['Todavía no se puede reproducir', 'Not ready to play yet'],
    ['El archivo final aún no está disponible.', 'The final file is not available yet.'],
    ['El registro está completado, pero el archivo final ya no existe dentro de su carpeta de descarga.', 'The download is marked complete, but the final file is no longer in its download folder.'],
    ['Calidad actual: Auto', 'Current quality: Auto'],
    ['6 canales', '6 channels'],
    ['3 elementos · 1 reproducible', '3 items · 1 playable'],
    ['1 elemento · 0 reproducibles', '1 item · 0 playable']
  ]) {
    assert.equal(translateRuntimeText(es, 'en'), en);
    assert.equal(translateRuntimeText(en, 'es'), es);
  }
});

test('live Settings component progress respects the interface language without a rerender', async () => {
  const { configureSettings, patchComponentDownloadProgress } = await import('../../app-ui/modules/settings/index.js');
  const phase = { textContent: '' };
  const error = { textContent: '', hidden: true };
  const entries = new Map([
    ['[data-component-progress="media-tools"]', {}],
    ['[data-component-metrics="media-tools"]', {}],
    ['[data-component-status="media-tools"]', { dataset: {} }],
    ['[data-component-phase="media-tools"]', phase],
    ['[data-component-error="media-tools"]', error]
  ]);
  const row = { querySelector: (selector) => entries.get(selector) ?? null };
  const root = { querySelector: () => row };
  let locale = 'en';
  configureSettings({ locale: () => locale });
  assert.equal(patchComponentDownloadProgress(root, 'media-tools', { phase: 'verify' }), true);
  assert.equal(phase.textContent, 'Verifying integrity');
  patchComponentDownloadProgress(root, 'media-tools', { phase: 'error' });
  assert.equal(error.textContent, 'Installation error');
  assert.equal(error.hidden, false);
  locale = 'es';
  patchComponentDownloadProgress(root, 'media-tools', { phase: 'verify' });
  assert.equal(phase.textContent, 'Verificando integridad');
  assert.equal(error.hidden, true);
  patchComponentDownloadProgress(root, 'media-tools', {});
  assert.equal(phase.textContent, 'Estado no disponible');
});

test('unsupported primary display language defaults to English, not to a secondary language', async () => {
  const { localeFromLanguageTags } = await import('../../app-ui/modules/i18n/index.js');
  assert.equal(setSystemLocale(['fr-FR', 'es-ES']), 'en');
  assert.equal(detectSystemLocale(), 'en');
  assert.equal(localeFromLanguageTags(['fr-FR', 'es-ES']), '');
  assert.equal(setSystemLocale(['ES-do', 'en-US']), 'es');
});

test('appearance palette names are bilingual', () => {
  for (const [es, en] of [
    ['Azul cian', 'Cyan blue'],
    ['Verde', 'Green'],
    ['Azul', 'Blue']
  ]) assert.equal(translateRuntimeText(es, 'en'), en);
});

test('expanded appearance and concurrency control labels are translated as whole phrases', () => {
  for (const [es, en] of [
    ['Tipografía y contenido', 'Typography and content'],
    ['Reducir HTTP', 'Decrease HTTP concurrency'],
    ['Aumentar HTTP', 'Increase HTTP concurrency'],
    ['Reducir Multimedia', 'Decrease media concurrency'],
    ['Aumentar Multimedia', 'Increase media concurrency']
  ]) assert.equal(translateRuntimeText(es, 'en'), en);
});
