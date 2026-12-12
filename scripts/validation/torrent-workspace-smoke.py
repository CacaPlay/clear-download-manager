"""Local Chromium smoke test for the Torrents workspace; no external URLs or native binary.

Run from any cwd with Python Playwright installed. Optional CDM_PW_BINARY and
CDM_TORRENT_SCREENSHOT environment variables override the browser and save a PNG.
"""
import functools
import os
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[2]
fixture_root = os.getenv('CDM_FIXTURE_ROOT', str(ROOT))


class Handler(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


server = ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Handler, directory=fixture_root))
threading.Thread(target=server.serve_forever, daemon=True).start()
origin = f'http://127.0.0.1:{server.server_port}'


with sync_playwright() as p:
    browser=p.chromium.launch(executable_path=os.getenv('CDM_PW_BINARY'),args=['--no-sandbox'])
    page=browser.new_page(viewport={'width':1000,'height':680})
    page.route('**/*', lambda route: route.continue_() if route.request.url.startswith(origin + '/') else route.abort())
    page.goto(f'{origin}/CODE_OF_CONDUCT.md')
    page.evaluate("""async () => {
 const {renderDownloadManager,bindDownloadManager,patchDownloadManagerLive} = await import('/app-ui/download-manager/index.js');
 document.body.innerHTML = '<link rel="stylesheet" href="/app-ui/styles.css"><div id="harness" style="height:100vh"></div>';
 const jobs = [
 {id:3,kind:'torrent',title:'Local fixture A',status:'running',progress:21,totalBytes:100,downloadedBytes:21},
 {id:2,kind:'torrent',title:'Local fixture B',status:'completed'},
 {id:1,kind:'audio',title:'Not a torrent',status:'completed'}
 ];
 window.calls = [];
 const context = {snapshot:{jobs},locale:'en',appearance:{theme:'dark'},invoke:async (command,args) => {
  calls.push([command,args]);
  if(command==='torrent_manifest_details') return { filesStatus: 'available', files:[{index:1,path:'fake.txt',bytes:5,selected:true}],trackerStatus:'available',trackers:[{endpoint:'udp://127.0.0.1:3624',tier:1}] };
  if(command==='torrent_transfer_details') return {status:'running',limits:{},swarm:{connections:0,seeders:0}};
 },onRerender:()=>draw()};
 function draw() {
  document.querySelector('#harness').innerHTML=renderDownloadManager(context);
  bindDownloadManager(context);
 }
 draw();
 window.applyFixture=(nextJobs)=>{ context.snapshot.jobs=nextJobs; patchDownloadManagerLive(context); };
     }""")
    page.locator('[data-dm-section="torrents"]').press('Enter')
    expect(page.get_by_role('heading',name='Torrents')).to_be_visible()
    expect(page.get_by_text('fake.txt')).to_be_visible()
    expect(page.get_by_text('Not a torrent')).to_have_count(0)
    files=page.get_by_role('tab',name='Files')
    files.press('ArrowRight')
    connections=page.get_by_role('tab',name='Connections')
    expect(connections).to_be_focused()
    expect(page.get_by_text('Connected seeders',exact=True)).to_be_visible()
    connections.press('End')
    trackers=page.get_by_role('tab',name='Trackers')
    expect(trackers).to_be_focused()
    expect(page.get_by_text('udp://127.0.0.1:3624')).to_be_visible()

    page.get_by_role('button',name='Local fixture B',exact=False).click()
    expect(page.get_by_role('heading',name='Local fixture B')).to_be_visible()
    expect(page.locator('[data-dm-workspace-torrent="2"]')).to_have_attribute('aria-pressed', 'true')
    expect(page.locator('[data-dm-workspace-torrent="3"]')).to_have_attribute('aria-pressed', 'false')
    expect(page.get_by_text('udp://127.0.0.1:3624')).to_be_visible()
    if os.getenv("CDM_TORRENT_SCREENSHOT"):
        page.screenshot(path=os.environ["CDM_TORRENT_SCREENSHOT"])
    page.evaluate("applyFixture([{id:2,kind:'torrent',title:'Local fixture B',status:'paused'}])")
    expect(page.get_by_text('Paused')).to_be_visible()
    expect(page.get_by_role('button',name='Local fixture B',exact=False)).to_be_focused()
    limits=page.get_by_role('button',name='Transfer limits')
    limits.press('Enter')
    expect(page.get_by_role('dialog',name='Torrent details')).to_be_visible()
    page.keyboard.press('Escape')
    expect(page.get_by_role('dialog')).to_have_count(0)
    expect(limits).to_be_focused()
    page.get_by_role('button',name='Add torrent').click()
    expect(page.locator('#dm-torrent-source')).to_be_visible()
    page.keyboard.press('Escape')
    page.locator('[data-dm-section="downloads"]').press('Enter')
    expect(page.get_by_role('heading',name='Torrents')).to_have_count(0)
    print('PASS: actual Downloads module route, torrent-only rows, keyboard tabs/focus, IPC fixtures, live refresh, limits and Add Torrent reuse')
    assert ['torrent_manifest_details', {'id': 3}] in page.evaluate('calls')
    assert ['torrent_transfer_details', {'id': 3}] in page.evaluate('calls')
    browser.close()
server.shutdown()
server.server_close()
