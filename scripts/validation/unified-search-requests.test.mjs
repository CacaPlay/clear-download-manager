import assert from 'node:assert/strict';
import test from 'node:test';
import { scheduleUnifiedSuggestions, submitUnifiedInput } from '../../app-ui/download-manager/search.js';
import { bindDownloadManagerEvents } from '../../app-ui/download-manager/events.js';
import { clearDownloadManagerSearchState, forceDownloadManagerAllView, runtimeState, searchState } from '../../app-ui/download-manager/state.js';

test('search sends one 20-result request, partitions cache and cancels stale inputs', async (t) => {
  let nextTimer = 0;
  const timers = new Map();
  const previous = [globalThis.window, globalThis.document];
  t.after(() => { [globalThis.window, globalThis.document] = previous; searchState.cache.clear(); });
  globalThis.window = {
    setTimeout(callback, delay) { timers.set(++nextTimer, { callback, delay }); return nextTimer; },
    clearTimeout(id) { timers.delete(id); }
  };
  globalThis.document = { querySelector: () => null };
  searchState.cache.clear();
  const calls = [];
  const result = (query) => ({ title: `Example ${query}`, source_url: 'https://example.test/video' });
  let finishOld;
  const context = { invoke(name, args) {
    calls.push([name, args]);
    if (args.query === 'old search' && args.offset === 0) {
      return new Promise(resolve => { finishOld = () => resolve([result(args.query)]); });
    }
    return args.offset === 0 ? [result(args.query)] : [];
  } };
  const schedule = async (value) => {
    scheduleUnifiedSuggestions(context, { value });
    const debounce = [...timers].find(([, timer]) => timer.delay === 120);
    if (debounce) {
      timers.delete(debounce[0]);
      debounce[1].callback();
    }
    await new Promise(setImmediate);
  };
  await schedule('cats');
  await schedule('cats video');
  // Exact cache hit is visible within the input handler, without provider work.
  scheduleUnifiedSuggestions(context, { value: 'cats' });
  assert.deepEqual(runtimeState.unifiedSuggestions.map(item => item.title), ['Example cats']);
  assert.equal(runtimeState.unifiedSuggestionBusy, false);
  assert.equal(timers.size, 0);
  await schedule('');
  const remote = calls.filter(([name]) => name === 'search_video_suggestions_page');
  assert.deepEqual(remote.map(([, {query, offset, limit}]) => [query, offset, limit]), [
    ['cats', 0, 20], ['cats video', 0, 20]
  ]);
  assert.equal(calls.filter(([name]) => name === 'search_video_suggestions').length, 4);
  assert.equal(timers.size, 0);
  assert.deepEqual(runtimeState.unifiedSuggestions, []);
  await schedule('old search');
  await schedule('new search');
  finishOld();
  await new Promise(setImmediate);
  assert.deepEqual(runtimeState.unifiedSuggestions.map(item => item.title), ['Example new search']);
  assert.equal(searchState.cache.has('old search|0|20'), false);
  scheduleUnifiedSuggestions(context, { value: 'explicit cold query' });
  const beforeSubmit = calls.filter(([, args]) => args.query === 'explicit cold query').length;
  assert.equal(beforeSubmit, 0);
  const immediate = submitUnifiedInput(context, 'explicit cold query');
  void submitUnifiedInput(context, 'explicit cold query');
  await immediate;
  assert.deepEqual(calls.filter(([, args]) => args.query === 'explicit cold query').map(([, args]) => [args.offset, args.limit]), [[0, 20]]);
  assert.deepEqual(runtimeState.unifiedSuggestions.map(item => item.title), ['Example explicit cold query']);
  assert.equal(timers.size, 0);
});


