"""Browser regression for Download Manager live updates, with a local fixture."""
import functools
import os
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[2]


class Handler(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


with ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Handler, directory=str(ROOT))) as server:
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    origin = f'http://127.0.0.1:{server.server_port}'
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=os.getenv('CDM_PW_BINARY'))
        page = browser.new_page(viewport={'width': 1100, 'height': 720}, reduced_motion='reduce')
        page.route('**/*', lambda route: route.continue_() if route.request.url.startswith(origin + '/') else route.abort())
        page.goto(f'{origin}/CODE_OF_CONDUCT.md')
        page.evaluate("""async () => {
            const {renderDownloadManager,bindDownloadManager,patchDownloadManagerLive} = await import('/app-ui/download-manager/index.js');
            document.body.innerHTML = '<link rel="stylesheet" href="/app-ui/styles.css"><div id="app"></div>';
            const app = document.querySelector('#app');
            window.opens = 0;
            const context = {snapshot:{jobs:[]}, locale:'es', appearance:{theme:'dark'}, onNewDownload:() => opens++};
            const draw = () => {
                app.innerHTML = renderDownloadManager(context);
                bindDownloadManager(context);
            };
            context.onRerender = draw;
            draw();
            window.applyFixture = (jobs) => {
                context.snapshot.jobs = jobs;
                patchDownloadManagerLive(context);
            };
        }""")
        empty = page.locator('.dm-download-empty [data-dm-focus-unified]')
        empty.focus()
        page.evaluate("""() => {
            window.emptyArea = document.querySelector('.dm-download-area');
            for (let i = 0; i < 12; i++)
                applyFixture([{id:7,kind:'torrent',title:'Local torrent fixture',status:'running',progress:i}]);
        }""")
        expect(empty).to_be_focused()
        assert page.evaluate('document.querySelector(".dm-download-area") === emptyArea')

        page.evaluate("""applyFixture([{id:1,kind:'file',title:'Local file fixture',status:'running',progress:21}])""")
        row = page.locator('.dm-download-item[data-dm-select-job="1"]')
        expect(row).to_be_visible()
        metrics = page.evaluate("""() => {
            const row = document.querySelector('.dm-download-item[data-dm-select-job="1"]');
            const stage = row.querySelector('.status-lane-text-stage');
            const leaf = stage.querySelector('.status-lane-current').firstChild;
            const fill = row.querySelector('.dm-progress > i');
            const observer = new MutationObserver(() => {});
            observer.observe(row, {subtree:true,attributes:true,attributeFilter:['aria-selected','aria-valuenow']});
            observer.observe(stage, {subtree:true,childList:true});
            for (let i = 0; i < 12; i++)
                 applyFixture([{id:1,kind:'file',title:'Local file fixture',status:'running',progress:21 + i}]);
            const records = observer.takeRecords();
            observer.disconnect();
            return {sameStatusText: stage.querySelector('.status-lane-current').firstChild === leaf,
                    sameFill: row.querySelector('.dm-progress > i') === fill,
                    selectionWrites: records.filter(r => r.attributeName === 'aria-selected').length,
                    statusNodesReplaced: records.filter(r => r.type === 'childList').length,
                    progressWrites: records.filter(r => r.attributeName === 'aria-valuenow').length};
        }""")
        assert metrics == dict(sameStatusText=True, sameFill=True, selectionWrites=0,
                               statusNodesReplaced=0, progressWrites=11), metrics

        page.evaluate('applyFixture([])')
        expect(row).to_have_count(0)
        empty.press('Enter')
        expect(page.locator('[data-dm-unified-input]')).to_be_focused()
        assert page.evaluate('opens') == 1

        page.locator('[data-dm-section="torrents"]').click()
        expect(page.get_by_role('heading', name='Torrents')).to_be_visible()
        page.locator('[data-dm-section="downloads"]').click()
        expect(empty).to_be_visible()
        print('PASS: empty Downloads preserves focus, live-created action works, status/selection stay stable', metrics)
    server.shutdown()
    thread.join()
