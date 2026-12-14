import functools,http.server,threading,os
from playwright.sync_api import sync_playwright
class Handler(http.server.SimpleHTTPRequestHandler):
 def log_message(self,*args): pass
server=http.server.ThreadingHTTPServer(('127.0.0.1',0),functools.partial(Handler,directory='dist'))
threading.Thread(target=server.serve_forever,daemon=True).start()
base=f'http://127.0.0.1:{server.server_port}'
with sync_playwright() as p:
 browser=p.chromium.launch(executable_path=os.environ.get('CDM_PW_BINARY'),args=['--no-sandbox','--disable-gpu','--single-process'])
 ctx=browser.new_context(viewport={'width':1123,'height':720})
 ctx.route('**/*',lambda route: route.continue_() if route.request.url.startswith(base) else route.abort())
 page=ctx.new_page()
 page.goto(base+'/?preview=1')
 page.locator('[data-dm-add-menu-toggle]').click(timeout=8000)
 page.locator('[data-dm-batch-open]').click()
 page.locator('[data-dm-batch-text]').fill('https://example.org/video\nhttps://example.org/video\njavascript:bad')
 page.locator('[data-dm-batch-review]').click()
 assert '1 repetidos' in page.locator('[data-dm-batch-status]').inner_text()
 assert page.locator('[data-dm-batch-prepare]').count()==1
 page.locator('[data-dm-batch-text]').fill('https://example.org/edited')
 assert page.locator('[data-dm-batch-prepare]').is_disabled()
 print('PASS: batch review, dedup and stale entry disabled (Chromium).')
 media=ctx.new_page()
 media.add_init_script("""window.calls = []; window.__TAURI__ = {event:{listen:async()=>()=>{}},core:{invoke:async(cmd,args)=>{window.calls.push([cmd,args]); if(cmd==='inspect_download_url')return {kind:'media'}; if(cmd==='analyze_media_url_with_session_for_window')return {kind:'video',title:'Fixture',duration_seconds:5,formats:[{id:'bestvideo*+bestaudio/best',label:'Mejor disponible',audio_only:false},{id:'bestaudio/best',label:'Mejor audio',audio_only:true}]}; return {};}}};""")
 media.goto(base+'/app-ui/subwindow.html?preview=1&source=https%3A%2F%2Fexample.org%2Ffixture')
 media.locator('[data-role=output]').select_option('video_mkv',timeout=8000)
 media.locator('[data-role=fps]').select_option('60')
 media.locator('[data-action=download]').click()
 media.wait_for_function("window.calls.some(([c])=>c==='queue_media_download_secure')")
 args=media.evaluate("window.calls.find(([c])=>c==='queue_media_download_secure')[1]")
 assert args['outputMode']=='video_mkv' and '[fps>=59][fps<=61]' in args['formatSelector'],args
 print('PASS: preparation UI sends MKV and bounded 60 fps to simulated IPC (Chromium).')
 browser.close()
server.shutdown()
