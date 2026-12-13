"""Local UI test for replacing an HTTP link without creating a second download."""
import functools
import os
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[2] / 'dist'


class Handler(SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


with ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Handler, directory=ROOT)) as server, sync_playwright() as pw:
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    origin = f'http://127.0.0.1:{server.server_port}'
    browser = pw.chromium.launch(executable_path=os.getenv('CDM_PW_BINARY'))
    page = browser.new_page(viewport={'width': 1100, 'height': 720}, reduced_motion='reduce')
    page.route('**/*', lambda route: route.continue_() if route.request.url.startswith(origin + '/') else route.abort())
    page.route(origin + '/fixture', lambda route: route.fulfill(content_type='text/html', body='<!doctype html><html><body></body></html>'))
    page.goto(origin + '/fixture')
    page.evaluate("""async () => {
        const {renderDownloadManager, bindDownloadManager} = await import('/app-ui/download-manager/index.js');
        document.body.innerHTML = '<link rel="stylesheet" href="/app-ui/styles.css"><div id="app"></div>';
        const app = document.querySelector('#app');
        window.calls = [];
        const job = {id:42, kind:'file', engine:'http-range', title:'Synthetic ISO', source_url:'https://files.test/item.iso?secret=original', status:'paused', total_bytes:4096, downloaded_bytes:1024};
        const context = {
          snapshot:{jobs:[job]}, locale:'en', appearance:{theme:'dark'},
          invoke:async (name, args) => {
            if (name !== 'renew_http_download_link') throw Error('unexpected action');
            calls.push([name, args]);
            if (calls.length === 1) throw Error('engine failure with secret token');
            job.status = 'queued';
          },
          onRerender:() => { app.innerHTML = renderDownloadManager(context); bindDownloadManager(context); },
        };
        context.onRerender();
    }""")
    page.locator('[data-dm-select-job="42"]').click(button="right")
    page.get_by_role('button', name='Renew link').click()
    dialog = page.get_by_role('dialog', name='Renew link')
    field = dialog.get_by_label('New direct link')
    expect(field).to_be_focused()
    expect(field).to_have_value('')
    expect(dialog).not_to_contain_text('secret=original')
    field.fill('https://files.test/item.iso?expired=1')
    field.press('Enter')
    expect(dialog.get_by_role('status')).to_contain_text('Partial data was kept.')
    expect(dialog).not_to_contain_text('secret token')
    field.fill('https://files.test/item.iso?fresh=2')
    dialog.get_by_role('button', name='Verify and resume').click()
    expect(dialog).to_have_count(0)
    assert page.evaluate('calls') == [
        ['renew_http_download_link', {'id': 42, 'replacement': 'https://files.test/item.iso?expired=1'}],
        ['renew_http_download_link', {'id': 42, 'replacement': 'https://files.test/item.iso?fresh=2'}],
    ]
    server.shutdown()
    print('PASS: link renewal verifies the same job, keeps partials on rejection and accepts a new link')
