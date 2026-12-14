import assert from 'node:assert/strict';
import test from 'node:test';
import { scheduleUnifiedSuggestions, submitUnifiedInput } from '../../app-ui/download-manager/search.js';
import { runtimeState, searchState } from '../../app-ui/download-manager/state.js';

test('search partitions cached results by exact query, clears timers and cancels once per input', async (t) => {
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
  assert.deepEqual(remote.map(([, {query, offset}]) => [query, offset]), [
    ['cats', 0], ['cats', 10], ['cats video', 0], ['cats video', 10]
  ]);
  assert.equal(calls.filter(([name]) => name === 'search_video_suggestions').length, 4);
  assert.equal(timers.size, 0);
  assert.deepEqual(runtimeState.unifiedSuggestions, []);
  await schedule('old search');
  await schedule('new search');
  finishOld();
  await new Promise(setImmediate);
  assert.deepEqual(runtimeState.unifiedSuggestions.map(item => item.title), ['Example new search']);
  assert.equal(searchState.cache.has('old search|0|10'), false);
  scheduleUnifiedSuggestions(context, { value: 'explicit cold query' });
  const beforeSubmit = calls.filter(([, args]) => args.query === 'explicit cold query').length;
  assert.equal(beforeSubmit, 0);
  const immediate = submitUnifiedInput(context, 'explicit cold query');
  void submitUnifiedInput(context, 'explicit cold query');
  await immediate;
  assert.deepEqual(calls.filter(([, args]) => args.query === 'explicit cold query').map(([, args]) => args.offset), [0, 10]);
  assert.deepEqual(runtimeState.unifiedSuggestions.map(item => item.title), ['Example explicit cold query']);
  assert.equal(timers.size, 0);
});