test('single-request search errors are not cached or mistaken for valid empty results', async (t) => {
  let nextTimer = 0;
  const timers = new Map();
  const previous = [globalThis.window, globalThis.document];
  t.after(() => { [globalThis.window, globalThis.document] = previous; searchState.cache.clear(); });
  globalThis.window = {
    setTimeout(callback, delay) { timers.set(++nextTimer, { callback, delay }); return nextTimer; },
    clearTimeout(id) { timers.delete(id); }
  };
  globalThis.document = { querySelector: () => null };
  searchState.cache.clear();
  const invoke = (name, {query, offset}) => {
    if (name !== 'search_video_suggestions_page') return [];
    if (query === 'provider blocked') throw Error('HTTP Error 403: Forbidden; private log path must not render');
    if (query === 'provider timeout') throw Error('Tiempo agotado para la búsqueda multimedia');
    if (query === 'invalid response') return {unexpected: true};
    if (query === 'short successful result') return [{title: 'Found', source_url: 'https://example.test/video'}];
    if (query === 'duplicate titles') return Array.from({length:20}, (_, n) => ({title:'Same title',source_url:'https://example.test/video/'+n}));
    return [];
  };
  const run = async value => {
    scheduleUnifiedSuggestions({invoke}, {value});
    await submitUnifiedInput({invoke}, value);
    assert.equal(runtimeState.unifiedSuggestionBusy, false);
  };
  await run('provider blocked');
  assert.equal(runtimeState.unifiedComponentError, 'El proveedor no permitió completar la búsqueda. Prueba con un enlace directo.');
  assert.equal(searchState.cache.has('provider blocked|0|20'), false);
  await run('provider timeout');
  assert.equal(runtimeState.unifiedComponentError, 'La búsqueda tardó demasiado. Inténtalo de nuevo.');
  await run('invalid response');
  assert.match(runtimeState.unifiedComponentError, /no se pudo completar la búsqueda/i);
  assert.equal(searchState.cache.has('invalid response|0|20'), false);
  await run('valid empty results');
  assert.equal(runtimeState.unifiedComponentError, '');
  assert.equal(searchState.cache.has('valid empty results|0|20'), true);
  await run('short successful result');
  assert.equal(runtimeState.unifiedComponentError, '');
  assert.deepEqual(runtimeState.unifiedSuggestions.map(item => item.title), ['Found']);
  await run('duplicate titles');
  assert.equal(runtimeState.unifiedSuggestions.length, 20);
  assert.deepEqual(runtimeState.unifiedSuggestions.map(item => item.sourceUrl), Array.from({length:20}, (_, n) => 'https://example.test/video/'+n));
});

test('MediaTools installation resumes only the current suggestion query', async (t) => {
  const original = [globalThis.window, globalThis.document];
  t.after(() => { [globalThis.window, globalThis.document] = original; searchState.cache.clear(); });
  globalThis.window = { setTimeout, clearTimeout };
  globalThis.document = { querySelector: () => null };
  for (const changeQuery of [false, true]) {
    const query = changeQuery ? 'old install query' : 'resume install query';
    let finishInstall;
    let installed = false;
    const attempts = [];
    const context = { async invoke(name, args) {
      if (name === 'component_prompt_info') return { localTestPackage: true };
      if (name === 'install_component_from_package') {
        return new Promise(resolve => { finishInstall = () => { installed = true; resolve(true); }; });
      }
      if (name !== 'search_video_suggestions_page') return [];
      attempts.push([args.query, args.offset]);
      if (!installed) throw Error('CDM_MISSING_CAPABILITY:media-extraction');
      return args.offset ? [] : [{ title: args.query, source_url: 'https://example.test/video' }];
    } };
    scheduleUnifiedSuggestions(context, { value: query });
    const request = submitUnifiedInput(context, query);
    await new Promise(setImmediate);
    runtimeState.unifiedComponentPromptResolve?.(true);
    await new Promise(setImmediate);
    assert.equal(typeof finishInstall, 'function');
    if (changeQuery) scheduleUnifiedSuggestions(context, { value: '' });
    finishInstall();
    await request;
    assert.deepEqual(attempts, changeQuery ? [[query, 0]] : [[query, 0], [query, 0]]);
    assert.deepEqual(runtimeState.unifiedSuggestions.map(item => item.title), changeQuery ? [] : [query]);
  }
});

