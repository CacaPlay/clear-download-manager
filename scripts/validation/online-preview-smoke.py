"""Play generated media through the online player with a failed same-quality candidate."""
import os
import subprocess
from tempfile import TemporaryDirectory
from pathlib import Path
from urllib.parse import urlencode
from playwright.sync_api import sync_playwright

root = Path(__file__).resolve().parents[2] / 'dist'
base = 'https://cdm-fixture.test'
with TemporaryDirectory(prefix='cdm-preview-test-') as test_dir, sync_playwright() as p:
    sample = Path(test_dir) / 'fixture.mp4'
    subprocess.run(['ffmpeg', '-v', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=320x180:r=24',
                    '-f', 'lavfi', '-i', 'sine=frequency=440', '-t', '15',
                    '-c:v','libx264','-c:a','aac', '-movflags', '+faststart', str(sample)], check=True)
    browser = p.chromium.launch(executable_path=os.getenv('CDM_PW_BINARY'), args=['--no-sandbox','--autoplay-policy=no-user-gesture-required'])
    page = browser.new_page(locale='en-US')
    page.on('pageerror', lambda e: print('PAGE ERROR', e))
    def route(r):
        path = r.request.url.split('?', 1)[0].removeprefix(base)
        if path == '/bad.mp4':
            r.fulfill(status=404, body='unavailable')
        elif path.endswith('.mp4'):
            r.fulfill(path=str(sample), content_type='video/mp4')
        elif path.startswith('/app-ui/') and (root / path.lstrip('/')).is_file():
            r.fulfill(path=root / path.lstrip('/'))
        else:
            r.abort()
    page.route('**/*', route)
    page.add_init_script("""(() => {
        const make = (id,height,url) => ({id, height, has_audio: true, width:1280, label:height+'p', url:location.origin+url});
        const snapshot = {title:'Fixture', qualities:[make('a',1080,'/bad.mp4'),make('b',1080,'/ok.mp4'),make('c',720,'/start.mp4')]};
        Object.defineProperty(navigator, 'connection', {value:{downlink:5}});
        snapshot.qualities.slice(0,2).forEach(q => q.bitrate_kbps=10000);
        window.__TAURI__={event:{listen:async()=>()=>{}},core:{invoke:async n=>n==='player_online_preview_snapshot'? snapshot:{}}};
    })();""")
    page.goto(base+'/app-ui/player/index.html?preview=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DaBcDeFgHiJk')
    page.wait_for_function("document.querySelector('video').currentTime > 1")
    page.locator('[data-player-quality]').first.click()
    q=page.locator('[data-quality-id]')
    assert q.count()==2, q.all_text_contents()
    page.locator('[data-quality-id=a]').click()
    page.wait_for_function("document.querySelector('video').currentSrc.endsWith('/ok.mp4') && document.querySelector('video').currentTime > 1")
    # Simulate browser media starvation and recovery while asserting the
    # online player's DOM, buffering indicator and playhead do not reset.
    result=page.evaluate("""() => {
      const v=document.querySelector('video');
      const shell=document.querySelector('main');
      const before=v.currentTime;
      Object.defineProperty(v,'readyState',{configurable:true,value:2});
      v.dispatchEvent(new Event('waiting'));
      const waiting=shell.dataset.previewBuffering;
      delete v.readyState;
      v.dispatchEvent(new Event('playing'));
      return [waiting, shell.dataset.previewBuffering ?? null, v.currentTime === before];
    }""")
    assert result == ['true',None,True],result
    print('PASS: two resolutions, failed 1080p candidate falls back to second 1080p at current position; simulated waiting/playing does not seek')
    mute = page.locator('[data-player-action="mute"]')
    mute.click()
    page.wait_for_timeout(2050)
    shell = page.locator('main')
    assert not shell.evaluate("node => node.classList.contains('is-ui-idle')"), 'hover must retain controls'
    stage = page.locator('video').bounding_box()
    page.mouse.move(stage['x'] + stage['width'] / 2, stage['y'] + stage['height'] / 2)
    page.wait_for_function("document.querySelector('main').classList.contains('is-ui-idle')", timeout=3500)
    page.keyboard.press('Tab')
    page.wait_for_function("!document.querySelector('main').classList.contains('is-ui-idle')")
    print('PASS: clicking a control does not pin it when the pointer leaves')

    # A non-YouTube provider must use the same CDM-owned chrome. An unavailable
    # stream leaves explicit browser/close actions, not an interactive iframe.
    for source, playable in [('https://www.pinterest.com/pin/1234/', True),
                             ('https://www.tiktok.com/@fixture/video/1234', False)]:
        tab = browser.new_page(locale='en-US')
        tab.route('**/*', route)
        tab.add_init_script("""window.cdmCommands = [];
          window.__TAURI__={event:{listen:async()=>()=>{}},core:{invoke:async (name, args)=>{
            window.cdmCommands.push([name,args]);
            if (name==='resolve_online_embed') throw new Error('No embedded player in fixture');
            if (name==='player_online_preview_snapshot') {
              if (!new URLSearchParams(location.search).get('preview').includes('pinterest')) throw new Error('HTTP Error 403');
              return { title:'Fixture', progressive_stream_url: location.origin+'/ok.mp4', progressive_width:320, progressive_height:180 };
            }
            return {};
          }}};""")
        tab.goto(base + '/app-ui/player/index.html?' + urlencode({'preview':source}))
        if playable:
            tab.wait_for_function("document.querySelector('video').currentTime > 0.5")
            tab.keyboard.press('f')
            tab.wait_for_function("document.querySelector('main').dataset.playerFullscreen === 'on'")
            tab.keyboard.press('Escape')
            tab.wait_for_function("document.querySelector('main').dataset.playerFullscreen === 'off'", timeout=2000)
        else:
            tab.wait_for_function("document.querySelector('main').dataset.playerMode === 'fallback'")
            assert not tab.evaluate("cdmCommands.some(([name]) => name === 'open_external_url')")
            tab.locator('[data-player-fallback]').click()
            assert tab.evaluate("cdmCommands.some(([name,args]) => name === 'open_external_url' && args.url === new URLSearchParams(location.search).get('preview'))")
        assert not tab.evaluate("cdmCommands.some(([name]) => name === 'resolve_online_embed')")
        tab.mouse.move(600, 100)
        tab.locator('[data-window-action=close]').click()
        assert tab.evaluate("cdmCommands.some(([name,args]) => name === 'player_window_action' && args.action === 'close')")
        tab.close()
    print('PASS: Pinterest-shaped preview plays natively and Esc exits fullscreen; TikTok-shaped failure has a manual external link and a working close action')
    switch = browser.new_page(locale='en-US')
    switch.route('**/*', route)
    switch.add_init_script("""window.cdmCommands = [];
      window.__TAURI__={event:{listen:async()=>()=>{}},core:{invoke:async (name, args)=>{
        window.cdmCommands.push([name,args]);
        if (name==='player_media_snapshot') {
          return {title:'Old local file', kind:'video', playable:true, local_path:'/old.mp4', local_url:location.origin+'/old.mp4'};
        }
        if (name==='player_online_preview_snapshot') {
          return new Promise((_,reject)=>{ window.rejectNewPreview=reject; });
        }
        return {};
      }}};""")
    switch.goto(base+'/app-ui/player/index.html')
    switch.evaluate('window.cdmPlayerLoadJob(1)')
    switch.wait_for_function("document.querySelector('video').currentSrc.endsWith('/old.mp4')")
    switch.evaluate("document.querySelector('video').play()")
    switch.wait_for_function("document.querySelector('video').currentTime > 0.25")
    switch.evaluate("window.cdmPlayerLoadPreview('https://www.pinterest.com/pin/1234/')")
    switch.wait_for_function("typeof window.rejectNewPreview === 'function'")
    assert switch.evaluate("document.querySelector('video').paused && !document.querySelector('video').getAttribute('src')"), 'previous file must stop while the new link resolves'
    switch.evaluate("window.rejectNewPreview(new Error('certificate verify failed'))")
    switch.wait_for_function("document.querySelector('main').dataset.playerNativeError === 'certificate'")
    switch.locator('[data-player-fallback]').click()
    assert switch.evaluate("cdmCommands.some(([name,args]) => name === 'open_external_url' && args.url.endsWith('/1234/')) && !cdmCommands.some(([name]) => name === 'open_local_file')")
    print('PASS: switching from a local file stops it immediately; certificate failure offers the correct online link')
    browser.close()
