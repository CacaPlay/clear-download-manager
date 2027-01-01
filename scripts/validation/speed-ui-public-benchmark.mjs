/** Disposable Windows runner only. Use actual packaged WebView2 and real
 * metadata-only search. No media playback/download, no user data, no raw
 * provider text or returned result titles/URLs in the numeric report. */
import { spawn, spawnSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const PUBLIC_SHA = '81e94744369120d30c7c209f42c8bb125c344def6935dbbf6cfc2360633ef623';
const EXPECTED = {
  'yt-dlp.exe': '66674953fe251b89f4d08c5f0e35e0728679bd67ab3d7d05c0562af101dd3e7a',
  'deno.exe': '924397800533d3eb0ed0c889b20ad70e18b970d93acd8135bc043f425e528266',
  'ffmpeg.exe': 'e88ac9e6896275df773cde74e48a88312c3c76814956682440a0f8e52c35b74f',
  'ffprobe.exe': '787482513fe1031d2b8ec400aae34204f6f18d1ea9cc27d8b0643e5d3772c6c3',
};
// Metadata-only educational topics, not media files or copyrighted songs.
const QUERIES = ['NASA Hubble public domain images', 'NASA Apollo archive film', 'National Park Service geology', 'USGS earthquake education', 'NOAA ocean science', 'NASA James Webb telescope'];
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const median = values => {
  const sorted = [...values].sort((a,b) => a-b);
  const center = Math.floor(sorted.length/2);
  return sorted.length ? (sorted.length%2 ? sorted[center] : (sorted[center-1]+sorted[center])/2) : null;
};
function summarize(rows) {
  return Object.fromEntries(['public','optimized'].map(mode => {
    const all = rows.filter(row => row.mode === mode);
    const valid = all.filter(row => row.outcome === 'ok' && row.count > 0 && Number.isFinite(row.firstVisibleMs));
    return [mode, {attempts: all.length, successes: valid.length,
      firstVisibleMedianMs: median(valid.map(row => row.firstVisibleMs).filter(Number.isFinite)),
      firstTenMedianMs: median(valid.map(row => row.firstTenMs).filter(Number.isFinite)),
      allReadyMedianMs: median(valid.map(row => row.allReadyMs).filter(Number.isFinite)),
      twentyResultTrials: valid.filter(row => row.count === 20).length}];
  }));
}
function paired(rows) {
  const pairs = [];
  for (let i=1;i<=QUERIES.length;i++) {
    const a=rows.find(r=>r.pair===i&&r.mode==='public');
    const b=rows.find(r=>r.pair===i&&r.mode==='optimized');
    if (!a||!b||a.outcome!=='ok'||b.outcome!=='ok'||!Number.isFinite(a.firstVisibleMs)||!Number.isFinite(b.firstVisibleMs)) continue;
    pairs.push({pair:i, firstVisibleDeltaMs: b.firstVisibleMs-a.firstVisibleMs,
      // Only compare complete-set latency when exactly 20 were visible in both.
      allTwentyDeltaMs:a.count===20&&b.count===20&&Number.isFinite(a.allReadyMs)&&Number.isFinite(b.allReadyMs)?b.allReadyMs-a.allReadyMs:null});
  }
  return {successfulPairs:pairs.length, samples:pairs,
    firstVisibleDeltaMedianMs:median(pairs.map(x=>x.firstVisibleDeltaMs)),
    allTwentyDeltaMedianMs:median(pairs.map(x=>x.allTwentyDeltaMs).filter(Number.isFinite))};
}
function connectSocket(url) {
  return new Promise((resolve,reject) => {
    const parsed = new URL(url);
    if (!['127.0.0.1','localhost'].includes(parsed.hostname) || parsed.protocol !== 'ws:') return reject(Error('nonlocal-cdp'));
    const ws=new WebSocket(url);
    const timer=setTimeout(()=>{ws.close();reject(Error('cdp-connect-timeout'));},5000);
    ws.addEventListener('open',()=>{clearTimeout(timer);resolve(ws);},{once:true});
    ws.addEventListener('error',()=>{clearTimeout(timer);reject(Error('cdp-connect-failed'));},{once:true});
  });
}
async function target(port, child) {
  const deadline=Date.now()+35000;
  while(Date.now()<deadline && child.exitCode===null) {
    try {
      const pages=await (await fetch('http://127.0.0.1:'+port+'/json/list',{signal:AbortSignal.timeout(1500)})).json();
      const page=pages.find(x=>x.type==='page' && /^https?:\/\/tauri\.localhost(?:[/:]|$)/.test(x.url));
      if (page) return await connectSocket(page.webSocketDebuggerUrl);
    } catch {}
    await sleep(250);
  }
  throw Error('packaged-webview-unavailable');
}
let messageId=0;
function evaluate(ws, expression, ms=30000) {
  return new Promise((resolve,reject)=>{
    const id=++messageId;
    const cleanup=()=>{clearTimeout(timer);ws.removeEventListener('message',handler);};
    const handler=event=>{
      const message=JSON.parse(event.data);
      if(message.id!==id)return;
      cleanup();
      if(message.error || message.result?.exceptionDetails)reject(Error('evaluation-failed'));
      else resolve(message.result?.result?.value);
    };
    const timer=setTimeout(()=>{cleanup();reject(Error('evaluation-timeout'));},ms);
    ws.addEventListener('message',handler);
    ws.send(JSON.stringify({id,method:'Runtime.evaluate',params:{expression,awaitPromise:true,returnByValue:true}}));
  });
}
function terminate(child) {
  if(child.exitCode===null && child.pid) spawnSync('taskkill.exe',['/PID',String(child.pid),'/T','/F'],{stdio:'ignore',windowsHide:true,timeout:10000});
}
function isolatedEnvironment(mode, root, kit, inputs) {
  const common={...process.env,WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-address=127.0.0.1 --remote-debugging-port='+ (mode==='public'?49381:49382),
    WEBVIEW2_USER_DATA_FOLDER:join(root,mode,'WebView2'),
    CDM_DATA_DIR:join(root,mode,'data'), CDM_DOWNLOADS_DIR:join(root,mode,'downloads')};
  delete common.CDM_MEDIA_E2E_RUNTIME_DIR;
  delete common.CDM_MEDIA_E2E_ACCEPTANCE;
  delete common.CDM_QA_FOLDER_PROOF;
  delete common.CDM_QA_FOLDER_PACKAGE;
  delete common.CDM_QA_FOLDER_ROLLBACK;
  delete common.CDM_SPEED_PROFILE;
  delete common.CDM_SPEED_FOLDER_PACKAGE;
  delete common.CDM_SPEED_FOLDER_PROOF;
  delete common.CDM_SPEED_BASELINE_PACKAGE;
  if(mode==='optimized') Object.assign(common,{CDM_SPEED_PROFILE:'optimized',
    CDM_SPEED_FOLDER_PROOF:join(kit,'speed-folder-proof.json'),CDM_SPEED_FOLDER_PACKAGE:join(inputs,'speed-folder.cdmcomponent')});
  return common;
}
async function withApp(mode, conf, action) {
  const port=mode==='public'?49381:49382;
  const exe=mode==='public'?conf.publicExe:join(conf.kit,'ClearDownloadManagerSpeedDemo.exe');
  const env=isolatedEnvironment(mode,conf.root,conf.kit,conf.inputs);
  for(const folder of [env.WEBVIEW2_USER_DATA_FOLDER,env.CDM_DATA_DIR,env.CDM_DOWNLOADS_DIR])mkdirSync(folder,{recursive:true});
  // No reuse of a debugger unexpectedly listening on our reserved endpoint.
  let portInUse=false;
  try { await fetch('http://127.0.0.1:'+port+'/json/list',{signal:AbortSignal.timeout(1000)});portInUse=true; }catch{}
  if(portInUse)throw Error('unexpected-cdp-listener');
  const child=spawn(exe,[],{cwd:dirname(exe),env,stdio:'ignore',windowsHide:false});
  child.on('error',()=>{}); // target timeout reports bounded failure
  let ws;
  try {
    ws=await target(port,child);
    const ready=await evaluate(ws,`(async()=>{const stop=Date.now()+30000;
      while(Date.now()<stop){
        if(document.querySelector('[data-dm-unified-input]') && window.__TAURI_INTERNALS__?.invoke) return true;
        await new Promise(r=>setTimeout(r,100));
      }return false;})()`,35000);
    if(!ready)throw Error('main-ui-not-ready');
    // Existing real-runtime gate gives startup snapshot time to reconcile.
    await sleep(12000);
    const version=await evaluate(ws,`window.__TAURI_INTERNALS__.invoke('runtime_status').then(s=>({version:s.version,speedProfile:s.speed_demo_profile||null}))`);
    if(version?.version!=='1.1.6'||(mode==='optimized'&&version.speedProfile!=='B-optimizado')||(mode==='public'&&version.speedProfile!==null))throw Error('unexpected-build-or-profile');
    return await action(ws);
  } finally { if(ws)ws.close();terminate(child);await sleep(1200); }
}
async function installPublic(ws) {
  // Real production application's built-in signed-catalog path, in CI only.
  const result=await evaluate(ws,`(async()=>{
    const invoke=(command,args={})=>window.__TAURI_INTERNALS__.invoke(command,args);
    const expected=${JSON.stringify(EXPECTED)};
    let status=(await invoke('list_components')).find(x=>x.id==='media-tools');
    if(!['installed','update-available'].includes(status?.state)){
      await invoke('refresh_component_catalog');
      status=await invoke('install_component_from_catalog',{id:'media-tools'});
    }
    const f=status?.manifest?.files||[];
    return {version:status?.version||null,ready:['installed','update-available'].includes(status?.state),
      exactPins:f.length===4&&f.every(x=>expected[x.name]===x.sha256),
      ytDlp:f.find(x=>x.name==='yt-dlp.exe')?.version||null};
  })()`,180000);
  if(!result?.ready||!result.exactPins||result.version!=='1.0.1'||result.ytDlp!=='2026.08.19')throw Error('public-runtime-pin-mismatch');
  return result;
}
function trialExpression(query) {
  return `(async()=>{
    const input=document.querySelector('[data-dm-unified-input]');
    if(!input)return{outcome:'input-missing'};
    input.focus(); input.value=''; input.dispatchEvent(new Event('input',{bubbles:true}));
    await new Promise(r=>setTimeout(r,150));
    const active=document.querySelector('[data-dm-unified-input]');
    if(!active)return{outcome:'input-missing'};
    const start=performance.now();
    active.focus(); active.value=${JSON.stringify(query)};
    active.dispatchEvent(new Event('input',{bubbles:true}));
    let firstVisibleMs=null,firstTenMs=null,firstThumbnailMs=null,count=0,allReadyMs=null;
    let outcome='ui-timeout';
    while(performance.now()-start<22000){
      const panel=document.querySelector('#dm-unified-suggestion-list');
      if(panel){
        const rows=[...panel.querySelectorAll('[data-dm-suggestion-index]')];
        count=rows.length;
        const visible=rows.some(row=>row.getBoundingClientRect().width>0 && row.getBoundingClientRect().height>0);
        const elapsed=Math.round(performance.now()-start);
        if(visible&&firstVisibleMs===null)firstVisibleMs=elapsed;
        if(visible&&count>=10&&firstTenMs===null)firstTenMs=elapsed;
        if(firstThumbnailMs===null&&rows.some(r=>{const im=r.querySelector('img');return im?.complete&&im.naturalWidth>0;}))firstThumbnailMs=elapsed;
        if(!panel.querySelector('.dm-suggestion-refresh')){
          if(panel.querySelector('.dm-unified-component-state')){outcome='ui-error';break;}
          if(count>0||panel.querySelector('.dm-suggestion-empty')){
            allReadyMs=elapsed;outcome=count>0?'ok':'empty';break;
          }
        }
      }
      await new Promise(r=>setTimeout(r,25));
    }
    return {outcome,firstVisibleMs,firstTenMs,firstThumbnailMs,allReadyMs,count,visibleDocument:document.visibilityState==='visible'};
  })()`;
}
export { summarize, paired, trialExpression };
async function main() {
  if(process.platform!=='win32'||process.env.CI!=='true'||!process.env.RUNNER_TEMP)throw Error('disposable-windows-ci-only');
  const reportPath=resolve(process.env.CDM_SPEED_UI_REPORT);
  const conf={root:join(process.env.RUNNER_TEMP,'cdm-real-ui-perf'),kit:resolve(process.env.CDM_SPEED_KIT),
    inputs:resolve(process.env.CDM_SPEED_INPUTS),publicExe:resolve(process.env.CDM_PUBLIC_EXE)};
  const report={schemaVersion:1,comparison:'actual-public-v1.1.6-vs-release-optimized-QA',
    publicInstallerSha256:PUBLIC_SHA,method:'real packaged WebView2 DOM, metadata-only, 25ms polling; DOM-visible not display pixel timing',publicRuntime:null,rows:[],status:'inconclusive'};
  let publicReady=false;
  if(existsSync(conf.publicExe)) {
    try { report.publicRuntime=await withApp('public',conf,installPublic);publicReady=true; }
    catch {report.publicSetup='unavailable-or-pin-mismatch';}
  }else report.publicSetup='installer-unavailable';
  for(let i=0;i<QUERIES.length;i++){
    const modes=i%2?['optimized','public']:['public','optimized'];
    for(const mode of modes){
      if(mode==='public'&&!publicReady)continue;
      let r;
      try {r=await withApp(mode,conf,ws=>evaluate(ws,trialExpression(QUERIES[i]),30000));}
      catch {r={outcome:'qa-infrastructure-error',count:0};}
      // Strict numeric and categorical fields only; never save provider output.
      const allowed=['ok','ui-timeout','ui-error','empty','input-missing','qa-infrastructure-error'];
      const row={mode,pair:i+1,outcome:allowed.includes(r?.outcome)?r.outcome:'qa-infrastructure-error',
        count:Number.isInteger(r?.count)&&r.count>=0&&r.count<=20?r.count:0};
      for(const field of ['firstVisibleMs','firstTenMs','firstThumbnailMs','allReadyMs'])row[field]=Number.isFinite(r?.[field])?r[field]:null;
      if(r?.visibleDocument===false || (row.outcome==='ok'&&!Number.isFinite(row.firstVisibleMs)))row.outcome='qa-infrastructure-error';
      report.rows.push(row);
      console.log(JSON.stringify(row));
    }
  }
  report.summary=summarize(report.rows);
  report.paired=paired(report.rows);
  if(report.paired.successfulPairs===6)report.status='measured';
  // QA timings are already privacy-safe and capped. Copy allowlisted numeric
  // fields only; no app database, screenshots, provider results or raw paths.
  try {
    const receipt=JSON.parse(readFileSync(join(conf.kit,'speed-proof-receipt.json'),'utf8'));
    const profile=join(process.env.APPDATA,'lat.cacaplay.cleardownloadmanager.qa.speed','ab-'+receipt.fixturePublicKeySha256.slice(0,16),'B-optimizado');
    const path=join(profile,'search-timings.jsonl');
    if(existsSync(path))report.optimizedNativeTimings=readFileSync(path,'utf8').trim().split(/\r?\n/).filter(Boolean).map(line=>{
      const v=JSON.parse(line);return Object.fromEntries(['event','stage','searchId','processId','attempt','elapsedMs','providerCalls','resultCount','cached','outcome'].filter(key=>Object.hasOwn(v,key)).map(key=>[key,v[key]]));
    });
  }catch{}
  writeFileSync(reportPath,JSON.stringify(report,null,2));
  console.log(JSON.stringify({status:report.status,summary:report.summary,paired:report.paired}));
}
if(process.argv[1] && resolve(process.argv[1])===resolve(fileURLToPath(import.meta.url))) {
  main().catch(()=>{console.error('Real UI benchmark infrastructure failed (no provider detail logged).');process.exitCode=1;});
}
