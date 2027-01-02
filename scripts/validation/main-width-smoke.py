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
        content_type='text/html', body='<!doctype html><html><head><meta charset="utf-8"><link rel="stylesheet" href="/app-ui/styles.css"></head><body></body></html>'))
    page.goto(origin + '/width-fixture')
    page.evaluate("""async () => {
      const {renderDownloadManager,bindDownloadManager} = await import('/app-ui/download-manager/index.js');
      const {localizeDom} = await import('/app-ui/modules/i18n/runtime.js');
      const {saveLocale} = await import('/app-ui/modules/i18n/index.js');
      document.body.innerHTML = '<div id="app" style="height:100vh"></div>';
      const job = {id:1, title:'Long example title with enough characters to verify that widening the window reveals much more of the original download name',status:'completed',kind:'video', downloaded_bytes:500,total_bytes:500};
      const processing = {id:2,title:'Processing sample',status:'running',stage:'Convirtiendo',kind:'video',downloaded_bytes:0};
      const context = {snapshot:{jobs:[job, processing]},locale:'es',appearance:{theme:'dark'},
        invoke: async () => {}, onRerender: () => draw()};
      function draw() {
        const app = document.querySelector('#app');
        app.innerHTML = renderDownloadManager(context);
        bindDownloadManager(context);
        localizeDom(app, context.locale);
      }
      window.drawWidthFixture = (theme, locale, textScale) => {
        context.appearance.theme = theme;
        context.appearance.textScale = textScale;
        context.locale = locale;
        saveLocale(locale);
        draw();
      };
      draw();
    }""")
    assert page.locator('.dm-zen-nav').evaluate('(nav) => !nav.classList.contains("is-collapsed")')
    for theme, locale, text_scale in (('dark', 'es', 100), ('light', 'en', 100), ('light', 'es', 120)):
        title_widths = []
        for width in (900, 1123, 1220, 1400, 2048):
            page.set_viewport_size({'width':width, 'height':714})
            page.evaluate('args => drawWidthFixture(...args)', [theme, locale, text_scale])
            search = page.locator('[data-dm-unified-input]')
            if width >= 1123:
                assert page.locator('.dm-nav-wordmark').evaluate('''(node) => {
                  const lines = Array.from(node.querySelectorAll('strong > span'));
                  const maxX = node.closest('.dm-zen-nav').getBoundingClientRect().right - 8;
                  return lines.length === 2 && lines.every((line) => {
                    const range = new Range();
                    range.selectNodeContents(line);
                    return range.getClientRects().length === 1 &&
                      range.getBoundingClientRect().right <= maxX;
                  });
                }'''), (theme, width, 'wordmark wrapped or clipped')
                assert page.locator('[data-dm-open-complements]').evaluate('''(button) => {
                  const label = button.querySelector('.dm-nav-label');
                  return label.scrollWidth <= label.clientWidth &&
                    button.getBoundingClientRect().right - label.getBoundingClientRect().right >= 10;
                }'''), (theme, width, 'add-ons padding')
            field = page.locator('.dm-unified-input-wrap').bounding_box()
            action = page.locator('[data-dm-unified-submit]').bounding_box()
            assert page.locator('[data-dm-unified-submit]').inner_text().strip() == ('Analyze' if locale == 'en' else 'Analizar'), (theme, width, locale, page.locator('[data-dm-unified-submit]').inner_text())
            group = page.locator('.dm-unified-controls').bounding_box()
            assert field and action and group
            assert 2 <= action['x'] - (field['x'] + field['width']) <= 6, (theme, width, 'inset button separation')
            assert group['x'] <= field['x'] and action['x'] + action['width'] <= group['x'] + group['width'], (theme, width, 'integrated search group')
            assert abs(field['height'] - action['height']) <= 2, (theme, width, 'button height')
            search.fill('anime amv')
            page.locator('.dm-unified-suggestions').wait_for(state='visible', timeout=3000)
            bar = page.locator('.dm-zen-top').bounding_box(timeout=2500)
            results = page.locator('.dm-unified-suggestions').bounding_box(timeout=2500)
            assert results and bar
            assert results['x'] + results['width'] <= bar['x'] + bar['width'] + 1, (theme, width, results, bar)
            search.press('Escape')
            controls = page.locator('.dm-zen-secondary-row').bounding_box(timeout=2500)
            row = page.locator('.dm-download-item').first.bounding_box(timeout=2500)
            assert row and controls
            assert abs((row['x'] + row['width']) - (controls['x'] + controls['width'])) <= 2, (theme, width, row, controls)
            assert page.locator('.dm-download-item').evaluate_all('''rows => rows.every(row => {
              let center = row.parentElement;
              while (center && !getComputedStyle(center).containerName.split(' ').includes('download-center')) center = center.parentElement;
              if (!center) return false;
              const width = center.clientWidth - parseFloat(getComputedStyle(center).paddingLeft) - parseFloat(getComputedStyle(center).paddingRight);
              const oldTracks = width <= 560 ? '4.45rem minmax(0,1fr) 5.8rem 3rem 5.1rem 4.5rem'
                : width <= 760 ? '4.8rem minmax(5rem,1fr) minmax(6rem,1.35fr) 3rem 5.5rem 4.8rem'
                : width <= 980 ? '4.7rem minmax(9rem,1.2fr) minmax(8rem,1.4fr) 3.1rem 4.5rem 3.2rem'
                : '5.7rem minmax(11.5rem,1.6fr) minmax(10.5rem,1.4fr) 2.8rem 5.6rem 3.2rem';
              const measure = () => ['.dm-item-body', '.dm-item-progress .dm-progress', '.dm-item-percentage', '.dm-item-actions']
                .map(selector => row.querySelector(selector).getBoundingClientRect());
              const now = measure();
              const previousStyle = row.getAttribute('style');
              row.style.setProperty('grid-template-columns', oldTracks, 'important');
              const old = measure();
              if (previousStyle === null) row.removeAttribute('style');
              else row.setAttribute('style', previousStyle);
              const ratio = now[1].width / old[1].width;
              return ratio >= .81 && ratio <= .88 && now[0].width > old[0].width &&
                Math.abs(now[1].right - old[1].right) < 1 &&
                Math.abs(now[2].left - old[2].left) < 1 && Math.abs(now[3].right - old[3].right) < 1;
            })'''), (theme, width, 'progress must shorten from the left')
            title = page.locator('[data-dm-select-job="1"] .dm-item-name > strong')
            # Keep full, accessible text in the DOM; CSS, not a character limit,
            # determines what fits while retaining a gap to the progress track.
            assert 'more of the original download name' in title.text_content()
            cap = title.evaluate('''node => {
              const style = getComputedStyle(node);
              const progress = node.closest('article').querySelector('.dm-item-progress .dm-progress');
              return [node.clientWidth, node.scrollWidth, style.textOverflow,
                progress.getBoundingClientRect().left - node.getBoundingClientRect().right];
            }''')
            assert cap[2] == 'ellipsis' and cap[3] >= 5, (theme, width, cap)
            title_widths.append(cap)
        assert title_widths[-1][0] - title_widths[1][0] > 150, title_widths
        assert title_widths[1][1] > title_widths[1][0], title_widths
        processing_row = page.locator('.dm-download-item').filter(has_text='Processing sample')
        assert processing_row.locator('.dm-item-transfer').inner_text().strip() == '—'
        assert processing_row.locator('.dm-item-status').inner_text() == ('Processing…' if locale == 'en' else 'Procesando…')
    page.locator('[data-dm-toggle="inspector"]').click()
    assert page.locator('.dm-inspector-tabs button').all_inner_texts() == ['Resumen', 'Archivos', 'Diagnóstico']
    page.locator('[data-dm-inspector-tab="connections"]').click()
    page.locator('.dm-inspector-log-details summary').click()
    assert page.locator('.dm-inspector-log').is_visible()
    page.locator('.dm-inspector [data-dm-toggle="inspector"]').click()
    page.locator('[data-dm-add-menu-toggle]').click()
    assert page.locator('[data-dm-add-menu]').is_visible()
    page.locator('[data-dm-selection-toggle]').click()
    page.locator('[data-dm-add-menu]').wait_for(state='hidden')
    browser.close()
print('Search popup and download rows fit the expanded navigation in both themes.')