test('speed A/B gives two-page A twice the UI budget and leaves B and stable unchanged', async (t) => {
  const previous = [globalThis.window, globalThis.document];
  t.after(() => { [globalThis.window, globalThis.document] = previous; searchState.cache.clear(); });
  globalThis.document = { querySelector: () => null };
  for (const profile of ['A-anterior', 'B-optimizado', undefined]) {
    let now = 0;
    let nextTimer = 0;
    const timers = new Map();
    globalThis.window = {
      setTimeout(callback, delay) { timers.set(++nextTimer, { callback, at: now + delay, delay }); return nextTimer; },
      clearTimeout(id) { timers.delete(id); }
    };
    const advance = async (target) => {
      for (;;) {
        const next = [...timers].filter(([, timer]) => timer.at <= target).sort((a,b) => a[1].at - b[1].at)[0];
        if (!next) break;
        const [id, timer] = next;
        now = timer.at;
        timers.delete(id);
        timer.callback();
        await new Promise(setImmediate);
      }
      now = target;
    };
    const query = 'synthetic delay ' + (profile || 'stable');
    const duration = profile === 'A-anterior' ? 10000 : 6000;
    const context = {
      getSpeedDemoProfile: () => profile,
      invoke(name) {
        if (name !== 'search_video_suggestions_page') return [];
        return new Promise(resolve => window.setTimeout(() => resolve(
          Array.from({length:20}, (_, i) => ({ title: 'Fixture ' + i, source_url: 'https://example.test/' + i }))
        ), duration));
      }
    };
    scheduleUnifiedSuggestions(context, {value: query});
    const request = submitUnifiedInput(context, query);
    await new Promise(setImmediate);
    assert.ok([...timers.values()].some(timer => timer.delay === (profile === 'A-anterior' ? 14400 : 7200)));
    if (profile === 'A-anterior') {
      await advance(7201);
      assert.equal(runtimeState.unifiedSuggestionBusy, true);
    }
    await advance(duration + 1);
    await request;
    assert.equal(runtimeState.unifiedComponentError, '');
    assert.equal(runtimeState.unifiedSuggestions.length, 20);
    assert.equal(timers.size, 0);
  }
});

test('native resolver timeout is identified without exposing diagnostic text', async (t) => {
  const previous = [globalThis.window, globalThis.document];
  t.after(() => { [globalThis.window, globalThis.document] = previous; searchState.cache.clear(); });
  globalThis.window = { setTimeout, clearTimeout };
  globalThis.document = { querySelector: () => null };
  const query = 'native timeout fixture';
  const context = { invoke(name) {
    if (name === 'search_video_suggestions_page') throw Error('la búsqueda multimedia tardó demasiado y se canceló para evitar una carga infinita');
    return [];
  } };
  scheduleUnifiedSuggestions(context, { value: query });
  await submitUnifiedInput(context, query);
  assert.equal(runtimeState.unifiedComponentError, 'La búsqueda tardó demasiado. Inténtalo de nuevo.');
  assert.equal(searchState.cache.has(query + '|0|20'), false);
});


function bindUnifiedSearchFixture(t, context, value) {
  const original = [globalThis.window, globalThis.document];
  const timers = new Map();
  let timerId = 0;
  globalThis.window = {
    setTimeout(callback, delay) { timers.set(++timerId, { callback, delay }); return timerId; },
    clearTimeout(id) { timers.delete(id); }
  };
  const input = Object.assign(new EventTarget(), { value, focus() {} });
  const clear = new EventTarget();
  const root = Object.assign(new EventTarget(), {
    dataset: {},
    querySelector(selector) {
      if (selector === '[data-dm-unified-input]') return input;
      if (selector === '[data-dm-unified-clear]') return clear;
      return null;
    },
    querySelectorAll() { return []; }
  });
  globalThis.document = Object.assign(new EventTarget(), {
    querySelector(selector) { return selector === '.dm-host' ? root : null; },
    getElementById() { return { replaceChildren() {} }; }
  });
  t.after(() => {
    runtimeState.releaseGlobalShortcuts();
    runtimeState.releaseFloatingMenuClick?.();
    runtimeState.releaseGlobalShortcuts = () => {};
    [globalThis.window, globalThis.document] = original;
    searchState.cache.clear();
    searchState.timer = 0;
  });
  bindDownloadManagerEvents(context);
  return { input, clear, timers };
}

