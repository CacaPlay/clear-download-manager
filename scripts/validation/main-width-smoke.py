"""Widths from the Windows report, using CDM's built search and download views."""
import functools
import os
import threading
from contextlib import contextmanager
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import sync_playwright


class Handler(SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


@contextmanager
def running_server(handler):
    with ThreadingHTTPServer(('127.0.0.1', 0), handler) as server:
        worker = threading.Thread(target=server.serve_forever)
        worker.start()
        try:
            yield server
        finally:
            # Stop polling before the context closes the socket (notably on Windows).
            server.shutdown()
            worker.join()


root = Path(__file__).resolve().parents[2] / 'dist'
handler = functools.partial(Handler, directory=root)
with running_server(handler) as server, sync_playwright() as p:
    origin = f'http://127.0.0.1:{server.server_port}'
    browser = p.chromium.launch(executable_path=os.environ.get('CDM_PW_BINARY'), args=['--no-sandbox'])
    page = browser.new_page(reduced_motion='reduce')
    page.route('**/*', lambda route: route.continue_() if route.request.url.startswith(origin + '/') else route.abort())
    page.route(origin + '/width-fixture', lambda route: route.fulfill(
        content_type='text/html', body='<!doctype html><html><body></body></html>'))
    page.goto(origin + '/width-fixture')
    page.evaluate("""async () => {
      const {renderDownloadManager,bindDownloadManager} = await import('/app-ui/download-manager/index.js');
      document.body.innerHTML = '<link rel="stylesheet" href="/app-ui/styles.css"><div id="app" style="height:100vh"></div>';
      const job = {id:1, title:'Long example title',status:'completed',kind:'video', downloaded_bytes:500,total_bytes:500};
      const context = {snapshot:{jobs:[job]},locale:'es',appearance:{theme:'dark'},
        invoke: async () => {}, onRerender: () => draw()};
      function draw() {
        const app = document.querySelector('#app');
        app.innerHTML = renderDownloadManager(context);
        bindDownloadManager(context);
      }
      window.drawWidthFixture = (theme) => {
        context.appearance.theme = theme;
        draw();
      };
      draw();
    }""")
    page.locator('[data-dm-nav-toggle]').click()
    for theme in ('dark', 'light'):
        for width in (900, 1123, 1220, 1400):
            page.set_viewport_size({'width':width, 'height':714})
            page.evaluate('theme => drawWidthFixture(theme)', theme)
            search = page.locator('[data-dm-unified-input]')
            search.fill('anime amv')
            bar = page.locator('.dm-zen-top').bounding_box(timeout=2500)
            results = page.locator('.dm-unified-suggestions').bounding_box(timeout=2500)
            assert results and bar
            assert results['x'] + results['width'] <= bar['x'] + bar['width'] + 1, (theme, width, results, bar)
            search.press('Escape')
            controls = page.locator('.dm-zen-secondary-row').bounding_box(timeout=2500)
            row = page.locator('.dm-download-item').first.bounding_box(timeout=2500)
            assert row and controls
            assert abs((row['x'] + row['width']) - (controls['x'] + controls['width'])) <= 2, (theme, width, row, controls)
    browser.close()
print('Search popup and download rows fit the expanded navigation in both themes.')
