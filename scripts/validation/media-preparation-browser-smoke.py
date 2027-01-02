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
 ctx=browser.new_context(viewport={'width':1050,'height':700},locale='es-DO',color_scheme='dark')
 def fixture_route(route):
  if '/fixture-art.svg' in route.request.url and route.request.url.startswith(base):
   svg = """<svg xmlns='http://www.w3.org/2000/svg' width='640' height='360' viewBox='0 0 640 360'><rect width='640' height='360' fill='#102749'/><path d='M0 265L110 144 220 240 360 96 495 208 640 125V360H0Z' fill='#168ba4'/><circle cx='520' cy='85' r='39' fill='#f8ce86'/><path d='M0 292Q192 215 346 290T640 245V360H0Z' fill='#125069'/></svg>"""
   return route.fulfill(content_type='image/svg+xml',body=svg)
  return route.continue_() if route.request.url.startswith(base) else route.abort()
 ctx.route('**/*',fixture_route)
 capture_dir=os.environ.get('CDM_PREP_SCREENSHOT_DIR')
 page=ctx.new_page()
 page.set_default_timeout(15000)
 page.on('pageerror', lambda error: print('PAGE ERROR',error))
 page.add_init_script("""(() => {
 localStorage.setItem('clear-download-manager/locale-v1','en');
 if (location.search.includes('kind=playlist')) {
  const key='cdm.media-download-preferences.v1';
  localStorage.setItem(key,JSON.stringify({...JSON.parse(localStorage.getItem(key)||'{}'),playlistFormat:'MP3 320 kbps',playlistAudio:'MP3 320 kbps'}));
 }
 window.calls=[]; window.fixtureListeners=new Map(); window.__TAURI__={event:{listen:async(name,callback)=>{window.fixtureListeners.set(name,callback);return()=>window.fixtureListeners.delete(name);}},core:{invoke:async(cmd,args)=>{
 window.calls.push([cmd,args]);
 if(cmd==='analyze_media_url_with_session_for_window' && args.url.endsWith('/progressive')) return new Promise(resolve=>{
  window.progressArgs=args;
  window.finishProgress=()=>resolve({kind:'video',title:'Final fixture',creator:'Demo studio',duration_seconds:5,duration_label:'0:05',
   formats:[{id:'bestvideo*+bestaudio/best',label:'Mejor disponible',audio_only:false},{id:'bestaudio/best',label:'Mejor audio',audio_only:true}],
   source_audio:{audio_codec:'opus',bitrate_kbps:130},video_choices:[{output_mode:'video_mp4',height:1080,frame_rate:30},{output_mode:'video_mp4',height:720,frame_rate:30}]});
 });
 if(cmd==='analyze_media_url_with_session_for_window' && args.url.endsWith('/large')) return {
  kind:'playlist',title:'Weekend Sessions',creator:'CDM test collection',thumbnail:'/fixture-art.svg',playlist_truncated:true,playlist_total_count:1350,
  items:Array.from({length:1000},(_,i)=>({source_id:i<2?'repeat':String(i),source_url:'https://example.org/track-'+i,title:'Track '+(i+1),creator:'Demo artist',thumbnail:'/fixture-art.svg',duration_label:'3:20',duration_seconds:200,mp3_320_estimated_output_bytes:8000000}))
 }; if(cmd==='get_appearance_settings' && location.search.includes('light=1')) return {theme:'light'}; if(cmd==='inspect_download_url') return {kind:'media'};
 if(cmd==='desktop_settings') return {downloads_dir:'C:/Downloads/Test',mediaVideoDirectory:'C:/Downloads/Test/Videos',mediaAudioDirectory:'C:/Downloads/Test/Audio'};
 if(cmd==='analyze_media_url_with_session_for_window') return location.search.includes('kind=playlist') ? {kind:'playlist',title:'Playlist fixture',items:[{source_id:'1',source_url:'https://example.org/one',title:'Primero',mp3_320_estimated_output_bytes:9600000},{source_id:'2',source_url:'https://example.org/two',title:'Segundo',mp3_320_estimated_output_bytes:9600000}]} : {
 kind:'video',title:'Midnight Harbor Sessions',creator:'Demo studio',duration_seconds:5,mp3_320_estimated_output_bytes:200000,duration_label:'0:05',thumbnail:'/fixture-art.svg',formats:[{id:'bestvideo*+bestaudio/best',label:'Mejor disponible',audio_only:false},{id:'bestaudio/best',label:'Mejor audio',audio_only:true}],
 source_audio:{audio_codec:'opus',bitrate_kbps:130,filesize:800000},
 video_choices:args.url.endsWith('/thirty') ? [{output_mode:'video_mp4',height:1080,frame_rate:30}] : [{output_mode:'video_mp4',height:1080,frame_rate:30},{output_mode:'video_mp4',height:1080,frame_rate:60,filesize:88080384},{output_mode:'video_mkv',height:720,frame_rate:60,filesize:10000000}]
 }; return {};
 }}};})();
 """)
 # Real rendered preparation frontend, with controlled synthetic native events.
 # No external provider, protected media, or playback.
 page.goto(base+'/app-ui/subwindow.html?preview=1&preparationGeneration=41&preferredFormat=mp4&source=https%3A%2F%2Fexample.org%2Fprogressive')
 page.wait_for_function("Boolean(window.progressArgs && window.fixtureListeners.has('media-analysis-first-usable'))")
 emit_progress = """(stale) => {const a=window.progressArgs;window.fixtureListeners.get('media-analysis-first-usable')({payload:{requestId:a.analysisRequestId+(stale?1:0),generation:a.analysisGeneration,preparationGeneration:a.preparationGeneration,preview:{title:'First usable fixture',creator:'Demo studio',durationLabel:'0:05',availableVideoHeights:[720],audioAvailable:true}}});}"""
 page.evaluate(emit_progress, True)
 assert page.get_by_role('heading',name='First usable fixture').count()==0
 # Reused webview label and reset local counters cannot admit prior page events.
 page.evaluate("""()=>{const a=window.progressArgs;window.fixtureListeners.get('media-analysis-first-usable')({payload:{requestId:a.analysisRequestId,generation:a.analysisGeneration,preparationGeneration:a.preparationGeneration-1,preview:{title:'Old window fixture',availableVideoHeights:[720],audioAvailable:true}}});}""")
 assert page.get_by_role('heading',name='Old window fixture').count()==0
 page.evaluate(emit_progress, False)
 page.get_by_role('heading',name='First usable fixture').wait_for()
 assert '720p' in page.locator('.media-copy').inner_text()
 assert page.locator('[data-role=loading-overlay]').is_hidden()
 assert page.get_by_role('button',name='Download',exact=True).is_disabled()
 assert page.locator('[data-role=quality]').count()==0
 page.evaluate('window.finishProgress()')
 page.get_by_role('heading',name='Final fixture').wait_for()
 assert page.get_by_role('button',name='Download',exact=True).is_enabled()
 assert page.locator('[data-role=quality] option').all_text_contents()==['Best available','1080p','720p']
 page.evaluate(emit_progress, False)
 assert page.get_by_role('heading',name='Final fixture').count()==1
 assert page.get_by_role('heading',name='First usable fixture').count()==0
 # QA exact token: explicit selection enables early confirmation; a later
 # final snapshot cannot silently substitute resolution or format.
 token='a'*64
 for finalize_before_confirm in (False,True):
  page.goto(base+'/app-ui/subwindow.html?preview=1&preparationGeneration=41&preferredFormat=mp4&source=https%3A%2F%2Fexample.org%2Fprogressive')
  page.wait_for_function("Boolean(window.progressArgs && window.fixtureListeners.has('media-analysis-first-usable'))")
  page.evaluate("""(token)=>{const a=window.progressArgs;window.fixtureListeners.get('media-analysis-first-usable')({payload:{requestId:a.analysisRequestId,generation:a.analysisGeneration,preparationGeneration:a.preparationGeneration,preview:{title:'First usable exact fixture',durationLabel:'0:05',availableVideoHeights:[720],audioAvailable:true},exactChoices:[{token,outputMode:'video_mp4',height:720,frameRate:30}]}})}""",token)
  page.get_by_role('heading',name='First usable exact fixture').wait_for()
  assert page.get_by_role('button',name='Download',exact=True).is_disabled()
  page.locator('[data-role=early-choice]').check()
  assert page.get_by_role('button',name='Download',exact=True).is_enabled()
  if finalize_before_confirm:
   page.evaluate('window.finishProgress()')
   page.get_by_role('button',name='Show all qualities').wait_for()
   assert page.locator('[data-role=early-choice]').is_checked()
   assert page.locator('[data-role=quality]').count()==0
  page.get_by_role('button',name='Download',exact=True).click()
  page.wait_for_function("window.calls.some(([command])=>command==='queue_media_download_secure')")
  receipt=page.evaluate("window.calls.find(([command])=>command==='queue_media_download_secure')[1]")
  assert receipt['earlyChoiceToken']==token and receipt['outputMode']=='video_mp4'
  assert receipt['formatSelector']=='' and receipt['url']=='https://example.org/progressive'
  assert receipt['analysisRequestId']==page.evaluate('window.progressArgs.analysisRequestId')
  assert receipt['preparationGeneration']==41
 if os.environ.get('CDM_ANALYSIS_PROGRESS_ONLY') == '1':
  browser.close()
  print('PASS: first usable projection visible, stale progress ignored, final options enabled; exact choice confirmed before/after final without replacement')
  raise SystemExit(0)
 page.goto(base+'/app-ui/subwindow.html?preview=1&source=https%3A%2F%2Fexample.org%2Ffixture')
 page.get_by_role('radio',name='MP4').wait_for()
 thumbnail=page.locator('.media-thumb').bounding_box()
 assert thumbnail['width'] >= 320 and abs(thumbnail['width']/thumbnail['height']-16/9)<.03, thumbnail
 assert page.get_by_role('button',name='Play preview').locator('xpath=parent::*').evaluate("node=>node.classList.contains('media-hero')")
 assert page.locator('.content').evaluate("e=>e.scrollHeight<=e.clientHeight+1")
 assert page.locator('[data-role=quality] option').all_text_contents()==['Best available','1080p']
 assert page.get_by_role('heading',name='Midnight Harbor Sessions').count()==1
 assert page.get_by_role('radio',name='60',exact=True).count()==1
 assert page.locator('.media-option-card').count()==3
 assert 'Original frame rates.' not in page.locator('.media-options').inner_text()
 page.locator('[data-role=quality]').select_option('1080')
 page.get_by_role('radio',name='60',exact=True).check()
 assert page.evaluate("document.activeElement.value")=='60'
 if capture_dir:
  page.locator('.media-thumb img.loaded').wait_for(state='attached')
  page.evaluate('document.activeElement?.blur()')
  page.mouse.move(1,1)
  page.screenshot(path=os.path.join(capture_dir,'CDM Multimedia - tema oscuro.png'),animations='disabled')
 filename=page.locator('[data-role=filename]')
 filename.focus()
 assert filename.evaluate("e=>getComputedStyle(e).outlineStyle")=='none'
 assert filename.evaluate("e=>getComputedStyle(e.parentElement).outlineWidth")=='2px'
 assert filename.evaluate("e=>Math.abs(e.getBoundingClientRect().width-e.parentElement.getBoundingClientRect().width)<=2")
 assert filename.evaluate("e=>e.getBoundingClientRect().bottom<=document.querySelector('.footer').getBoundingClientRect().top")
 page.get_by_role('radio',name='Audio',exact=True).check()
 assert page.locator('[data-role=quality]').count()==0 and page.locator('[data-role=fps]').count()==0
 assert page.locator('[data-role=destination-path]').get_attribute('title')=='C:/Downloads/Test/Audio'
 page.get_by_role('radio',name='FLAC',exact=True).check()
 assert 'cannot restore' in page.get_by_role('radio',name='FLAC',exact=True).get_attribute('aria-description')
 audio_grid=page.locator('.media-audio-formats')
 assert audio_grid.get_by_role('radio').count()==4
 assert audio_grid.evaluate("e=>getComputedStyle(e).gridTemplateColumns.split(' ').length")==2
 original_size=page.locator('.media-audio-original label > span').bounding_box()
 grid_size=audio_grid.bounding_box()
 mp3_size=audio_grid.locator('label > span').first.bounding_box()
 assert abs(original_size['width'] - grid_size['width']) < 2, (original_size, grid_size)
 assert abs(original_size['height'] - mp3_size['height']) < 2, (original_size, mp3_size)
 original=page.get_by_role('radio',name='Original',exact=True)
 original.focus()
 original.press('Space')
 assert original.is_checked()
 assert page.locator('.media-source-facts').inner_text().count('0:05')==1
 assert 'Opus' in page.locator('.media-source-facts').inner_text()
 page.get_by_role('radio',name='MP3',exact=True).check()
 assert page.locator('.content').evaluate("e=>e.scrollHeight<=e.clientHeight+1")
 if capture_dir:
  page.locator('.media-thumb img.loaded').wait_for(state='attached')
  page.evaluate('document.activeElement?.blur()')
  page.screenshot(path=os.path.join(capture_dir,'CDM Audio - tema oscuro.png'),animations='disabled')
 page.reload()
 assert page.get_by_role('radio',name='MP3',exact=True).is_checked()
 page.goto(base+'/app-ui/subwindow.html?preview=1&preferredFormat=mp4&source=https%3A%2F%2Fexample.org%2Ffixture')
 page.get_by_role('radio',name='MP4',exact=True).wait_for()
 page.goto(base+'/app-ui/subwindow.html?preview=1&source=https%3A%2F%2Fexample.org%2Ffixture')
 assert page.get_by_role('radio',name='MP3',exact=True).is_checked()
 page.get_by_role('radio',name='Video',exact=True).check()
 page.get_by_role('radio',name='MKV').check()
 assert page.locator('[data-role=quality] option').all_text_contents()==['Best available','720p']
 assert page.locator('[data-role=fps]').count()==2
 unavailable=page.locator('[data-action=explain-fps][data-fps="30"]')
 assert unavailable.get_attribute('aria-disabled')=='true'
 unavailable.focus()
 unavailable.press('Enter')
 assert '60 FPS' in page.get_by_role('status').inner_text()
 assert page.get_by_role('radio',name='Original',exact=True).is_checked()
 page.locator('[data-role=quality]').select_option('720')
 assert 'Estimated transfer' in page.locator('.media-size').inner_text()
 assert 'Approx. source size' not in page.locator('.app-window').inner_text()
 assert '720p' in page.locator('.media-source-facts').inner_text()
 page.get_by_role('button',name='Download',exact=True).click()
 args=page.evaluate("window.calls.find(([c])=>c==='queue_media_download_secure')[1]")
 assert args['outputMode']=='video_mkv' and args['formatSelector'].count('[height=720]')==2,args
 page.goto(base+'/app-ui/subwindow.html?preview=1&preferredFormat=mp4&source=https%3A%2F%2Fexample.org%2Fthirty')
 page.get_by_role('radio',name='MP4',exact=True).wait_for()
 sixty=page.locator('[data-action=explain-fps][data-fps="60"]')
 box=sixty.bounding_box()
 page.mouse.click(box['x']+box['width']/2,box['y']+box['height']/2)
 assert 'only goes up to 30 FPS' in page.get_by_role('status').inner_text()
 assert page.get_by_role('radio',name='Original',exact=True).is_checked()
 page.get_by_role('radio',name='30',exact=True).check()
 assert page.get_by_role('radio',name='30',exact=True).is_checked()
 page.goto(base+'/app-ui/subwindow.html?preview=1&kind=playlist&source=https%3A%2F%2Fexample.org%2Fplaylist')
 page.get_by_role('button',name='Download (2)').wait_for()
 page.locator('[data-role=playlist-format]').select_option('MP3 320 kbps')
 assert 'Estimated output size' in page.locator('.status').inner_text()
 assert page.evaluate("window.calls.filter(([cmd])=>cmd==='analyze_media_url_with_session_for_window').length")==1
 assert page.locator('.track-grid').evaluate("e=>getComputedStyle(e).gridTemplateColumns.split(' ').length") == 1
 assert page.locator('.content').evaluate("e=>e.scrollHeight<=e.clientHeight+1")
 search=page.get_by_role('searchbox',name='Search in playlist')
 search.fill('segundo')
 assert page.locator('[data-track-id]').count()==1 and 'Segundo' in page.locator('[data-track-id]').inner_text()
 assert page.get_by_role('button',name='Download (2)').is_enabled()
 search.fill('')
 assert page.locator('[data-track-id]').count()==2
 page.locator('[data-action=select-all]').click()
 assert page.get_by_role('button',name='Download (0)').is_disabled()
 assert 'Origen multimedia' not in page.locator('.track-grid').inner_text()
 page.get_by_role('radio',name='Video',exact=True).check()
 assert not any('MP3' in option for option in page.locator('[data-role=playlist-format] option').all_text_contents())
 page.emulate_media(color_scheme='light')
 page.goto(base+'/app-ui/subwindow.html?preview=1&light=1&source=https%3A%2F%2Fexample.org%2Ffixture')
 page.get_by_role('radio',name='Audio',exact=True).check()
 assert page.locator('.content').evaluate("e=>e.scrollHeight<=e.clientHeight+1")
 assert page.locator('html').get_attribute('data-theme')=='light'
 contrast=page.evaluate("""() => {
  function rgb(css) {
   const ctx=document.createElement('canvas').getContext('2d');
   ctx.fillStyle=css; ctx.fillRect(0,0,1,1); return [...ctx.getImageData(0,0,1,1).data].slice(0,3);
  }
  const light=css=>rgb(css).reduce((sum,v,i)=>{
   const c=v/255; return sum+[.2126,.7152,.0722][i]*(c<=.04045?c/12.92:((c+.055)/1.055)**2.4);
  },0);
  const ratio=(fg,bg)=>{const a=light(fg),b=light(bg);return (Math.max(a,b)+.05)/(Math.min(a,b)+.05)};
  const style=s=>getComputedStyle(document.querySelector(s)), button=style('.footer .primary'),
    hero=style('.media-hero'), muted=style('.media-meta'), selected=style('.media-audio-formats input:checked+span');
  return [ratio(muted.color,hero.backgroundColor),ratio(button.color,button.backgroundColor),
    ratio(selected.color,selected.backgroundColor),ratio(selected.borderColor,selected.backgroundColor)];
 }""")
 assert min(contrast[:3])>=4.5 and contrast[3]>=3, contrast
 if capture_dir:
  page.locator('.media-thumb img.loaded').wait_for(state='attached')
  page.evaluate('document.activeElement?.blur()')
  page.mouse.move(1,1)
  page.screenshot(path=os.path.join(capture_dir,'CDM Audio - tema claro.png'),animations='disabled')
 page.goto(base+'/app-ui/subwindow.html?preview=1&kind=playlist&light=1&source=https%3A%2F%2Fexample.org%2Flarge')
 page.get_by_role('button',name='Download (1000)').wait_for()
 page.get_by_role('radio',name='Audio',exact=True).check()
 assert 'First 1000 of 1350' in page.locator('.playlist-meta').inner_text()
 assert page.locator('.track-card').count() < 20
 assert page.locator('.content').evaluate("e=>e.scrollHeight<=e.clientHeight+1")
 page.locator('[data-role=playlist-format]').select_option('MP3 320 kbps')
 assert 'Estimated output size' in page.locator('.status').inner_text()
 page.locator('[data-role=playlist-folder]').fill('Test folder')
 if capture_dir:
  page.locator('.playlist-cover img.loaded').wait_for(state='attached')
  page.evaluate('document.activeElement?.blur()')
  page.mouse.move(1,1)
  page.screenshot(path=os.path.join(capture_dir,'CDM Playlist - tema claro.png'),animations='disabled')
 scroll=page.locator('[data-role=track-scroll]')
 scroll.evaluate('node=>{node.scrollTop=node.scrollHeight}')
 page.locator('[data-track-index="999"]').wait_for()
 assert page.locator('.track-card').count() < 20
 page.locator('[data-track-index="999"]').click(position={'x':200,'y':35})
 assert page.get_by_role('button',name='Download (999)').is_enabled()
 page.get_by_role('button',name='Download (999)').click()
 args=page.evaluate("window.calls.find(([c])=>c==='queue_playlist_selection')[1]")
 assert args['folderName']=='Test folder' and args['playlistTitle']=='Weekend Sessions' and len(args['items'])==999,args
 assert args['items'][0]['sourceUrl'] != args['items'][1]['sourceUrl']
 page.goto(base+'/?preview=1')
 settings=page.locator('[data-dm-open-settings]')
 settings.wait_for()
 page.keyboard.press('Tab')
 settings.focus()
 assert settings.evaluate("e=>getComputedStyle(e).outlineWidth")=='2px'
 assert settings.locator('.dm-nav-icon').evaluate("e=>getComputedStyle(e,'::before').backgroundColor")=='rgb(38, 59, 80)'
 settings.press('Enter')
 category=page.locator('.settings-category-button').first
 category.wait_for()
 category.focus()
 assert category.evaluate("e=>getComputedStyle(e).outlineWidth")=='2px'
 assert category.locator('.settings-nav-icon').evaluate("e=>getComputedStyle(e,'::before').backgroundColor")=='rgb(38, 59, 80)'
 print('PASS: en over es-DO, tested keyboard focus geometry, real options, audio and playlist modes, exact IPC selector')
 browser.close()
server.shutdown()