test('clear button cancels the debounce and abandons the active search generation', (t) => {
  const calls = [];
  const context = { invoke(name, args) { calls.push([name, args]); return []; } };
  const { input, clear, timers } = bindUnifiedSearchFixture(t, context, 'clear fixture');
  scheduleUnifiedSuggestions(context, input);
  const generation = runtimeState.unifiedRequestId;
  assert.ok(searchState.timer);
  clear.dispatchEvent(new Event('click'));
  assert.equal(input.value, '');
  assert.equal(searchState.timer, 0, 'clear must remove pending debounce, not merely hide it');
  assert.equal(timers.size, 0);
  assert.equal(runtimeState.unifiedRequestId, generation + 1);
  assert.equal(calls.filter(([name, args]) => name === 'search_video_suggestions' && args.query === '').length, 2);
  assert.equal(runtimeState.unifiedSuggestionBusy, false);
});

test('clear button ignores a provider result delivered after the input is emptied', async (t) => {
  const query = 'pending clear fixture';
  const calls = [];
  let finishSearch;
  const context = { invoke(name, args) {
    calls.push([name, args]);
    if (name !== 'search_video_suggestions_page') return [];
    return new Promise(resolve => { finishSearch = resolve; });
  } };
  const { input, clear, timers } = bindUnifiedSearchFixture(t, context, query);
  scheduleUnifiedSuggestions(context, input);
  const request = submitUnifiedInput(context, query);
  await new Promise(setImmediate);
  assert.equal(typeof finishSearch, 'function');
  clear.dispatchEvent(new Event('click'));
  finishSearch([{ title: query, source_url: 'https://example.test/fixture' }]);
  await request;
  assert.deepEqual(runtimeState.unifiedSuggestions, []);
  assert.equal(searchState.cache.has(query + '|0|20'), false, 'abandoned query must not update the cache');
  assert.equal(runtimeState.unifiedComponentError, '');
  assert.equal(calls.filter(([name, args]) => name === 'search_video_suggestions' && args.query === '').length, 2);
  assert.equal(timers.size, 0);
});

test('forcing the all-downloads view invalidates a pending component install retry', async (t) => {
  const original = [globalThis.window, globalThis.document];
  t.after(() => { [globalThis.window, globalThis.document] = original; searchState.cache.clear(); });
  globalThis.window = { setTimeout, clearTimeout };
  globalThis.document = { querySelector: () => null };
  const query = 'abandoned install fixture';
  let installed = false;
  let finishInstall;
  let searches = 0;
  const calls = [];
  const invoke = async (name, args) => {
    calls.push([name, args]);
    if (name === 'component_prompt_info') return { localTestPackage: true };
    if (name === 'install_component_from_package') return new Promise(resolve => {
      finishInstall = () => { installed = true; resolve(true); };
    });
    if (name !== 'search_video_suggestions_page') return [];
    searches++;
    if (!installed) throw Error('CDM_MISSING_CAPABILITY:media-extraction');
    return [{ title: query, source_url: 'https://example.test/fixture' }];
  };
  scheduleUnifiedSuggestions({ invoke }, { value: query });
  const search = submitUnifiedInput({ invoke }, query);
  await new Promise(setImmediate);
  runtimeState.unifiedComponentPromptResolve?.(true);
  await new Promise(setImmediate);
  assert.equal(typeof finishInstall, 'function');
  const generation = runtimeState.unifiedRequestId;
  forceDownloadManagerAllView({ invoke });
  finishInstall();
  await search;
  assert.equal(searches, 1, 'abandoned search must never retry after install');
  assert.equal(runtimeState.unifiedRequestId, generation + 1);
  assert.equal(runtimeState.unifiedComponentPrompt, null);
  assert.equal(runtimeState.unifiedComponentProgress, null);
  assert.equal(searchState.cache.has(query + '|0|20'), false);
  assert.equal(calls.filter(([name, args]) => name === 'search_video_suggestions' && args.query === '').length, 2);
});

