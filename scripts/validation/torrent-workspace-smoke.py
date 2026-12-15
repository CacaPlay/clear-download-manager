"""Local Chromium smoke test for the Torrents workspace; no external URLs or native binary.

Run from any cwd with Python Playwright installed. Optional CDM_PW_BINARY and
CDM_TORRENT_SCREENSHOT environment variables override the browser and save a PNG.
CDM_TORRENT_LIGHT_SCREENSHOT saves a light-mode capture of the same fixtures.
"""
import functools
import os
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[2]
fixture_root = os.getenv('CDM_FIXTURE_ROOT', str(ROOT / "dist"))


class Handler(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


server = ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Handler, directory=fixture_root))
threading.Thread(target=server.serve_forever, daemon=True).start()
origin = f'http://127.0.0.1:{server.server_port}'


with sync_playwright() as p:
    browser=p.chromium.launch(executable_path=os.getenv('CDM_PW_BINARY'),args=['--no-sandbox'])
    page=browser.new_page(viewport={'width':1080,'height':720}, reduced_motion='reduce')
    page.set_default_timeout(6000)
    page.route('**/*', lambda route: route.continue_() if route.request.url.startswith(origin + '/') else route.abort())
    page.goto(f'{origin}/CODE_OF_CONDUCT.md')
    page.evaluate("""async () => {
 const {renderDownloadManager,bindDownloadManager,patchDownloadManagerLive} = await import('/app-ui/download-manager/index.js');
 const {applyAppearance} = await import('/app-ui/modules/appearance/index.js');
 document.body.innerHTML = '<link rel="stylesheet" href="/app-ui/styles.css"><div id="app" style="height:100vh"></div>';
 const jobs = [
 {id:3,kind:'torrent',title:'Local fixture A',status:'running',progress:21,totalBytes:100,downloadedBytes:21,destination:'C:/Downloads/Torrents/Local fixture A'},
 {id:2,kind:'torrent',title:'Local fixture B',status:'completed'},
 {id:1,kind:'audio',title:'Not a torrent',status:'completed'}
 ];
 window.calls = [];
 window.toasts = [];
 window.analyzed = [];
 window.statusFailure = false;
 const context = {snapshot:{jobs},locale:'en',appearance:{theme:'dark'},invoke:async (command,args) => {
  calls.push([command,args]);
  if(command==='component_prompt_info') return {installed: !window.engineMissing,
    componentId:'torrent-engine', packageBytes:2048};
  if(command==='install_component_from_catalog') {
    if(args.id!=='torrent-engine') throw Error('Unexpected component transfer');
    window.engineMissing = false;
    return {state:'installed'};
  }
  if(command==='set_job_status') {
   await new Promise((resolve) => window.finishStatus = resolve);
   if (window.statusFailure) throw new Error('Fixture status error');
   context.snapshot.jobs.find(job => job.id === args.id).status = args.status;
  }
  if(command==='set_torrent_file_selection') { window.savedTorrentIndexes=args.selection.indexes; return; }
  if(command==='set_torrent_transfer_limits') return args.settings;
  if(command==='verify_torrent_payload') return 'verified';
  if(command==='job_storage_preview') return {safeForStorageDeletion:true,storageExists:true,finalPaths:['C:/fixture']};
  if(command==='torrent_manifest_details') return {
   verificationAvailable: context.snapshot.jobs.find(j=>j.id===args.id)?.status==='completed',
   selectionFingerprint: args.id===2 && context.snapshot.jobs.find(j=>j.id===2)?.status==='paused' ? 'c'.repeat(64) : null,
   filesStatus: 'available',
   files: args.id === 5 ? [
    {index:1,path:'linux-desktop.iso',bytes:4294967296,selected:true},
    {index:2,path:'SHA256SUMS.txt',bytes:24576,selected:true},
    {index:3,path:'Release notes.pdf',bytes:1551892,selected:false}
   ] : (args.id===4 ? [{index:1,path:'data.zip',bytes:500,selected:true}] : args.id===2 ? [
    {index:1,path:'fake.txt',bytes:5,selected:!window.savedTorrentIndexes || savedTorrentIndexes.includes(1)},
    {index:2,path:'other.txt',bytes:10,selected:!window.savedTorrentIndexes || savedTorrentIndexes.includes(2)}
   ] : [{index:1,path:'fake.txt',bytes:5,selected:true}]),
   trackerStatus:'available',trackers:[{endpoint:'udp://127.0.0.1:3624',tier:1}]
  };
  if(command==='torrent_transfer_details') return {status:'running',limits:{},swarm:{connections:0,seeders:0}};
 },onRerender:()=>draw(),
 onRefresh:async()=>patchDownloadManagerLive(context),
 onAnalyzeSource:(source)=>analyzed.push(source),
 onToast:(message,type)=>toasts.push([message,type])
 };
 function draw() {
  document.querySelector('#app').innerHTML=renderDownloadManager(context);
  bindDownloadManager(context);
 }
 draw();
 window.applyAppearance=(theme,accent)=>{ context.appearance={theme,accent}; applyAppearance(context.appearance, {synchronize:false,updateNativeIcon:false}); draw(); };
 window.applyFixture=(nextJobs)=>{ context.snapshot.jobs=nextJobs; patchDownloadManagerLive(context); };
     }""")
    expect(page.get_by_text('Local fixture A', exact=True)).to_have_count(0)
    expect(page.locator('[data-dm-stat="completed"] strong')).to_have_text('1')
    page.locator('[data-dm-section="torrents"]').press('Enter')
    expect(page.get_by_role('heading',name='Torrents')).to_be_visible()
    expect(page.locator('.dm-torrent-inspector')).to_be_hidden()
    for size in ({"width":1125,"height":742}, {"width":1280,"height":800}):
        page.set_viewport_size(size)
        workspace = page.locator('.dm-torrent-workspace').bounding_box()
        queue = page.locator('.dm-torrent-jobs').bounding_box()
        assert queue['height'] >= workspace['height'] - 5, (queue, workspace)
        page.get_by_role('button', name='Show details').click()
        expect(page.get_by_text('fake.txt')).to_be_visible()
        inspector = page.locator('.dm-torrent-inspector')
        bounds = inspector.bounding_box()
        for name in ('Connections', 'Trackers', 'Info', 'Activity', 'Files'):
            page.get_by_role('tab', name=name).click()
            assert inspector.bounding_box() == bounds, (name, bounds, inspector.bounding_box())
        page.locator('.dm-torrent-action-menu summary').click()
        page.locator('[data-dm-torrent-search]').click()
        expect(page.locator('.dm-torrent-action-menu')).not_to_have_attribute('open', '')
        page.locator('.dm-torrent-action-menu summary').click()
        page.keyboard.press('Escape')
        expect(page.locator('.dm-torrent-action-menu')).not_to_have_attribute('open', '')
        page.get_by_role('button', name='Hide details').click()
        expect(inspector).to_be_hidden()
    page.get_by_role('button', name='Show details').click()
    expect(page.get_by_text('Not a torrent')).to_have_count(0)
    splitter = page.get_by_role('separator', name='Resize transfers and details')
    queue_panel = page.locator('.dm-torrent-jobs')
    details_panel = page.locator('.dm-torrent-inspector')
    expect(splitter).to_have_css('cursor', 'row-resize')
    top_before = queue_panel.bounding_box()['height']
    bottom_before = details_panel.bounding_box()['height']
    splitter.hover()
    page.mouse.down()
    box = splitter.bounding_box()
    page.mouse.move(box['x'] + 40, box['y'] + 55, steps=6)
    page.mouse.up()
    assert queue_panel.bounding_box()['height'] > top_before + 30
    assert details_panel.bounding_box()['height'] < bottom_before - 30
    splitter.press('ArrowUp')
    assert int(splitter.get_attribute('aria-valuenow')) < top_before + 48
    splitter.dblclick()
    assert abs(queue_panel.bounding_box()['height'] - top_before) < 2, (top_before, queue_panel.bounding_box(), splitter.evaluate("el => el.parentElement.style.cssText"))

    name_header = page.locator('th[data-col="name"]')
    status_header = page.locator('th[data-col="statusLabel"]')
    col = page.get_by_role('separator', name='Resize column: Name')
    expect(col).to_have_css('cursor', 'col-resize')
    name_before = name_header.bounding_box()['width']
    status_before = status_header.bounding_box()['width']
    col.hover()
    page.mouse.down()
    box = col.bounding_box()
    page.mouse.move(box['x'] - 45, box['y'] + 8, steps=6)
    page.mouse.up()
    assert name_header.bounding_box()['width'] < name_before - 30
    assert status_header.bounding_box()['width'] > status_before + 30
    assert abs(page.locator('.dm-torrent-queue td').first.bounding_box()['width'] - name_header.bounding_box()['width']) < 1
    page.get_by_role('searchbox', name='Search torrents').fill('Fixture A')
    assert name_header.bounding_box()['width'] < name_before - 30
    page.get_by_role('searchbox', name='Search torrents').fill('')
    col.dblclick()
    assert abs(name_header.bounding_box()['width'] - name_before) < 2
    page.locator('[data-dm-workspace-torrent="3"]').click(button='right')
    page.get_by_role('button', name='Open folder').click()
    assert ['reveal_local_file', {'path': 'C:/Downloads/Torrents/Local fixture A'}] in page.evaluate('calls')
    search = page.get_by_role('searchbox', name='Search torrents')
    search.fill('fixture b')
    expect(page.locator('[data-dm-workspace-torrent="3"]')).to_have_count(0)
    expect(page.locator('[data-dm-workspace-torrent="2"]')).to_be_visible()
    status_filter = page.get_by_role('combobox', name='Transfer state')
    status_filter.select_option('running')
    expect(page.get_by_text('No matching torrents')).to_be_visible()
    search.fill('')
    expect(page.locator('[data-dm-workspace-torrent="3"]')).to_be_visible()
    status_filter.select_option('all')
    expect(page.locator('[data-dm-workspace-torrent="2"]')).to_be_visible()

    page.locator('.dm-host').dispatch_event('drop', {'dataTransfer': page.evaluate_handle('''() => {
      const data = new DataTransfer(); data.setData('text/plain', 'https://example.org/file.zip'); return data;
    }''')})
    assert page.evaluate('analyzed') == []
    assert 'magnet' in page.evaluate('toasts.at(-1)[0]')
    magnet = 'magnet:?xt=urn:btih:' + 'a' * 40
    page.locator('.dm-host').dispatch_event('drop', {'dataTransfer': page.evaluate_handle('''source => {
      const data = new DataTransfer(); data.setData('text/plain', source); return data;
    }''', magnet)})
    expect(page.locator('#dm-torrent-source')).to_have_value(magnet)
    page.keyboard.press('Escape')
    expect(page.get_by_role('heading', name='Torrents')).to_be_visible()
    files=page.get_by_role('tab',name='Files')
    files.press('ArrowRight')
    connections=page.get_by_role('tab',name='Connections')
    expect(connections).to_be_focused()
    expect(page.get_by_text('Connected seeders',exact=True)).to_be_visible()
    connections.press('ArrowRight')
    trackers=page.get_by_role('tab',name='Trackers')
    expect(trackers).to_be_focused()
    expect(page.get_by_text('udp://127.0.0.1:3624')).to_be_visible()
    trackers.press('ArrowRight')
    expect(page.get_by_role('tab',name='Info')).to_be_focused()
    expect(page.get_by_text('Save location',exact=True)).to_be_visible()
    page.get_by_role('tab',name='Info').press('End')
    expect(page.get_by_role('tab',name='Activity')).to_be_focused()
    expect(page.locator('.dm-torrent-activity')).to_be_visible()
    page.get_by_role('tab',name='Trackers').click()

    page.get_by_role('button',name='Local fixture B',exact=False).click()
    expect(page.get_by_role('heading',name='Local fixture B')).to_be_visible()
    expect(page.locator('[data-dm-workspace-torrent="2"]')).to_have_attribute('aria-pressed', 'true')
    expect(page.locator('[data-dm-workspace-torrent="3"]')).to_have_attribute('aria-pressed', 'false')
    expect(page.get_by_text('udp://127.0.0.1:3624')).to_be_visible()
    page.evaluate("applyFixture([{id:2,kind:'torrent',title:'Local fixture B',status:'paused'}])")
    expect(page.locator('[data-dm-workspace-torrent="2"]').locator('xpath=ancestor::tr').locator('[data-dm-torrent-state]')).to_contain_text('Paused')
    expect(page.locator('[data-dm-workspace-torrent="2"]')).to_be_focused()
    page.get_by_role('tab',name='Files').click()
    page.get_by_role('checkbox',name='fake.txt').uncheck()
    page.get_by_role('checkbox',name='other.txt').uncheck()
    expect(page.get_by_role('button',name='Save selection')).to_be_disabled()
    page.get_by_role('checkbox',name='other.txt').check()
    page.get_by_role('button',name='Save selection').click()
    expect(page.get_by_role('checkbox',name='fake.txt')).not_to_be_checked()
    assert ['set_torrent_file_selection', {'id':2,'selection':{'fingerprint':'c'*64,'indexes':[2]}}] in page.evaluate('calls')
    # Select the same job by keyboard context menu, independent of previous disclosure state.
    menu = page.locator('.dm-torrent-action-menu')
    if menu.get_attribute('open') is None:
        menu.locator('summary').press('Enter')
    expect(menu).to_have_attribute('open', '')
    page.get_by_role('button',name='Remove torrent').click()
    expect(page.get_by_role('dialog')).to_be_visible()
    expect(page.locator('[data-dm-confirm-delete="storage"]')).to_be_disabled()
    assert ['job_storage_preview', {'id':2}] in page.evaluate('calls')
    assert not any(call[0]=='delete_download_job' for call in page.evaluate('calls'))
    page.keyboard.press('Escape')
    menu = page.locator('.dm-torrent-action-menu')
    if menu.get_attribute('open') is None:
        menu.locator('summary').press('Enter')
    limits=page.get_by_role('button',name='Transfer limits')
    limits.press('Enter')
    expect(page.get_by_role('dialog',name='Torrent details')).to_be_visible()
    page.get_by_label('Download cap (KiB/s)').fill('256')
    page.get_by_label('Upload cap (KiB/s)').fill('128')
    page.get_by_label('Seed after completion (minutes)').fill('1')
    page.get_by_role('button',name='Save limits').click()
    expect(page.get_by_text('Limits saved.')).to_be_visible()
    assert ['set_torrent_transfer_limits', {'id': 2, 'settings': {'maxPeers':None,'downloadBytesPerSecond':262144,'uploadBytesPerSecond':131072,'seedMinutes':1}}] in page.evaluate('calls')
    page.keyboard.press('Escape')
    expect(page.get_by_role('dialog')).to_have_count(0)
    expect(page.locator('.dm-torrent-action-menu summary')).to_be_focused()
    page.evaluate("window.engineMissing = true")
    page.get_by_role('button',name='Add torrent').click()
    optional_dialog = page.locator('dialog:modal')
    expect(optional_dialog).to_be_visible()
    expect(page.locator('#dm-torrent-source')).to_have_count(0)
    optional_dialog.locator('button.primary').click()
    expect(page.locator('#dm-torrent-source')).to_be_visible()
    assert ['install_component_from_catalog', {'id':'torrent-engine'}] in page.evaluate('calls')
    page.keyboard.press('Escape')
    page.locator('[data-dm-section="downloads"]').press('Enter')
    expect(page.get_by_role('heading',name='Torrents')).to_have_count(0)
    print('PASS: actual Downloads module route, torrent-only rows, keyboard tabs/focus, IPC fixtures, live refresh, limits and Add Torrent reuse')
    assert ['torrent_manifest_details', {'id': 3}] in page.evaluate('calls')
    assert ['torrent_transfer_details', {'id': 3}] in page.evaluate('calls')
    page.locator('[data-dm-section="torrents"]').click()
    page.get_by_role('tab', name='Files').click()
    expect(page.get_by_text('fake.txt')).to_be_visible()
    page.evaluate("""applyFixture([
      {id:5,kind:'torrent',title:'Linux image',status:'running',progress:42,speedBps:3276800,etaSeconds:252,destination:'C:/Downloads/Torrents/Linux image'},
      {id:4,kind:'torrent',title:'Open media collection',status:'paused',progress:67},
      {id:2,kind:'torrent',title:'Project archive',status:'completed'}
    ])""")
    expect(page.locator('[data-dm-workspace-torrent="4"] [data-file-asset="archive"]')).to_be_visible()
    page.locator('[data-dm-workspace-torrent="5"]').click()
    expect(page.get_by_role('heading', name='Linux image')).to_be_visible()
    expect(page.get_by_text('linux-desktop.iso')).to_be_visible()
    columns = page.locator('.dm-torrent-queue thead th').all_text_contents()
    assert columns[:3] == ['Name', 'Status', 'Size'], columns
    row = page.locator('[data-dm-workspace-torrent="5"]')
    expect(row.locator('[data-file-asset="disk"]')).to_be_visible()
    expect(row.locator('xpath=ancestor::tr').locator('[data-dm-torrent-state]')).to_have_text('Downloading')
    expect(page.locator('.dm-torrent-file-table [data-file-asset="pdf"]')).to_be_visible()

    transfer_table = page.get_by_role('table', name='Transfers')
    expect(transfer_table.get_by_role('columnheader', name='Progress')).to_be_visible()
    expect(transfer_table.get_by_role('columnheader', name='Speed')).to_be_visible()
    expect(transfer_table.get_by_role('columnheader', name='ETA')).to_be_visible()
    first_row = transfer_table.get_by_role('row').filter(has_text='Linux image')
    expect(first_row.locator('.dm-torrent-queue-eta')).to_have_text('4m 12s')
    for width, height in [(1123, 714), (1920, 1080), (2560, 1440)]:
        page.set_viewport_size({'width': width, 'height': height})
        assert page.locator('.dm-torrent-queue-scroll').evaluate("e => e.scrollWidth <= e.clientWidth + 1"), (width, height)
        assert page.locator('.dm-torrent-inspector').bounding_box()['height'] > 190, (width, height)
    page.set_viewport_size({'width': 1080, 'height': 720})
    expect(first_row.locator('[data-icon="magnet"]')).to_have_count(0)
    assert page.locator('.dm-torrent-inspector').evaluate("e => e.getBoundingClientRect().top > e.previousElementSibling.getBoundingClientRect().top")
    meter = first_row.get_by_role('progressbar')
    expect(meter).to_be_visible()
    expect(meter).to_have_attribute('aria-valuenow', '42')
    expect(page.locator('[data-dm-torrent-count]')).to_have_text('3')

    pause = page.get_by_role('button', name='Pause: Linux image')
    pause.press('Enter')
    expect(pause).to_have_attribute('aria-disabled', 'true')
    pause.press('Enter')
    assert [call for call in page.evaluate('calls') if call[0] == 'set_job_status'] == [
        ['set_job_status', {'id': 5, 'status': 'paused'}]
    ]
    page.evaluate('finishStatus()')
    resume = page.get_by_role('button', name='Resume: Linux image')
    expect(resume).to_be_focused()
    expect(page.get_by_role('heading', name='Linux image')).to_be_visible()
    expect(page.locator('[data-dm-workspace-torrent="5"]').locator('xpath=ancestor::tr').locator('[data-dm-torrent-state]')).to_contain_text('Paused')
    expect(page.get_by_role('button', name='Resume: Project archive')).to_have_count(0)

    page.evaluate('window.statusFailure = true')
    resume.press('Enter')
    page.evaluate('finishStatus()')
    expect(resume).to_be_focused()
    expect(resume).to_have_attribute('aria-disabled', 'false')
    expect(page.locator('[data-dm-workspace-torrent="5"]').locator('xpath=ancestor::tr').locator('[data-dm-torrent-state]')).to_contain_text('Paused')
    assert 'Fixture status error' in page.evaluate('toasts.at(-1)[0]')

    page.evaluate('window.statusFailure = false')
    resume.press('Enter')
    page.evaluate('finishStatus()')
    expect(pause).to_be_focused()
    expect(page.locator('[data-dm-workspace-torrent="5"]').locator('xpath=ancestor::tr').locator('[data-dm-torrent-state]')).to_contain_text('Downloading')
    other_resume = page.get_by_role('button', name='Resume: Open media collection')
    other_resume.press('Enter')
    page.evaluate('finishStatus()')
    expect(page.get_by_role('button', name='Pause: Open media collection')).to_be_focused()
    expect(page.get_by_role('heading', name='Linux image')).to_be_visible()
    assert [call[1] for call in page.evaluate('calls') if call[0] == 'set_job_status'][-1] == {'id': 4, 'status': 'running'}
    page.evaluate("""applyFixture([
      {id:5,kind:'torrent',title:'Linux image',status:'running',progress:42,speedBps:3276800,etaSeconds:252,destination:'C:/Downloads/Torrents/Linux image'},
      {id:4,kind:'torrent',title:'Open media collection',status:'paused',progress:67},
      {id:2,kind:'torrent',title:'Project archive',status:'completed'}
    ])""")

    jobs = page.locator('.dm-torrent-jobs')
    icon = page.locator('[data-nav-icon="torrents"]')
    mask = icon.evaluate("e => [getComputedStyle(e, '::before').maskImage, getComputedStyle(e, '::after').maskImage]")
    for url, suffix in zip(mask, ('base', 'accent')):
        assert url.endswith(f'/torrents-{suffix}.svg")'), url
        assert page.request.get(url[5:-2]).ok, url
    for theme, screenshot_var in [('dark', 'CDM_TORRENT_SCREENSHOT'), ('light', 'CDM_TORRENT_LIGHT_SCREENSHOT')]:
        vals = []
        for accent in ['#14bd68', '#24b8e8']:
            page.evaluate('([theme,accent])=>applyAppearance(theme,accent)', [theme, accent])
            expect(page.locator('.dm-host')).to_have_attribute('data-dm-theme', theme)
            expect(page.get_by_text('linux-desktop.iso')).to_be_visible()
            vals.append((
                jobs.evaluate('e => getComputedStyle(e).backgroundColor'),
                icon.evaluate("e => getComputedStyle(e, '::after').backgroundColor"),
            ))
        assert vals[0][0] == vals[1][0] and vals[0][1] != vals[1][1], vals
        if theme == 'light':
            assert page.locator('[data-dm-add-torrent]').evaluate(
                "e => getComputedStyle(e).backgroundColor !== getComputedStyle(e.closest('.dm-host')).backgroundColor"
            )
        selected_row = page.locator('[data-dm-workspace-torrent="5"]')
        assert selected_row.evaluate("e => getComputedStyle(e.closest('tr')).borderInlineStartWidth") == '0px'
        assert selected_row.evaluate("e => getComputedStyle(e.closest('tr')).backgroundColor !== getComputedStyle(e.closest('.dm-torrent-jobs')).backgroundColor")
        button = selected_row
        page.keyboard.press('Tab')
        button.focus()
        assert button.evaluate("e => e.matches(':focus-visible') && getComputedStyle(e).outlineWidth === '2px'")
        job_table = page.locator('.dm-torrent-queue')
        job_table.evaluate('el => window.testTorrentQueueNode = el')
        page.locator('.dm-torrent-jobs').click(position={'x': 4, 'y': 4})
        assert job_table.evaluate('el => window.testTorrentQueueNode === el')
        if os.getenv(screenshot_var):
            page.screenshot(path=os.environ[screenshot_var], animations='disabled')
    page.set_viewport_size({'width': 540, 'height': 700})
    content = page.locator('.dm-zen-content')
    assert content.evaluate('e => e.scrollWidth <= e.clientWidth + 1')
    expect(page.get_by_text('linux-desktop.iso')).to_be_visible()
    page.evaluate("applyFixture([{id:5,kind:'torrent',title:'Linux image',status:'running',stage:'Compartiendo'}])")
    expect(page.locator('[data-dm-workspace-torrent="5"]').locator('xpath=ancestor::tr').locator('[data-dm-torrent-state]')).to_contain_text('Seeding')
    expect(first_row).to_contain_text('100%')
    pause.focus()
    page.evaluate("applyFixture([{id:5,kind:'torrent',title:'Linux image',status:'completed'}])")
    expect(page.locator('[data-dm-workspace-torrent="5"]')).to_be_focused()
    expect(page.locator('[data-dm-torrent-status="5"]')).to_be_hidden()
    page.get_by_role('button',name='Verify files').press('Enter')
    expect(page.get_by_text('All pieces match. Files were not modified.')).to_be_visible()
    assert ['verify_torrent_payload',{'id':5}] in page.evaluate('calls')
    page.evaluate("applyFixture([{id:5,kind:'torrent',title:'Linux image',status:'failed'}])")
    retry = page.get_by_role('button', name='Retry: Linux image')
    retry.press('Enter')
    page.evaluate('finishStatus()')
    expect(pause).to_be_focused()
    assert [call[1] for call in page.evaluate('calls') if call[0] == 'set_job_status'][-1] == {'id': 5, 'status': 'running'}
    page.set_viewport_size({'width': 1080, 'height': 720})
    page.locator('[data-dm-section="downloads"]').click()
    expect(page.locator('[data-dm-stat="running"] strong')).to_have_text('0')
    page.evaluate("applyFixture([{id:5,kind:'torrent',title:'Linux image',status:'running',speedBps:5000},{id:9,kind:'file',title:'HTTP fixture',status:'running',speedBps:1000}])")
    expect(page.locator('[data-dm-stat="running"] strong')).to_have_text('1')
    expect(page.get_by_text('Linux image')).to_have_count(0)
    print('PASS: isolated queue and counts, folder, supported drops, pause/resume/retry, simulated error and keyboard focus')
    # Drive identical snapshots through both real surfaces so CSS overrides and
    # live behavior cannot drift despite sharing the same markup.
    file_progress = page.locator('.dm-download-item[data-dm-select-job="10"] .dm-item-progress')
    torrent_progress = page.locator('.dm-torrent-queue tr:has([data-dm-workspace-torrent="11"]) .dm-torrent-progress')
    scenarios = [
        ('running', {'progress': 40}),
        ('paused', {'progress': 40}),
        ('queued', {'progress': 40}),
        ('failed', {'progress': 40}),
        ('cancelled', {'progress': 40}),
        ('completed', {}),
        ('running', {'progress': 40, 'progressEstimated': True}),
        ('running', {'indeterminate': True}),
    ]
    def progress_state(locator):
        return locator.evaluate("""p => {
          const bar = p.querySelector('[role="progressbar"]');
          const fill = bar.querySelector('i');
          const style = getComputedStyle(fill);
          return { now: bar.getAttribute('aria-valuenow'), text: p.textContent.trim(),
                   estimated: bar.classList.contains('is-estimated'), color: style.backgroundColor,
                   track: getComputedStyle(bar).backgroundColor, ratio: fill.style.getPropertyValue('--dm-progress-ratio'),
                   animation: style.animationName, transition: style.transitionDuration };
        }""")
    for theme in ('dark', 'light'):
        page.evaluate('theme => applyAppearance(theme, "#24b8e8")', theme)
        for mode in ('on', 'reduced', 'off'):
            page.evaluate("mode => document.documentElement.dataset.motionMode = mode", mode)
            for status, props in scenarios:
                def fixtures(kind, job_id):
                    return dict(id=job_id, kind=kind, title=kind, status=status, **props)
                page.locator('[data-dm-section="downloads"]').click()
                page.evaluate('jobs => applyFixture(jobs)', [fixtures('file', 10), fixtures('torrent', 11)])
                regular = progress_state(file_progress)
                page.locator('[data-dm-section="torrents"]').click()
                torrent = progress_state(torrent_progress)
                # On the first render, completed color and duration, current ratio,
                # labels and reduced/indeterminate motion match exactly.
                assert torrent == regular, (theme, mode, status, props, regular, torrent)
                if props.get('indeterminate'):
                    assert torrent['now'] is None and torrent['text'] == '—'
                    assert (torrent['animation'] != 'none') == (mode == 'on')
                if mode != 'on':
                    assert torrent['transition'] == '0s'
            page.evaluate("""applyFixture([{id:11,kind:'torrent',title:'torrent',status:'running',progress:48}])""")
            page.evaluate("""window.torrentFill = document.querySelector('.dm-torrent-progress i')""")
            page.evaluate("""applyFixture([{id:11,kind:'torrent',title:'torrent',status:'running',progress:59}])""")
            assert torrent_progress.evaluate("p => p.querySelector('i') === window.torrentFill && p.querySelector('i').style.getPropertyValue('--dm-progress-duration') !== ''")
    print('PASS: normal and torrent progress share palette, estimates, reduced motion and live fill identity')
    # The harness above bypasses main.js. The distributed entry point must
    # exercise the real render/locale handoff and the global error screen.
    for theme in ('dark', 'light'):
        app = browser.new_page(viewport={'width': 1100, 'height': 720}, locale='es-DO', color_scheme=theme)
        app.set_default_timeout(5000)
        app.route('**/*', lambda route: route.continue_() if route.request.url.startswith(origin + '/') else route.abort())
        app.goto(f'{origin}/?preview=1&accent=%2324b8e8')
        expect(app.locator('.dm-host')).to_have_attribute('data-dm-theme', theme)
        for section in ('torrents', 'news', 'downloads'):
            nav = app.locator(f'[data-dm-section="{section}"]')
            nav.click()
            if section == 'news':
                expect(app.locator('.dm-news-page')).to_be_visible()
            if section == 'torrents':
                expect(app.get_by_role('heading', name='Torrents')).to_be_visible()
            expect(app.locator('.fatal-screen')).to_have_count(0)
            app.wait_for_function(
                "(selector) => { const e = document.querySelector(selector); "
                "return e?.classList.contains('is-active') && getComputedStyle(e, '::before').content === 'none'; }",
                arg=f'[data-dm-section="{section}"]',
            )
            assert nav.evaluate("e => getComputedStyle(e, '::after').content !== 'none'"), (theme, section)
            assert nav.evaluate("e => !e.matches(':focus-visible')"), (theme, section, 'pointer')
            app.keyboard.press('Tab')
            nav.focus()
            assert nav.evaluate("e => e.matches(':focus-visible') && getComputedStyle(e).outlineWidth === '2px'"), (theme, section)
        app.close()
    print('PASS: neutral surfaces, themed magnet, layout, progress and packaged app navigation through News')
    browser.close()
server.shutdown()
server.server_close()
