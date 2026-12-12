import functools
import http.server
import os
import threading

from playwright.sync_api import sync_playwright
class Handler(http.server.SimpleHTTPRequestHandler):
 def log_message(self,*args): pass
server=http.server.ThreadingHTTPServer(('127.0.0.1',0),functools.partial(Handler,directory='dist'))
threading.Thread(target=server.serve_forever,daemon=True).start()
base=f'http://127.0.0.1:{server.server_port}'
with sync_playwright() as p:
 browser=p.chromium.launch(executable_path=os.environ.get('CDM_PW_BINARY'),args=[] if os.name == 'nt' else ['--no-sandbox','--disable-gpu','--single-process'])
 ctx=browser.new_context(viewport={'width':1123,'height':720},locale='es-DO',color_scheme='dark')
 ctx.route('**/*',lambda route: route.continue_() if route.request.url.startswith(base) else route.abort())
 page=ctx.new_page()
 page.set_default_timeout(15000)
 page.on('pageerror', lambda error: print('PAGE ERROR',error))
 page.add_init_script("""(() => {
 localStorage.setItem('clear-download-manager/locale-v1','en');
 window.calls=[]; window.__TAURI__={event:{listen:async()=>()=>{}},core:{invoke:async(cmd,args)=>{
 window.calls.push([cmd,args]); if(cmd==='inspect_download_url') return {kind:'media'};
 if(cmd==='desktop_settings') return {downloads_dir:'C:/Downloads/Test',mediaVideoDirectory:'C:/Downloads/Test/Videos',mediaAudioDirectory:'C:/Downloads/Test/Audio'};
 if(cmd==='analyze_media_url_with_session_for_window') return location.search.includes('kind=playlist') ? {kind:'playlist',title:'Playlist fixture',items:[{source_id:'1',source_url:'https://example.org/one',title:'Primero'},{source_id:'2',source_url:'https://example.org/two',title:'Segundo'}]} : {
 kind:'video',title:'Contenido multimedia',duration_seconds:5,formats:[{id:'bestvideo*+bestaudio/best',label:'Mejor disponible',audio_only:false},{id:'bestaudio/best',label:'Mejor audio',audio_only:true}],
 source_audio:{audio_codec:'opus',bitrate_kbps:130,filesize:800000},
 video_choices:[{output_mode:'video_mp4',height:1080,frame_rate:30},{output_mode:'video_mp4',height:1080,frame_rate:60},{output_mode:'video_mkv',height:720,frame_rate:60,filesize:10000000}]
 }; return {};
 }}};})();
 """)
 page.goto(base+'/app-ui/subwindow.html?preview=1&source=https%3A%2F%2Fexample.org%2Ffixture')
 page.get_by_role('radio',name='MP4').wait_for()
 assert page.locator('[data-role=quality] option').all_text_contents()==['Best available','1080p']
 assert page.get_by_role('heading',name='Contenido multimedia').count()==1
 assert page.get_by_role('radio',name='60',exact=True).count()==1
 page.locator('[data-role=quality]').select_option('1080')
 page.get_by_role('radio',name='60',exact=True).check()
 assert page.evaluate("document.activeElement.value")=='60'
 filename=page.locator('[data-role=filename]')
 filename.focus()
 assert filename.evaluate("e=>getComputedStyle(e).outlineStyle")=='none'
 assert filename.evaluate("e=>getComputedStyle(e.parentElement).outlineWidth")=='2px'
 assert filename.evaluate("e=>Math.abs(e.getBoundingClientRect().width-e.parentElement.getBoundingClientRect().width)<=2")
 assert filename.evaluate("e=>e.getBoundingClientRect().bottom<=document.querySelector('.footer').getBoundingClientRect().top")
 page.get_by_role('radio',name='Audio',exact=True).check()
 assert page.locator('[data-role=quality]').count()==0 and page.locator('[data-role=fps]').count()==0
 assert page.locator('[data-role=destination-path]').get_attribute('title')=='C:/Downloads/Test/Audio'
 page.locator('[data-role=output]').select_option('audio_flac')
 assert 'cannot restore' in page.locator('.media-options').inner_text()
 page.get_by_role('radio',name='Video',exact=True).check()
 page.get_by_role('radio',name='MKV').check()
 assert page.locator('[data-role=quality] option').all_text_contents()==['Best available','720p']
 assert page.locator('[data-role=fps]').count()==0
 page.locator('[data-role=quality]').select_option('720')
 assert 'Approx. source size' in page.locator('.status').inner_text()
 page.get_by_role('button',name='Download',exact=True).click()
 args=page.evaluate("window.calls.find(([c])=>c==='queue_media_download_secure')[1]")
 assert args['outputMode']=='video_mkv' and args['formatSelector'].count('[height=720]')==2,args
 page.goto(base+'/app-ui/subwindow.html?preview=1&kind=playlist&source=https%3A%2F%2Fexample.org%2Fplaylist')
 page.get_by_role('button',name='Download (2)').wait_for()
 page.locator('[data-action=select-all]').click()
 assert page.get_by_role('button',name='Download (0)').is_disabled()
 assert 'Origen multimedia' not in page.locator('.track-grid').inner_text()
 page.get_by_role('radio',name='Video',exact=True).check()
 assert not any('MP3' in option for option in page.locator('[data-role=playlist-format] option').all_text_contents())
 print('PASS: en over es-DO, tested keyboard focus geometry, real options, audio and playlist modes, exact IPC selector')
 browser.close()
server.shutdown()
