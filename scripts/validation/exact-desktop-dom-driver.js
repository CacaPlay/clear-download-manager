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
          useBraveCookies:false,cookiesPath:null,earlyChoiceToken:stale,analysisRequestId:1
        });
        await emit('stale-accepted'); return;
      } catch {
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
    await emit('clicked-download');
    confirm().click();
  };
  run().catch(()=>emit('driver-error'));
}
