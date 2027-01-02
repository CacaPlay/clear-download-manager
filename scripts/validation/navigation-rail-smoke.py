"""Exercise the real CDM navigation render/bind loop in local Chromium."""
import functools
import os
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import expect, sync_playwright


class Handler(SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


root = Path(os.environ.get('CDM_FIXTURE_ROOT', Path(__file__).resolve().parents[2] / 'dist'))
handler = functools.partial(Handler, directory=root)
with ThreadingHTTPServer(('127.0.0.1', 0), handler) as server, sync_playwright() as p:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    origin = f'http://127.0.0.1:{server.server_port}'
    browser = p.chromium.launch(executable_path=os.environ.get('CDM_PW_BINARY'), args=['--no-sandbox'])
    page = browser.new_page(viewport={'width': 1120, 'height': 740}, reduced_motion='reduce')
    page.route('**/*', lambda route: route.continue_() if route.request.url.startswith(origin + '/') else route.abort())
    page.route(origin + '/nav-fixture', lambda route: route.fulfill(
        content_type='text/html', body='<!doctype html><html><head><meta charset="utf-8"></head><body></body></html>'))
    page.goto(origin + '/nav-fixture')
    page.evaluate("""async () => {
      const {renderDownloadManager,bindDownloadManager} = await import('/app-ui/download-manager/index.js');
      document.body.innerHTML = '<link rel="stylesheet" href="/app-ui/styles.css"><div id="app" style="height:100vh"></div>';
      const context = {snapshot:{jobs:[]}, locale:'en', appearance:{theme:'dark'},
        invoke: async () => {}, onRerender: () => draw()};
      function draw() {
        const app = document.querySelector('#app');
        app.innerHTML = renderDownloadManager(context);
        bindDownloadManager(context);
      }
      window.drawNavigationFixture = (locale, theme) => {
        context.locale = locale;
        context.appearance.theme = theme;
        draw();
      };
      draw();
    }""")
    nav = page.locator('#dm-main-navigation')
    toggle = nav.locator('[data-dm-nav-toggle]')
    # A pristine profile now starts expanded. Collapse explicitly, then
    # exercise the existing compact hover, keyboard and responsive contract.
    expect(toggle).to_have_attribute('aria-expanded', 'true')
    expect(nav.get_by_text('Downloads', exact=True)).to_be_visible()
    toggle.press('Enter')
    expect(nav).to_have_class('dm-zen-nav is-collapsed')
    expect(toggle).to_have_attribute('aria-expanded', 'false')
    expect(toggle).to_be_visible()
    logo = nav.locator('.dm-brand-logo')
    glyph = toggle.locator('svg')
    page.locator('body').click(position={'x':700,'y':20})
    expect(logo).to_have_css('opacity', '1')
    expect(glyph).to_have_css('opacity', '0')
    toggle.hover()
    expect(glyph).to_have_css('opacity', '1')
    expect(logo).to_have_css('opacity', '0')
    toggle_box, logo_box = toggle.bounding_box(), logo.bounding_box()
    assert toggle_box and logo_box
    for start, size in [('x', 'width'), ('y', 'height')]:
        assert abs((toggle_box[start] + toggle_box[size]/2) - (logo_box[start] + logo_box[size]/2)) <= 1
        assert logo_box[size] <= toggle_box[size] + 1
    page.mouse.move(700, 20)
    expect(logo).to_have_css('opacity', '1')
    page.evaluate("document.body.tabIndex = -1; document.body.focus()")
    page.keyboard.press('Tab')
    expect(toggle).to_be_focused()
    expect(glyph).to_have_css('opacity', '1')
    expect(logo).to_have_css('opacity', '0')
    toggle.press('Enter')
    expect(toggle).to_be_focused()
    expect(toggle).to_have_attribute('aria-expanded', 'true')
    expect(nav.locator('.dm-nav-wordmark')).to_be_visible()
    expect(glyph).to_have_css('opacity', '1')
    expect(logo).to_have_css('opacity', '0')
    expect(nav.get_by_text('Downloads', exact=True)).to_be_visible()
    expect(nav.get_by_text('Add-ons', exact=True)).to_be_visible()
    expect(nav.get_by_text('Settings', exact=True)).to_be_visible()
    assert nav.bounding_box()['width'] > 170
    icons = nav.evaluate("""nav => Object.fromEntries(
      [...nav.querySelectorAll('.dm-nav-icon')]
        .map(icon => [icon.dataset.navIcon, Math.round(icon.getBoundingClientRect().width)]))""")
    assert icons['downloads'] == icons['components'] == icons['settings'] == 28
    assert 25 <= icons['torrents'] < icons['settings']
    nav.get_by_role('button', name='Torrents').click()
    expect(page.get_by_role('heading', name='Torrents')).to_be_visible()
    expect(nav.get_by_role('button', name='Torrents')).to_have_attribute('aria-current', 'page')
    expect(toggle).to_have_attribute('aria-expanded', 'true')
    active_width = nav.get_by_role('button', name='Torrents').bounding_box()['width']
    assert active_width > 150 and active_width == nav.get_by_role('button', name='Downloads').bounding_box()['width']
    assert page.evaluate("""() => getComputedStyle(document.querySelector('#dm-main-navigation button.is-active'), '::after').borderLeftWidth""") == '1px'
    page.evaluate("drawNavigationFixture('es','light')")
    expect(nav.get_by_text('Descargas', exact=True)).to_be_visible()
    expect(nav.get_by_text('Complementos', exact=True)).to_be_visible()
    expect(toggle).to_have_attribute('aria-label', 'Contraer barra lateral')
    page.set_viewport_size({'width': 760, 'height': 600})
    expect(nav).to_be_visible()
    expect(toggle).to_be_visible()
    assert page.locator('.dm-zen-main').bounding_box()['x'] >= nav.bounding_box()['width'] - 1
    toggle.press('Space')
    expect(toggle).to_have_attribute('aria-expanded', 'false')
    expect(nav).to_have_css('width', '64px')
    assert all(round(button.bounding_box()['height']) == 48 for button in nav.locator('nav button, footer button').all())
    page.set_viewport_size({'width': 700, 'height': 600})
    expect(nav).not_to_be_visible()
    launcher = page.locator('[data-dm-nav-launcher]')
    expect(launcher).to_be_visible()
    expect(page.locator('.dm-mobile-menu:visible')).to_have_count(1)
    launcher.press('Enter')
    expect(nav).to_be_visible()
    mobile_close = nav.locator('[data-dm-nav-close]')
    expect(mobile_close).to_be_focused()
    expect(nav.get_by_text('Torrents', exact=True)).to_be_visible()
    mobile_close.press('Enter')
    expect(nav).not_to_be_visible()
    expect(launcher).to_be_focused()
    browser.close()
print('PASS: equal nav icon geometry, hover and keyboard toggle, themes, languages, and narrow view')
