"""Check the real header and navigation DOM at desktop and narrow widths.

No native backend or external media is needed. All data is synthetic, external
network requests are blocked; optional screenshots are for local QA only.
"""
import functools
import os
import threading
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import expect, sync_playwright


class Handler(SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


ROOT = Path(os.environ.get('CDM_FIXTURE_ROOT', Path(__file__).resolve().parents[2] / 'dist'))
OUT = os.environ.get('CDM_HEADER_SCREENSHOTS')
CASES = [
    # width, height, collapsed, locale, theme, UI scale, text scale
    (1180, 750, False, 'es', 'dark', 100, 100),
    (1180, 750, True, 'es', 'dark', 100, 100),
    (1180, 750, False, 'en', 'light', 100, 100),
    (1920, 1040, False, 'en', 'dark', 100, 100),
    (1024, 620, False, 'es', 'light', 100, 120),
    (900, 620, False, 'en', 'dark', 100, 120),
    (821, 620, False, 'es', 'dark', 100, 100),
    (760, 600, False, 'es', 'dark', 100, 100),
    (760, 600, True, 'en', 'light', 100, 100),
    (700, 600, False, 'en', 'light', 100, 100),
    (1180, 750, False, 'es', 'dark', 130, 120),
    (1024, 620, True, 'en', 'dark', 130, 120),
]
RENDER = """async ({collapsed,locale,theme,scale,text}) => {
  localStorage.setItem('cdm.download-manager.v2', JSON.stringify({
    sidebarCollapsed:collapsed, appearanceRevision:999, inspectorCollapsed:true,
    uiScale:scale,textScale:text,theme
  }));
  const {renderDownloadManager,bindDownloadManager} = await import('/app-ui/download-manager/index.js');
  const {localizeDom} = await import('/app-ui/modules/i18n/runtime.js');
  const {translate,saveLocale} = await import('/app-ui/modules/i18n/index.js');
  saveLocale(locale);
  document.body.innerHTML = '<div id="app" style="height:100vh"></div>';
  const jobs = [
    {id:1,title:'Example test file.mp4',status:'running',kind:'video',progress:32,speed_bps:4732000,total_bytes:123000000,downloaded_bytes:39000000},
    {id:2,title:'Example PDF.pdf',status:'completed',kind:'file',progress:100,total_bytes:1000}
  ];
  const context={snapshot:{jobs},locale,appearance:{theme,scale,textScale:text},
    translate:(key)=>translate(locale,key),invoke:async()=>{},onRerender:()=>draw()};
  function draw(){
    const app=document.querySelector('#app');
    app.innerHTML=renderDownloadManager(context);
    localizeDom(app,locale);
    bindDownloadManager(context);
  }
  draw();
}"""
METRICS = """() => {
  const q=s=>document.querySelector(s);
  const r=e=>e.getBoundingClientRect();
  const fullyInside=(el,container,m=0)=>r(el).left>=r(container).left+m-1 &&
    r(el).right<=r(container).right-m+1 && r(el).top>=r(container).top-1 &&
    r(el).bottom<=r(container).bottom+1;
  const paintedText=e=>{
    const range=document.createRange(); range.selectNodeContents(e);return range.getBoundingClientRect();
  };
  const top=q('.dm-zen-top'), controls=q('.dm-unified-controls'), nav=q('#dm-main-navigation');
  const input=q('.dm-unified-input-wrap'), submit=q('.dm-unified-submit');
  const actions=[...q('.dm-zen-secondary-row').querySelectorAll(
    ':scope > div > button, :scope > div > label, .dm-add-menu-toggle, .dm-category-toggle, .dm-selection-tools > :is(button,select)'
  )].filter(e=>r(e).width>0 && r(e).height>0);
  const labels=[...nav.querySelectorAll('.dm-nav-label')].filter(e=>r(e).width>0);
  const brand=[...nav.querySelectorAll('.dm-nav-wordmark strong > span')].filter(e=>r(e).width>0);
  const statsVisible=getComputedStyle(q('.dm-compact-stats')).display!=='none';
  const stats=[...q('.dm-compact-stats').querySelectorAll('small,strong')].filter(e=>r(e).width>0);
  const overlaps=actions.flatMap((a,i)=>actions.slice(i+1).filter(b=>
    !a.contains(b)&&!b.contains(a)&&r(a).left<r(b).right-1&&r(a).right>r(b).left+1&&
    r(a).top<r(b).bottom-1&&r(a).bottom>r(b).top+1).map(b=>[a.textContent,b.textContent]));
  return {
    navWidth:r(nav).width, headerHeight:r(top).height, searchWidth:r(controls).width,
    searchHeight:r(controls).height, menuHeight:r(q('.dm-add-menu-toggle')).height,
    statsHeight:r(q('.dm-compact-stats')).height,
    searchContains:fullyInside(input,controls)&&fullyInside(submit,controls),
    actionOverflow:actions.filter(e=>!fullyInside(e,top)).map(e=>e.textContent),
    headerOverflow:top.scrollWidth-top.clientWidth, overlaps,
    badLabels:labels.filter(e=>e.scrollWidth>e.clientWidth+1||paintedText(e).right>r(e.closest('button')).right-6).map(e=>e.textContent),
    badBrand:brand.filter(e=>e.scrollWidth>e.clientWidth+1||paintedText(e).right>r(nav).right-5).map(e=>e.textContent),
    statClip:stats.filter(e=>e.scrollWidth>e.clientWidth+1).map(e=>e.textContent),
    statsVisible, noDivider:!q('.dm-toolbar-divider'),
    iconSize:r(q('.dm-nav-icon')).width,
    navHits:[...nav.querySelectorAll('nav button,footer button')].map(e=>[r(e).width,r(e).height]),
  };
}"""

with ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Handler, directory=ROOT)) as server, sync_playwright() as pw:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    origin = f'http://127.0.0.1:{server.server_port}'
    browser = pw.chromium.launch(executable_path=os.environ.get('CDM_PW_BINARY'), args=['--no-sandbox'])
    for w, h, collapsed, locale, theme, scale, text in CASES:
        page = browser.new_page(viewport={'width':w,'height':h}, reduced_motion='reduce')
        page.route('**/*', lambda route: route.continue_() if route.request.url.startswith(origin + '/') else route.abort())
        page.route(origin + '/header-fixture', lambda route: route.fulfill(content_type='text/html; charset=utf-8',
            body='<!doctype html><html><head><meta charset="utf-8"><link rel="stylesheet" href="/app-ui/styles.css"></head><body></body></html>'))
        page.goto(origin + '/header-fixture')
        page.evaluate(RENDER, dict(collapsed=collapsed,locale=locale,theme=theme,scale=scale,text=text))
        page.wait_for_selector('.dm-zen-top')
        page.locator('.dm-unified-controls').wait_for()
        page.wait_for_function("getComputedStyle(document.querySelector('.dm-zen-nav')).display === 'flex'")
        page.evaluate("document.fonts.ready")
        name = f'{w}x{h}-{locale}-{theme}-{"compact" if collapsed else "expanded"}-ui{scale}-text{text}'
        metrics = page.evaluate(METRICS)
        print(name, metrics, flush=True)
        assert metrics['searchContains'] and metrics['noDivider'], (name, metrics)
        assert metrics['headerOverflow'] <= 1 and not metrics['actionOverflow'] and not metrics['overlaps'], (name, metrics)
        if w >= 760:
            assert not metrics['badLabels'] and not metrics['badBrand'], (name, metrics)
        if scale == 100 and w >= 760 and collapsed:
            assert abs(metrics['navWidth'] - 64) <= 1 and all(abs(hit[1]-48)<=1 for hit in metrics['navHits']), (name, metrics)
        if scale == 100 and w >= 760 and not collapsed:
            assert 192 <= metrics['navWidth'] <= 225, (name, metrics)
        if scale == 100:
            assert 42 <= metrics['searchHeight'] <= 51 and 34 <= metrics['menuHeight'] <= 42, (name, metrics)
        assert not metrics['statClip'], (name, metrics)
        if w == 760 and collapsed and scale == 100:
            assert metrics['headerHeight'] < 110, (name, 'ordinary groups should fit one row', metrics)
        if OUT:
            Path(OUT).mkdir(parents=True,exist_ok=True)
            page.screenshot(path=str(Path(OUT)/f'{name}.png'),animations='disabled')
        # Search suggestions must remain positioned within the header after
        # grouping the input and submit controls. Mock invoke avoids provider calls.
        search = page.locator('[data-dm-unified-input]')
        search.fill('fixture query')
        # The search renderer replaces the suggestions node as its request
        # changes state. Sample both rectangles atomically rather than
        # retaining a now-detached locator between two browser calls.
        popup = page.wait_for_function("""() => {
            const panel = document.querySelector('.dm-unified-suggestions');
            const header = document.querySelector('.dm-zen-top');
            const r = panel?.getBoundingClientRect(), h = header?.getBoundingClientRect();
            return r?.width > 0 && r?.height > 0 && h ? {panelRight:r.right,headerRight:h.right} : false;
        }""", timeout=3000).json_value()
        assert popup['panelRight'] <= popup['headerRight'] + 1, (name, 'suggestion popup escaped header', popup)
        search.press('Escape')
        search.fill('')
        search.press('Escape')
        page.mouse.move(w-10,h-10)
        # Verify real controls in the normal and selection states; the
        # front-end binds the same handlers as the native WebView.
        page.locator('[data-dm-add-menu-toggle]').click()
        expect(page.locator('[data-dm-add-menu]')).to_be_visible()
        page.locator('[data-dm-add-menu-toggle]').click()
        page.locator('[data-dm-selection-toggle]').click()
        expect(page.locator('.dm-selection-tools')).to_be_visible()
        selection = page.evaluate(METRICS)
        assert not selection['actionOverflow'] and not selection['overlaps'], (name, selection)
        page.locator('[data-dm-selection-toggle]').click()
        if w < 760:
            page.locator('[data-dm-nav-launcher]').press('Enter')
            expect(page.locator('#dm-main-navigation')).to_be_visible()
            mobile = page.evaluate(METRICS)
            assert not mobile['badLabels'] and not mobile['badBrand'], (name, mobile)
            page.locator('[data-dm-nav-close]').press('Enter')
            expect(page.locator('#dm-main-navigation')).not_to_be_visible()
        page.close()
    browser.close()
print(f'PASS: {len(CASES)} localized, scaled layout cases and actual toolbar controls.')
