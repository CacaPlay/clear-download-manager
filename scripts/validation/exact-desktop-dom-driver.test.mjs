import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';

const script = fs.readFileSync(new URL('./exact-desktop-dom-driver.js', import.meta.url), 'utf8');
const source = 'http://127.0.0.1:49302/early.html';
const staleSource = 'http://127.0.0.1:49302/stale.html';
const staleReason = 'La opción anticipada ya no es válida; vuelve a analizar el enlace';
const token = 'a'.repeat(64);
const stale = 'b'.repeat(64);
async function runDriver({ rejection=staleReason, visibleSource=source, disabled=false, errorText='' }={}) {
  const events = [], calls = [];
  let selected = false, clicks=0, observer, capture, message = '';
  const radio = {
    value:token,
    closest:()=>({textContent:'MP4 · 720p · 30 FPS'}),
    click:()=>{selected=true;}
  };
  const button = {
    disabled,
    click() {
      clicks++;
      capture?.({target:{closest:()=>button}});
      this.disabled = true;
      message = errorText;
      observer?.();
      observer?.(); // repeated DOM updates must not flood the receipt
    }
  };
  const document = {
    body:{},
    querySelectorAll:()=>[radio],
    querySelector(selector) {
      if (selector==='[data-role="early-choice"]:checked') return selected?radio:null;
      if (selector==='button[data-action="download"]') return button;
      if (selector==='[data-role="url"]') return {value:visibleSource};
      if (selector==='.state-message strong') return message?{textContent:message}:null;
      return null;
    },
    addEventListener(name,fn,options){ assert.equal(name,'click'); assert.equal(options.capture,true); capture=fn; }
  };
  const context = {
    URLSearchParams,
    location:{pathname:'/subwindow.html',search:'?preparationGeneration=41&source='+encodeURIComponent(source)},
    document,
    sessionStorage:{getItem:()=>stale,removeItem:()=>{}},
    MutationObserver: class {
      constructor(callback){ observer=callback; }
      observe() {}
      disconnect() { observer=null; }
    },
    window:{
      addEventListener:()=>{},
      __TAURI__:{
        event:{emit:async (name,payload)=>{assert.equal(name,'cdm-qa-exact-dom'); events.push(payload.stage);}},
        core:{invoke:async (command,args)=>{calls.push([command,args]);throw rejection;}}
      }
    },
    setTimeout
  };
  const driver=vm.runInNewContext(script, context);
  driver({scenario:'early',source,staleSource});
  await new Promise(resolve=>setImmediate(resolve));
  return {events,calls,clicks};
}
test('stale rejection must be exact and fresh download uses actual enabled DOM click', async ()=>{
  const result=await runDriver();
  assert.deepEqual(result.events,['stale-rejected','selected-provisional','clicked-download','dom-click-propagated','dom-submit-disabled']);
  assert.equal(result.clicks,1);
  assert.equal(result.calls.length,1,'only the deliberate stale negative uses direct IPC');
  assert.equal(result.calls[0][0],'queue_media_download_secure');
  assert.equal(result.calls[0][1].earlyChoiceToken,stale);
  assert.equal(result.calls[0][1].url,staleSource);
  assert.equal(result.calls[0][1].preparationGeneration,41);
});
test('unrelated stale rejection cannot count as stale proof or trigger the download', async ()=>{
  const result=await runDriver({rejection:'invalid args'});
  assert.deepEqual(result.events,['stale-rejection-unexpected']);
  assert.equal(result.clicks,0);
});
test('wrong visible source or disabled button blocks click', async ()=>{
  const mismatch=await runDriver({visibleSource:staleSource});
  assert.equal(mismatch.clicks,0);
  assert.ok(mismatch.events.includes('dom-source-mismatch'));
  const disabled=await runDriver({disabled:true});
  assert.equal(disabled.clicks,0);
  assert.ok(disabled.events.includes('selection-not-ready'));
});
test('visible error is reported only as a static deduplicated category', async ()=>{
  const secret='private path or token must never be sent';
  const result=await runDriver({errorText:'invalid args '+secret});
  assert.equal(result.events.filter(stage=>stage==='dom-error-argument').length,1);
  assert.ok(result.events.every(stage=>!stage.includes(secret)));
});
