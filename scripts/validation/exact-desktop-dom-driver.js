/* Injected only into the dedicated, isolated Windows QA preparation webview.
   Drives real rendered controls. It never writes application state or fakes
   provider results. Only the deliberate stale-token negative calls the
   native queue command directly, and it must be rejected. */
({scenario, source, staleSource}) => {
  if (new URLSearchParams(location.search).get('source') !== source
      || !location.pathname.endsWith('/subwindow.html')
      || !window.__TAURI__?.event?.emit || !window.__TAURI__?.core?.invoke) return;
  if (window.__cdmExactDesktopDriver === scenario) return;
  window.__cdmExactDesktopDriver = scenario;
  const emit = stage => window.__TAURI__.event.emit('cdm-qa-exact-dom', {scenario, stage});
  const earlyRadio = () => Array.from(document.querySelectorAll('[data-role="early-choice"]')).find(input =>
    input.closest('label')?.textContent?.includes('MP4 · 720p · 30 FPS'));
  const selected = () => document.querySelector('[data-role="early-choice"]:checked');
  const confirm = () => document.querySelector('button[data-action="download"]');
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  const run = async () => {
    const preparationGeneration=Number(new URLSearchParams(location.search).get('preparationGeneration'));
    if (!Number.isSafeInteger(preparationGeneration) || preparationGeneration <= 0) {
      await emit('driver-error'); return;
    }
    const deadline = Date.now() + 25000;
    let radio;
    while (!(radio=earlyRadio())) {
      if (Date.now() > deadline) { await emit('no-early-radio'); return; }
      await wait(50);
    }
    if (document.querySelector('[data-action="show-all-qualities"]')) {
      await emit('not-provisional'); return;
    }
    const token = radio.value;
    if (!/^[a-f0-9]{64}$/.test(token)) { await emit('invalid-token'); return; }
    if (scenario === 'stale') {
      sessionStorage.setItem('cdm.qa.exact.stale-token', token);
      await emit('stashed-stale'); return;
    }
    if (scenario === 'early') {
      const stale = sessionStorage.getItem('cdm.qa.exact.stale-token');
      sessionStorage.removeItem('cdm.qa.exact.stale-token');
      if (!stale || stale === token) { await emit('no-stale-token'); return; }
      try {
        // Deliberate adverse IPC invocation. Current native window generation
        // and request cannot authorize the previous source/token.
        await window.__TAURI__.core.invoke('queue_media_download_secure', {
          url: staleSource, title: 'QA stale', thumbnail:null,formatSelector:'',
          outputMode:'video_mp4',expectedDurationSeconds:1,filename:null,
          useBraveCookies:false,cookiesPath:null,earlyChoiceToken:stale,analysisRequestId:1,preparationGeneration
        });
        await emit('stale-accepted'); return;
      } catch (error) {
        // Verify the exact native invalid-token verdict, not any arbitrary IPC error.
        if (String(error?.message || error) !== 'La opción anticipada ya no es válida; vuelve a analizar el enlace') {
          await emit('stale-rejection-unexpected'); return;
        }
        await emit('stale-rejected');
      }
    }
    // Actual DOM click runs the existing change handler and queue handler.
    radio=earlyRadio();
    if (!radio || radio.value!==token) {await emit('choice-replaced');return;}
    radio.click();
    if (selected()?.value !== token || !confirm() || confirm().disabled) {
      await emit('selection-not-ready'); return;
    }
    await emit('selected-provisional');
    if (scenario === 'late') {
      while (!document.querySelector('[data-action="show-all-qualities"]')) {
        if (Date.now()>deadline) {await emit('no-final-enrichment');return;}
        await wait(50);
      }
      if (selected()?.value!==token || confirm()?.disabled) {
        await emit('choice-replaced');return;
      }
      await emit('late-preserved');
    } else if (document.querySelector('[data-action="show-all-qualities"]')) {
      await emit('not-provisional');return;
    }
    // Confirm the visible source and current enabled button at actual click.
    // Observe, never alter, the product's real event/IPC handling.
    if (document.querySelector('[data-role="url"]')?.value !== source) {
      await emit('dom-source-mismatch'); return;
    }
    const button = confirm();
    if (!button || button.disabled || selected()?.value !== token) {
      await emit('click-target-changed'); return;
    }
    const emitted = new Set();
    const observeStage = stage => {
      if (emitted.has(stage)) return;
      emitted.add(stage);
      void emit(stage);
    };
    const inspect = () => {
      const message = document.querySelector('.state-message strong')?.textContent?.trim();
      if (message) {
        // Only allowlisted categories; never send displayed text or arguments.
        const category = /opción anticipada|early (?:choice|option)/i.test(message) ? 'stale'
          : /media.?tools|component|runtime|motor multimedia/i.test(message) ? 'runtime'
          : /carpeta|destination|directory|folder/i.test(message) ? 'destination'
          : /invalid args|missing required|invalid type|invalid argument|not allowed/i.test(message) ? 'argument'
          : 'other';
        observeStage('dom-error-' + category);
      } else if (confirm()?.disabled) {
        observeStage('dom-submit-disabled');
      }
    };
    const observe = new MutationObserver(inspect);
    observe.observe(document.body, {subtree:true,childList:true,attributes:true});
    window.addEventListener('pagehide',()=>observe.disconnect(),{once:true});
    document.addEventListener('click',event=>{
      if (event.target.closest('button[data-action="download"]') === button) void emit('dom-click-propagated');
    },{capture:true,once:true});
    await emit('clicked-download');
    // Awaiting a native event can cause a rerender. Re-resolve the actual
    // target, reject a changed/disabled selection instead of clicking it.
    if (confirm() !== button || button.disabled || selected()?.value !== token) {
      observe.disconnect(); await emit('click-target-changed'); return;
    }
    button.click();
    inspect();
  };
  run().catch(()=>emit('driver-error'));
}