test('clearing manager search state cancels late provider work and does not cache its result', async (t) => {
  const original = [globalThis.window, globalThis.document];
  t.after(() => { [globalThis.window, globalThis.document] = original; searchState.cache.clear(); });
  globalThis.window = { setTimeout, clearTimeout };
  globalThis.document = { querySelector: () => null };
  const query = 'exit preparation fixture';
  let finishSearch;
  const calls = [];
  const invoke = (name, args) => {
    calls.push([name, args]);
    if (name !== 'search_video_suggestions_page') return [];
    return new Promise(resolve => { finishSearch = resolve; });
  };
  scheduleUnifiedSuggestions({ invoke }, { value: query });
  const search = submitUnifiedInput({ invoke }, query);
  await new Promise(setImmediate);
  assert.equal(typeof finishSearch, 'function');
  clearDownloadManagerSearchState({ invoke });
  finishSearch([{ title: query, source_url: 'https://example.test/fixture' }]);
  await search;
  assert.equal(calls.filter(([name, args]) => name === 'search_video_suggestions' && args.query === '').length, 2);
  assert.deepEqual(runtimeState.unifiedSuggestions, []);
  assert.equal(searchState.cache.has(query + '|0|20'), false);
  assert.equal(runtimeState.unifiedSuggestionBusy, false);
});

test('all-downloads reset preserves an independent title-search flight', (t) => {
  const original = [globalThis.window, globalThis.document];
  const previousVideoBusy = runtimeState.videoSearchBusy;
  t.after(() => {
    [globalThis.window, globalThis.document] = original;
    runtimeState.videoSearchBusy = previousVideoBusy;
    searchState.cache.clear();
    searchState.timer = 0;
  });
  globalThis.window = { setTimeout, clearTimeout };
  globalThis.document = { querySelector: () => null };
  const calls = [];
  const invoke = (name, args) => { calls.push([name, args]); return []; };
  scheduleUnifiedSuggestions({ invoke }, { value: 'abandoned suggestion while title search pending' });
  runtimeState.videoSearchBusy = true;
  const generation = runtimeState.unifiedRequestId;
  forceDownloadManagerAllView({ invoke });
  assert.equal(runtimeState.unifiedRequestId, generation + 1);
  assert.equal(searchState.timer, 0);
  assert.equal(runtimeState.videoSearchBusy, true);
  assert.equal(calls.filter(([name, args]) => name === 'search_video_suggestions' && args.query === '').length, 1,
    'the native empty-query command cancels both kinds, so do not issue it while preserving title search');
});

test('remote suggestions retain semantic icons and omit results without a source', async (t) => {
  const original = [globalThis.window, globalThis.document];
  t.after(() => { [globalThis.window, globalThis.document] = original; searchState.cache.clear(); });
  globalThis.window = { setTimeout, clearTimeout };
  globalThis.document = { querySelector: () => null };
  const query = 'semantic fixture';
  const context = { invoke(name) {
    if (name !== 'search_video_suggestions_page') return [];
    return [
      { title: 'Album de prueba', kind: 'playlist', source_url: 'https://example.test/1' },
      { title: 'Lista de reproducción', source_url: 'https://example.test/2' },
      { title: 'Audio de prueba', source_url: 'https://example.test/3' },
      { title: 'Resultado normal', source_url: 'https://example.test/4' },
      'Sin enlace',
      { title: 'Otro sin enlace' }
    ];
  } };
  scheduleUnifiedSuggestions(context, { value: query });
  await submitUnifiedInput(context, query);
  assert.deepEqual(runtimeState.unifiedSuggestions.map(item => item.icon), ['playlist', 'playlist', 'audio', 'video']);
});
