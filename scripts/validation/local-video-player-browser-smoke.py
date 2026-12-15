"""Exercise the real Downloads/Settings UI in Chromium with stubbed native IPC."""
from contextlib import ExitStack
import functools
import http.server
import os
import threading

from playwright.sync_api import sync_playwright

class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass

class FixtureServer(http.server.ThreadingHTTPServer):
    daemon_threads = False

with FixtureServer(
    ('127.0.0.1', 0), functools.partial(Handler, directory=os.environ.get('CDM_WEB_ROOT', 'dist'))
) as server, ExitStack() as cleanup:
    server_thread = threading.Thread(target=server.serve_forever, name='player-fixture')
    server_thread.start()
    # Stop serving, then join the loop; FixtureServer also joins requests.
    cleanup.callback(server_thread.join)
    cleanup.callback(server.shutdown)
    base = f'http://127.0.0.1:{server.server_port}'
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=os.environ.get('CDM_PW_BINARY'), args=[] if os.name == 'nt' else ['--disable-gpu', '--disable-software-rasterizer', '--single-process'])
        context = browser.new_context(locale='en-US', viewport={'width': 1200, 'height': 760})
        context.route('**/*', lambda route: route.continue_() if route.request.url.startswith(base) else route.abort())
        page = context.new_page()
        page.set_default_timeout(5000)
        page.on('pageerror', lambda error: print(error))
        page.add_init_script(r"""(() => {
          Object.defineProperty(Navigator.prototype, 'platform', { get: () => 'Win32' });
          Object.defineProperty(Navigator.prototype, 'userAgentData', { get: () => undefined });
          const snapshot = {jobs: [
            {id:11,title:'Downloaded clip',kind:'video',status:'completed',destination:'C:/Downloads/clip.mp4'},
            {id:12,title:'Downloaded sound',kind:'audio',status:'completed',destination:'C:/Downloads/sound.mp3'},
            {id:13,title:'Plain file',kind:'file',status:'completed',destination:'C:/Downloads/readme.txt'}
          ], playlists:[], recent_files:[], storage:{}};
          window.playerCalls = [];
          window.__TAURI__ = { event: {listen: async () => () => {}}, core: {invoke: async (command, args) => {
            if (['desktop_snapshot','download_activity_snapshot'].includes(command)) return snapshot;
            if (['open_media_player','open_local_file','open_local_video_with_windows','open_playlist_media_player','open_online_media_player'].includes(command)) {
              window.playerCalls.push([command,args]);
            }
            return {};
          }} };
        })();""")
        page.goto(base + '/')
        row = page.locator('[data-dm-select-job="11"]')
        play = row.locator('[data-dm-open-player="11"]')
        play.click()
        dialog = page.get_by_role('dialog', name='Open downloaded video')
        dialog.wait_for()
        assert page.evaluate('window.playerCalls') == []
        page.keyboard.press('Escape')
        dialog.wait_for(state='hidden')
        assert page.evaluate('window.playerCalls') == []
        play.click()
        dialog.get_by_role('radio', name='Windows default player').check()
        dialog.get_by_role('button', name='Always').click()
        page.wait_for_function('window.playerCalls.length === 1')
        assert page.evaluate('window.playerCalls') == [['open_local_video_with_windows', {'path': 'C:/Downloads/clip.mp4'}]], page.evaluate('window.playerCalls')
        page.reload()
        row.get_by_text('Downloaded clip', exact=True).dblclick()
        assert page.evaluate('window.playerCalls') == [['open_local_video_with_windows', {'path': 'C:/Downloads/clip.mp4'}]], page.evaluate('window.playerCalls')
        assert dialog.count() == 0
        page.locator('[data-dm-open-settings]').click()
        page.locator('[data-settings-category="multimedia"]').click()
        setting = page.get_by_label('Downloaded video player')
        assert setting.input_value() == 'windows'
        setting.select_option('ask')
        page.locator('.settings-back').click()
        # Context menu and thumbnail/double-click share the same dispatcher.
        row.get_by_text('Downloaded clip', exact=True).click(button='right')
        page.locator('.dm-row-menu-floating [data-dm-open-player="11"]').click()
        dialog.get_by_role('radio', name='Built-in player').check()
        dialog.get_by_role('button', name='Just once').click()
        page.wait_for_function('window.playerCalls.length === 2')
        assert page.evaluate('window.playerCalls.at(-1)') == ['open_media_player', {'jobId': 11}]
        play.click()
        dialog.wait_for()
        dialog.get_by_role('radio', name='Built-in player').check()
        dialog.get_by_role('button', name='Always').click()
        page.wait_for_function('window.playerCalls.length === 3')
        assert page.evaluate('window.playerCalls.slice(-2)') == [['open_media_player', {'jobId': 11}]] * 2
        assert dialog.count() == 0
        page.locator('[data-dm-select-job="12"] [data-dm-open-player]').click()
        assert page.evaluate('window.playerCalls.at(-1)') == ['open_media_player', {'jobId': 12}]
        page.locator('[data-dm-select-job="13"]').get_by_text('Plain file', exact=True).dblclick()
        assert page.evaluate('window.playerCalls.at(-1)') == ['open_local_file', {'path': 'C:/Downloads/readme.txt'}]
        browser.close()
print("PASS: first choice, cancel, persistence, settings, Downloads entry points, audio and plain-file bypass")
