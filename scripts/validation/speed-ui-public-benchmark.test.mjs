import assert from 'node:assert/strict';
import test from 'node:test';
import { summarize,paired,trialExpression,localSocketUrl,isAppTarget } from './speed-ui-public-benchmark.mjs';
test('timing report compares first-visible pairs and only full 20-result completions',()=>{
 const rows=[
  {pair:1,mode:'public',outcome:'ok',count:20,firstVisibleMs:2200,firstTenMs:2200,allReadyMs:4300},
  {pair:1,mode:'optimized',outcome:'ok',count:20,firstVisibleMs:1400,firstTenMs:1400,allReadyMs:1400},
  {pair:2,mode:'public',outcome:'ok',count:18,firstVisibleMs:1900,firstTenMs:1900,allReadyMs:3500},
  {pair:2,mode:'optimized',outcome:'ok',count:20,firstVisibleMs:1500,firstTenMs:1500,allReadyMs:1500},
  {pair:3,mode:'public',outcome:'ui-error',count:0,firstVisibleMs:null,allReadyMs:null},
  {pair:3,mode:'optimized',outcome:'ok',count:20,firstVisibleMs:1300,allReadyMs:1300},
  {pair:4,mode:'public',outcome:'ok',count:20,firstVisibleMs:null,allReadyMs:1000},
  {pair:4,mode:'optimized',outcome:'ok',count:20,firstVisibleMs:1000,allReadyMs:1000}
 ];
 const result=paired(rows);
 assert.equal(result.successfulPairs,2);
 assert.equal(result.firstVisibleDeltaMedianMs,-600);
 assert.equal(result.allTwentyDeltaMedianMs,-2900);
 assert.equal(summarize(rows).public.successes,2);
 assert.equal(result.samples[1].allTwentyDeltaMs,null);
});
test('real DOM trial only enters search input and reads numeric UI readiness; no media action',()=>{
 const script=trialExpression('NASA test fixture');
 assert.match(script,/data-dm-unified-input/);
 assert.match(script,/data-dm-suggestion-index/);
 assert.match(script,/dm-suggestion-refresh/);
 assert.match(script,/firstVisibleMs/);
 assert.doesNotMatch(script,/queue_|\.click\(|analyze_media|download_media|open_external|play\(/);
});

test('only the actual local Tauri target and exact loopback socket port are accepted',()=>{
 assert.equal(isAppTarget({type:'page',url:'http://tauri.localhost/index.html'}),true);
 assert.equal(isAppTarget({type:'webview',url:'tauri://localhost/index.html'}),true);
 assert.equal(isAppTarget({type:'page',url:'https://tauri.localhost.evil.example/'}),false);
 assert.equal(isAppTarget({type:'page',url:'about:blank'}),false);
 assert.equal(isAppTarget({type:'service_worker',url:'http://tauri.localhost/'}),false);
 assert.equal(localSocketUrl('ws://localhost:49381/devtools/page/ABC123',49381),'ws://127.0.0.1:49381/devtools/page/ABC123');
 assert.throws(()=>localSocketUrl('ws://localhost:49382/devtools/page/X',49381));
 assert.throws(()=>localSocketUrl('ws://evil.example:49381/devtools/page/X',49381));
 assert.throws(()=>localSocketUrl('ws://127.0.0.1:49381/other',49381));
});
