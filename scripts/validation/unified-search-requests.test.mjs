import assert from 'node:assert/strict';
import test from 'node:test';
import { scheduleUnifiedSuggestions, submitUnifiedInput } from '../../app-ui/download-manager/search.js';
import { runtimeState, searchState } from '../../app-ui/download-manager/state.js';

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
