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
// A page endpoint may advertise localhost even if the debug listener is
// IPv4-only. Normalize to the exact loopback port already probed, never
// follow a remote or different-port debugger URL.
function localSocketUrl(url,port) {
  const parsed=new URL(url);
  if(!['127.0.0.1','localhost','[::1]'].includes(parsed.hostname)||parsed.protocol!=='ws:'||Number(parsed.port)!==port||!/^\/devtools\/page\/[A-Za-z0-9_-]+$/.test(parsed.pathname)||parsed.search||parsed.hash||parsed.username||parsed.password)throw Error('cdp-nonlocal-socket');
  parsed.hostname='127.0.0.1';
  return parsed.href;
}
function isAppTarget(entry) {
  try {
    const u=new URL(entry.url);
    return ['page','webview'].includes(entry.type)
      && ((['http:','https:'].includes(u.protocol)&&u.hostname==='tauri.localhost')
        || (u.protocol==='tauri:'&&u.hostname==='localhost'));
  }catch{return false;}
}
function connectSocket(url,port) {
  return new Promise((resolve,reject) => {
    const ws=new WebSocket(localSocketUrl(url,port));
    const timer=setTimeout(()=>{ws.close();reject(Error('cdp-connect-timeout'));},5000);
    ws.addEventListener('open',()=>{clearTimeout(timer);resolve(ws);},{once:true});
    ws.addEventListener('error',()=>{clearTimeout(timer);reject(Error('cdp-connect-failed'));},{once:true});
  });
}
async function target(port, child, diagnostics) {
  const deadline=Date.now()+20000;
  diagnostics.cdp='endpoint-unreachable';
  while(Date.now()<deadline && child.exitCode===null) {
    try {
      const response=await fetch('http://127.0.0.1:'+port+'/json/list',{signal:AbortSignal.timeout(1000)});
      diagnostics.httpStatus=response.status;
      if(!response.ok){diagnostics.cdp='endpoint-http-error';await sleep(250);continue;}
      const pages=await response.json();
      if(!Array.isArray(pages)){diagnostics.cdp='endpoint-invalid-list';await sleep(250);continue;}
      const local=pages.filter(isAppTarget);
      diagnostics.pageCount=pages.filter(x=>['page','webview'].includes(x.type)).length;
      diagnostics.localAppTargets=local.length;
      diagnostics.blankTargets=pages.filter(x=>x.url==='about:blank').length;
      diagnostics.otherTargets=Math.max(0,diagnostics.pageCount-local.length-diagnostics.blankTargets);
      if(!local.length)diagnostics.cdp='app-target-missing';
      else {
        // The first endpoint may be temporarily stale while WebView navigates.
        try {
          const socket=await connectSocket(local[0].webSocketDebuggerUrl,port);
          diagnostics.cdp='connected';
          return socket;
        }catch(error){
          diagnostics.cdp=['cdp-nonlocal-socket','cdp-connect-timeout','cdp-connect-failed'].includes(error.message)?error.message:'cdp-connect-failed';
        }
      }
    }catch{
      if(diagnostics.httpStatus)diagnostics.cdp='endpoint-read-failed';
    }
    await sleep(250);
  }
  if(child.exitCode!==null){diagnostics.cdp='app-exited';diagnostics.exitCode=child.exitCode;}
  throw Error(diagnostics.cdp);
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
  const common={...process.env,WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-port='+ (mode==='public'?49381:49382),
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
async function withApp(mode, conf, action, diagnostics={}, {allowUia=false, uiaOnly=false}={}) {
  const port=mode==='public'?49381:49382;
  const exe=mode==='public'?conf.publicExe:join(conf.kit,'ClearDownloadManagerSpeedDemo.exe');
  const env=isolatedEnvironment(mode,conf.root,conf.kit,conf.inputs);
  if(uiaOnly)env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--force-renderer-accessibility';
  for(const folder of [env.WEBVIEW2_USER_DATA_FOLDER,env.CDM_DATA_DIR,env.CDM_DOWNLOADS_DIR])mkdirSync(folder,{recursive:true});
  // No reuse of a debugger unexpectedly listening on our reserved endpoint.
  let portInUse=false;
  try { await fetch('http://127.0.0.1:'+port+'/json/list',{signal:AbortSignal.timeout(1000)});portInUse=true; }catch{}
  if(portInUse&&!uiaOnly)throw Error('unexpected-cdp-listener');
  const child=spawn(exe,[],{cwd:dirname(exe),env,stdio:'ignore',windowsHide:false});
  child.on('error',()=>{}); // target timeout reports bounded failure
  let ws;
  try {
    if(uiaOnly){
      await sleep(12000);
      diagnostics.uia=await nativeUia(child.pid,port,'Probe');
      if(!diagnostics.uia.inputReady)throw Error('uia-input-unavailable');
      return await action({transport:'uia',pid:child.pid,port});
    }
    try { ws=await target(port,child,diagnostics); }
    catch(error){
      diagnostics.native=nativeProcessProbe(child.pid,port);
      diagnostics.uia=await nativeUia(child.pid,port,'Probe');
      if(allowUia&&diagnostics.uia.inputReady)return await action({transport:'uia',pid:child.pid,port});
      throw error;
    }
    const ready=await evaluate(ws,`(async()=>{const stop=Date.now()+30000;
      while(Date.now()<stop){
        if(document.querySelector('[data-dm-unified-input]') && window.__TAURI_INTERNALS__?.invoke) return true;
        await new Promise(r=>setTimeout(r,100));
      }return false;})()`,35000);
    if(!ready){diagnostics.cdp='main-ui-not-ready';throw Error('main-ui-not-ready');}
    // Existing real-runtime gate gives startup snapshot time to reconcile.
    await sleep(12000);
    const version=await evaluate(ws,`window.__TAURI_INTERNALS__.invoke('runtime_status').then(s=>({version:s.version,speedProfile:s.speed_demo_profile||null}))`);
    if(version?.version!=='1.1.6'||(mode==='optimized'&&version.speedProfile!=='B-optimizado')||(mode==='public'&&version.speedProfile!==null))throw Error('unexpected-build-or-profile');
    diagnostics.cdp='main-ui-ready';
    return await action({transport:'cdp',ws});
  } finally { if(ws)ws.close();terminate(child);await sleep(1200); }
}
// Independent Win32/process/port probe: preserve the evidence even when
// the accessibility provider itself is unresponsive.
function nativeProcessProbe(pid,port) {
  if(!Number.isInteger(pid)||pid<=0)return {outcome:'native-no-process'};
  const command=`$ErrorActionPreference='SilentlyContinue'
    $p=Get-Process -Id ${pid}; $all=@(Get-CimInstance Win32_Process)
    $desc=@(${pid});for($i=0;$i -lt 5;$i++){
      $next=@($all|Where-Object {$desc -contains [int]$_.ParentProcessId}|ForEach-Object {[int]$_.ProcessId})
      $old=$desc.Count;$desc=@(($desc+$next)|Sort-Object -Unique);if($desc.Count -eq $old){break}
    }
    $web=@($all|Where-Object {$desc -contains [int]$_.ProcessId -and $_.Name -eq 'msedgewebview2.exe'})
    $flag=@($web|Where-Object {$_.CommandLine -match ('--remote-debugging-port[= ]'+${port}+'(?:\\s|$)')})
    $listeners=@(Get-NetTCPConnection -LocalPort ${port} -State Listen)
    $endpoint=$false;try{$r=Invoke-WebRequest -UseBasicParsing -Uri 'http://127.0.0.1:${port}/json/list' -TimeoutSec 3;$endpoint=$r.StatusCode -eq 200}catch{}
    ConvertTo-Json -Compress @{outcome='native-probed';mainWindowPresent=[bool]($p -and $p.MainWindowHandle -ne [IntPtr]::Zero);webviewDescendants=$web.Count;debugFlagInDescendant=($flag.Count -gt 0);portListening=($listeners.Count -gt 0);loopbackV4=(@($listeners|Where-Object {$_.LocalAddress -eq '127.0.0.1'}).Count -gt 0);loopbackV6=(@($listeners|Where-Object {$_.LocalAddress -eq '::1'}).Count -gt 0);powershellHttpReachable=[bool]$endpoint}`;
  const run=spawnSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',command],{encoding:'utf8',windowsHide:true,timeout:15000,maxBuffer:65536});
  try{return JSON.parse(run.stdout.trim());}catch{return {outcome:'native-probe-failed'};}
}
const UIA_SCRIPT=fileURLToPath(new URL('./speed-ui-uia.ps1',import.meta.url));
function nativeUia(pid,port,mode,query='') {
  if(!Number.isInteger(pid)||pid<=0)return {outcome:'uia-no-process',inputReady:false};
  const args=['-STA','-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',UIA_SCRIPT,'-AppPid',String(pid),'-DebugPort',String(port),'-Mode',mode];
  if(mode!=='Probe')args.push('-Query',query);
  const run=spawnSync('powershell.exe',args,{
    encoding:'utf8',windowsHide:true,timeout:mode==='Provision'?190000:35000,maxBuffer:65536,
  });
  if(run.status!==0||!run.stdout)return {outcome:'uia-probe-failed',inputReady:false};
  try {
    const value=JSON.parse(run.stdout.trim());
    // The helper outputs booleans/numeric fields and fixed outcomes, never names.
    return value;
  }catch{return {outcome:'uia-report-invalid',inputReady:false};}
}
async function measureTrial(connection,query) {
  if(connection.transport==='uia')return nativeUia(connection.pid,connection.port,'Trial',query);
  return evaluate(connection.ws,trialExpression(query),30000);
}
async function installPublic(ws) {
  // Real production application's built-in signed-catalog path, in CI only.
  const result=await evaluate(ws,`(async()=>{
    const invoke=(command,args={})=>window.__TAURI_INTERNALS__.invoke(command,args);
    const expected=${JSON.stringify(EXPECTED)};
    let status;
    try{status=(await invoke('list_components')).find(x=>x.id==='media-tools');}catch{return {failure:'public-component-status-failed'};}
    if(!['installed','update-available'].includes(status?.state)){
      try{await invoke('refresh_component_catalog');}catch{return {failure:'public-catalog-refresh-failed'};}
      try{status=await invoke('install_component_from_catalog',{id:'media-tools'});}catch{return {failure:'public-catalog-install-failed'};}
    }
    const f=status?.manifest?.files||[];
    return {version:status?.version||null,ready:['installed','update-available'].includes(status?.state),
      exactPins:f.length===4&&f.every(x=>expected[x.name]===x.sha256),
      ytDlp:f.find(x=>x.name==='yt-dlp.exe')?.version||null};
  })()`,180000);
  if(['public-component-status-failed','public-catalog-refresh-failed','public-catalog-install-failed'].includes(result?.failure))throw Error(result.failure);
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
export { summarize, paired, trialExpression, localSocketUrl, isAppTarget };
async function main() {
  if(process.platform!=='win32'||process.env.CI!=='true'||!process.env.RUNNER_TEMP)throw Error('disposable-windows-ci-only');
  const reportPath=resolve(process.env.CDM_SPEED_UI_REPORT);
  const conf={root:join(process.env.RUNNER_TEMP,'cdm-real-ui-perf'),kit:resolve(process.env.CDM_SPEED_KIT),
    inputs:resolve(process.env.CDM_SPEED_INPUTS),publicExe:resolve(process.env.CDM_PUBLIC_EXE)};
  const report={schemaVersion:1,comparison:'actual-public-v1.1.6-vs-release-optimized-QA',
    publicInstallerSha256:PUBLIC_SHA,method:'real packaged WebView2 DOM, metadata-only, 25ms polling; DOM-visible not display pixel timing',publicRuntime:null,rows:[],status:'inconclusive'};
  if(process.env.CDM_UIA_NEGATIVE_CONTROL==='1'){
    const diagnostics={};
    let result;
    try{result=await withApp('public',conf,c=>measureTrial(c,'NASA public domain archive'),diagnostics,{uiaOnly:true});}
    catch{result={outcome:'qa-infrastructure-error',count:0};}
    const negativePassed=['ui-error','ui-component-required'].includes(result?.outcome)
      && result?.inputAccepted===true && result.count===0;
    const negative={status:negativePassed?'rejected-corrupt-runtime':'inconclusive',negativePassed,
      outcome:result?.outcome||'qa-infrastructure-error',inputAccepted:result?.inputAccepted===true,
      count:Number.isInteger(result?.count)?result.count:0,diagnostics};
    writeFileSync(reportPath,JSON.stringify(negative,null,2));
    console.log(JSON.stringify(negative));
    return;
  }
  report.smokes={};
  const modes=['public','optimized'];
  const uiaOnly=process.env.CDM_UIA_ONLY==='1';
  for(const mode of modes){
    const diag={};
    if(mode==='public'&&!existsSync(conf.publicExe)){
      report.smokes[mode]={status:'installer-unavailable'};
      continue;
    }
    try {
      const smoke=await withApp(mode,conf,async connection=>{
        if(connection.transport==='cdp'){
          // Read-only startup smoke first; public signed-catalog provisioning
          // is separate so infrastructure failures are not provider failures.
          if(mode==='public') report.publicRuntime=await installPublic(connection.ws);
          return {status:'ready',transport:'cdp'};
        }
        if(uiaOnly&&mode==='public'){
          const setup=nativeUia(connection.pid,connection.port,'Provision','NASA public domain archive');
          if(!setup.ready||!setup.exactPins||setup.version!=='1.0.1'||setup.ytDlp!=='2026.08.19')throw Error('public-runtime-pin-mismatch');
          report.publicRuntime={version:setup.version,ready:setup.ready,exactPins:setup.exactPins,ytDlp:setup.ytDlp};
        }
        return {status:uiaOnly?'ready':'probe-ready',transport:'uia'};
      },diag,{allowUia:true,uiaOnly});
      report.smokes[mode]={...diag,...smoke};
    }catch(error){
      const known=['unexpected-cdp-listener','main-ui-not-ready','unexpected-build-or-profile','public-runtime-pin-mismatch','public-component-status-failed','public-catalog-refresh-failed','public-catalog-install-failed','evaluation-failed','evaluation-timeout','endpoint-unreachable','endpoint-http-error','endpoint-invalid-list','app-target-missing','cdp-nonlocal-socket','cdp-connect-timeout','cdp-connect-failed','endpoint-read-failed','app-exited','uia-input-unavailable'];
      report.smokes[mode]={...diag,status:'failed',reason:known.includes(error.message)?error.message:'setup-or-provisioning-error'};
    }
    console.log(JSON.stringify({mode,smoke:report.smokes[mode]}));
  }
  // Never compare different observation paths. If one release WebView refuses
  // CDP, try UIA for both, after one accessibility smoke each. No blind repeats.
  let transport=null;
  if(uiaOnly&&modes.every(m=>report.smokes[m]?.status==='ready'&&report.smokes[m]?.transport==='uia')){
    transport='uia';
  }else if(modes.every(m=>report.smokes[m]?.status==='ready'&&report.smokes[m]?.transport==='cdp')){
    transport='cdp';
  }else if(!uiaOnly&&modes.every(m=>['ready','probe-ready'].includes(report.smokes[m]?.status)||report.smokes[m]?.uia?.mainWindowPresent||report.smokes[m]?.native?.mainWindowPresent)){
    report.uiaSmokes={};
    for(const mode of modes){
      const diag={};
      try {
        const r=await withApp(mode,conf,connection=>{
          if(mode==='public'){
            const setup=nativeUia(connection.pid,connection.port,'Provision','NASA public domain archive');
            if(!setup.ready||!setup.exactPins||setup.version!=='1.0.1'||setup.ytDlp!=='2026.08.19')throw Error('public-runtime-pin-mismatch');
            report.publicRuntime={version:setup.version,ready:setup.ready,exactPins:setup.exactPins,ytDlp:setup.ytDlp};
          }
          return {status:'ready'};
        },diag,{uiaOnly:true});
        report.uiaSmokes[mode]={...diag,...r};
      }catch{report.uiaSmokes[mode]={...diag,status:'failed'};}
      console.log(JSON.stringify({mode,uiaSmoke:report.uiaSmokes[mode]}));
    }
    if(modes.every(m=>report.uiaSmokes[m]?.status==='ready'))transport='uia';
  }
  report.transport=transport;
  if(transport==='uia')report.method='real native UI Automation accessibility tree, metadata-only, 50ms polling plus UIA overhead; observed UI elements not display pixel timing';
  if(transport){
    let infrastructureFailure=false;
    for(let i=0;i<QUERIES.length&&!infrastructureFailure;i++){
      const order=i%2?['optimized','public']:['public','optimized'];
      for(const mode of order){
        let r;
        const diag={};
        try{r=await withApp(mode,conf,c=>measureTrial(c,QUERIES[i]),diag,{uiaOnly:transport==='uia'});}
        catch{r={outcome:'qa-infrastructure-error',count:0};}
        const allowed=['ok','ui-timeout','ui-error','ui-component-required','empty','input-missing','qa-infrastructure-error'];
        const row={mode,pair:i+1,outcome:allowed.includes(r?.outcome)?r.outcome:'qa-infrastructure-error',
          count:Number.isInteger(r?.count)&&r.count>=0&&r.count<=20?r.count:0};
        for(const field of ['firstVisibleMs','firstTenMs','firstThumbnailMs','allReadyMs'])row[field]=Number.isFinite(r?.[field])?r[field]:null;
        if(transport==='uia'){
          row.inputAccepted=r?.inputAccepted===true;
          row.listboxFound=r?.listboxFound===true;
          row.readyFound=r?.readyFound===true;
          row.maxOptions=Number.isInteger(r?.maxOptions)?r.maxOptions:0;
          if(!row.inputAccepted)row.outcome='qa-infrastructure-error';
        }
        if(r?.visibleDocument===false || (row.outcome==='ok'&&!Number.isFinite(row.firstVisibleMs)))row.outcome='qa-infrastructure-error';
        if(row.outcome==='qa-infrastructure-error'||row.outcome==='input-missing'){
          row.infrastructure=diag;infrastructureFailure=true;
        }
        report.rows.push(row);console.log(JSON.stringify(row));
        if(infrastructureFailure)break;
      }
      // If neither of the first pair returns results, don't hammer a blocked
      // provider. Keep the clear failure receipt and stop.
      if(i===0&&report.rows.length===2&&report.rows.every(row=>row.outcome!=='ok'))break;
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
