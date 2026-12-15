#!/usr/bin/env python3
"""Real, local Chromium -> unpacked Test extension -> native CDM smoke."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import hashlib
import html
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
from threading import Thread
from time import monotonic, sleep, time_ns
from urllib.error import URLError
from urllib.request import Request, urlopen

from playwright.sync_api import sync_playwright

from linux_chromium_fixture import paced_browser_fixture

APP = "/usr/bin/clear-download-manager-test"
DRIVER = "/usr/local/bin/tauri-driver"
CHROMIUM = "/usr/bin/chromium"
WD = "http://127.0.0.1:4468"
PROFILE = "lat.cacaplay.cacatools.downloadmanager.test"
TEST_HOST = "lat.cacaplay.cleardownloadmanager.test"
FIXTURE = Path("scripts/validation/fixtures/cdm-two-files.torrent")
FILE_NAMES = ["cdm-fixture-a.txt", "cdm-fixture-b.txt"]


def ensure(condition, message):
    if not condition:
        raise RuntimeError(message)


def wait_for(message, predicate, timeout=30):
    deadline = monotonic() + timeout
    while monotonic() < deadline:
        value = predicate()
        if value:
            return value
        sleep(.1)
    raise RuntimeError(message)


def webdriver(route, body=None, method=None):
    payload = json.dumps(body).encode() if body is not None else None
    request = Request(WD + route, data=payload, method=method,
                      headers={"Content-Type": "application/json"})
    with urlopen(request, timeout=30) as response:
        return json.load(response)["value"]


@contextmanager
def app_session(env):
    process = subprocess.Popen(
        [DRIVER, "--port", "4468", "--native-port", "4469"],
        env=env, start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    session = None
    try:
        def ready():
            ensure(process.poll() is None, "The native WebDriver exited before startup.")
            try:
                return webdriver("/status").get("ready")
            except URLError:
                return False

        wait_for("The native WebDriver did not start.", ready)
        session = webdriver("/session", {"capabilities": {
            "alwaysMatch": {"tauri:options": {"application": APP}}
        }})["sessionId"]

        def execute(script, *args):
            return webdriver(f"/session/{session}/execute/sync",
                             {"script": script, "args": list(args)})

        wait_for("The actual installed CDM frontend did not initialize.",
                 lambda: execute("return typeof window.__TAURI__?.core?.invoke === 'function';"))
        execute.session_id = session
        yield execute
    finally:
        if session:
            try:
                webdriver(f"/session/{session}", method="DELETE")
            except (OSError, KeyError):
                pass
        if process.poll() is None:
            os.killpg(process.pid, signal.SIGTERM)
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()


def select_package_in_native_chooser(package):
    title = "^Choose a local Clear component package$"
    search = ["xdotool", "search", "--onlyvisible", "--name", title]
    windows = subprocess.check_output(
        [*search[:2], "--sync", *search[2:]], text=True, timeout=25,
    ).splitlines()
    ensure(len(windows) == 1, "Could not identify the native component file picker.")
    window = windows[0]

    def confirm_focus():
        focused = subprocess.check_output(["xdotool", "getwindowfocus"], text=True, timeout=3).strip()
        ensure(focused == window, "Native component file picker lost keyboard focus.")

    def closed_within(seconds):
        deadline = monotonic() + seconds
        while True:
            visible = subprocess.run(search, capture_output=True, text=True, timeout=3)
            ensure(visible.returncode == 0 or (visible.returncode == 1 and not visible.stderr),
                   "Could not inspect the native component file picker.")
            if window not in visible.stdout.splitlines():
                return True
            if monotonic() >= deadline:
                return False
            sleep(.1)

    subprocess.run(["xdotool", "windowfocus", "--sync", window], check=True, timeout=5)
    confirm_focus()
    subprocess.run(["xdotool", "key", "--clearmodifiers", "ctrl+l"], check=True, timeout=5)
    subprocess.run(["xdotool", "type", "--clearmodifiers", "--", str(package)], check=True, timeout=10)
    subprocess.run(["xdotool", "key", "--clearmodifiers", "Return"], check=True, timeout=5)
    if not closed_within(1.25):
        # GTK may use the first Enter to resolve the location entry. Only
        # send a second Enter to the same confirmed and still-focused chooser.
        confirm_focus()
        subprocess.run(["xdotool", "key", "--clearmodifiers", "Return"], check=True, timeout=5)
        ensure(closed_within(5), "Native component file picker stayed open after confirming the package.")
    print("The native GTK chooser closed; awaiting CDM's verification.", flush=True)


def install_torrent_component(execute, package):
    # Keep the ordinary package chooser/validator and require a real result.
    with package.open("rb") as fixture:
        ensure(fixture.read(1), "The Torrent Engine fixture package is empty.")

    # The native dialog must be driven independently of the WebDriver call.
    print("Opening the native Torrent Engine package chooser.", flush=True)
    with ThreadPoolExecutor(max_workers=1) as worker:
        chooser = worker.submit(select_package_in_native_chooser, package)
        execute("""
            window.cdmBrowserTestInstall = 'pending';
            window.__TAURI__.core.invoke('install_component_from_package', {id:'torrent-engine'})
              .then(value => { window.cdmBrowserTestInstall = value?.state || 'cancelled'; }, () => {
                window.cdmBrowserTestInstall = 'rejected';
              });
            return true;
        """)
        chooser.result()

    def completed():
        value = execute("return window.cdmBrowserTestInstall;")
        return value if value != "pending" else False

    status = wait_for("The chooser closed, but CDM did not return a Torrent Engine installation result.", completed)
    ensure(status == "installed", f"The actual component installation returned: {status}.")
    print("CDM verified and installed the pinned Torrent Engine fixture.", flush=True)


@contextmanager
def download_page(url):
    accepted = html.escape(url, quote=True)
    fallback = html.escape(url + "?cdm-browser-fallback=1", quote=True)
    body = (f'<!doctype html><meta charset="utf-8"><title>CDM isolated downloads</title>'
            f'<a id="review" href="{accepted}">Review fixture in CDM</a>'
            f'<a id="fallback" href="{fallback}">Keep fixture in Chromium</a>').encode()

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            if self.path != "/":
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/"
        finally:
            server.shutdown()
            thread.join(timeout=5)


def queue_size(database):
    # Read-only use of a newly created runner-only app profile.
    with sqlite3.connect(database.as_uri() + "?mode=ro", uri=True, timeout=2) as conn:
        return conn.execute("SELECT count(*) FROM jobs").fetchone()[0]


def selected_fixture_files(execute):
    return execute("""
      const modal = document.querySelector('[data-dm-modal="torrent"] [data-dm-torrent-file-list]');
      return modal ? [...modal.querySelectorAll('[data-dm-torrent-select-file]:checked')]
          .map(input => input.parentElement.querySelector('span')?.getAttribute('title'))
          .filter(Boolean).map(s => s.split(/[\\\\/]/).at(-1)).sort() : [];
    """)


def run_browser(execute, env, work, staged, test_data, url):
    unpacked = staged / "extension"
    # Chromium resolves the per-user NativeMessagingHosts directory under
    # its effective user data dir. Keep it identical to the registrar's
    # private default config path, also compatible with older lookup rules.
    profile = Path(env["XDG_CONFIG_HOME"]) / "chromium"
    with paced_browser_fixture(work, url, test_data) as fixture, sync_playwright() as pw:
        browser = pw.chromium.launch_persistent_context(
            str(profile), executable_path=CHROMIUM, headless=False,
            args=[f"--disable-extensions-except={unpacked}", f"--load-extension={unpacked}", *fixture["flags"]],
            ignore_default_args=["--disable-extensions"],
            accept_downloads=True, env=env, downloads_path=str(work / "browser-downloads"),
        )
        try:
            def test_worker(worker):
                return re.fullmatch(r"chrome-extension://([a-p]{32})/service-worker\.js", worker.url)

            worker = next((entry for entry in browser.service_workers if test_worker(entry)), None)
            if worker is None:
                worker = browser.wait_for_event("serviceworker", predicate=test_worker, timeout=20_000)
            extension_id = test_worker(worker)
            ensure(extension_id is not None, "Chromium did not load the unpacked Test service worker.")
            extension_id = extension_id.group(1)
            registered = subprocess.check_output(
                [sys.executable, str(staged / "register-linux-test-extension.py"), "register",
                 extension_id, "--browser", "chromium"], env=env, text=True, timeout=10,
            ).strip()
            expected_manifest = profile / "NativeMessagingHosts" / f"{TEST_HOST}.json"
            ensure(Path(registered) == expected_manifest, "Native host registered outside Chromium's isolated profile.")
            manifest = json.loads(expected_manifest.read_text())
            expected_host = staged / "clear-download-manager-test-native-host"
            ensure(manifest["name"] == TEST_HOST and manifest["type"] == "stdio"
                   and Path(manifest["path"]) == expected_host and os.access(expected_host, os.X_OK)
                   and manifest["allowed_origins"] == [f"chrome-extension://{extension_id}/"],
                   "Native host registered outside the Test identity.")
            handshake = worker.evaluate("""async name => {
              await chrome.storage.local.set({browserCaptureMode:'automatic'});
              const status = await chrome.runtime.sendNativeMessage(name,{action:'get_status'});
              const capabilities = await chrome.runtime.sendNativeMessage(name,{action:'capabilities'});
              return {running:status.appRunning === true,
                review:capabilities.actions?.includes('browser_torrent_review')};
            }""", TEST_HOST)
            ensure(handshake == {"running": True, "review": True}, "The real Native Messaging bridge did not recognize the installed Test app.")

            panel = browser.new_page()
            panel.goto(f"chrome-extension://{extension_id}/sidepanel.html")
            panel.evaluate("""() => {
              window.cdmBrowserTestEvents = [];
              window.cdmBrowserTestDownloads = [];
              const note = (event, fields) => {
                window.cdmBrowserTestDownloads.push({event, at:Date.now(), ...fields});
                if (window.cdmBrowserTestDownloads.length > 64) window.cdmBrowserTestDownloads.shift();
              };
              chrome.downloads.onCreated.addListener(item => note('created', {
                id:item.id, state:item.state, error:item.error, totalBytes:item.totalBytes
              }));
              chrome.downloads.onChanged.addListener(item => note('changed', {
                id:item.id, state:item.state?.current, error:item.error?.current,
                paused:item.paused?.current, exists:item.exists?.current
              }));
              chrome.downloads.onErased.addListener(id => note('erased', {id}));
              window.cdmBrowserTestPort = chrome.runtime.connect({name:'cdm-sidepanel'});
              window.cdmBrowserTestPort.onMessage.addListener(({type,item,response})=>{
                if (type === 'CAPTURE_ACCEPTED' || type === 'CAPTURE_FALLBACK') {
                  window.cdmBrowserTestEvents.push({type,id:item?.downloadId,
                    url:item?.finalUrl || item?.url, initialUrl:item?.url, finalUrl:item?.finalUrl,
                    at:Date.now(), status:response?.status, ok:response?.ok});
                }
              });
            }""")
            page = browser.new_page()
            browser_http = []
            browser_downloads = {}

            def note_http(event, request_url, status=None):
                if request_url in (url, url + "?cdm-browser-fallback=1"):
                    browser_http.append({"event": event, "at": time_ns() // 1_000_000,
                                         "fixture": "review" if request_url == url else "fallback",
                                         "status": status})

            page.on("request", lambda request: note_http("request", request.url))
            page.on("response", lambda response: note_http("response", response.url, response.status))
            page.on("requestfinished", lambda request: note_http("request-finished", request.url))
            page.on("requestfailed", lambda request: note_http("request-failed", request.url))
            def note_download(download):
                note_http("download-started", download.url)
                browser_downloads[download.url] = download

            page.on("download", note_download)
            database = Path(env["XDG_DATA_HOME"]) / PROFILE / "clear-download-manager.sqlite3"
            baseline = queue_size(database)
            with download_page(url) as entry:
                page.goto(entry)
                # A real page gesture, never chrome.downloads.download() from
                # the extension: Chrome marks those as extension-owned.
                page.locator("#review").click(no_wait_after=True)
                expected = sorted(FILE_NAMES)
                wait_for("CDM did not mount the actual two-file torrent selector.",
                         lambda: selected_fixture_files(execute) == expected, timeout=22)
                accepted = panel.wait_for_function(
                    """url => window.cdmBrowserTestEvents.find(e => e.url === url)""", arg=url, polling=100
                ).json_value()
                ensure(accepted["type"] == "CAPTURE_ACCEPTED" and accepted["status"] == "torrent_review_opened",
                       f"The browser did not acknowledge CDM’s mounted selector: {accepted['type']} / {accepted.get('status')}.")
                download_id = accepted["id"]
                ensure(type(download_id) is int and download_id >= 0, "CDM handoff did not identify a Chromium download.")

                def download_snapshot(item_id):
                    return panel.evaluate("""async id => {
                      const events = window.cdmBrowserTestDownloads.filter(event => event.id === id);
                      const [item] = await chrome.downloads.search({id});
                      return {events, current: item ? {
                        state:item.state, error:item.error, paused:item.paused, exists:item.exists,
                        bytesReceived:item.bytesReceived, totalBytes:item.totalBytes
                      } : null};
                    }""", item_id)

                ensure(fixture["review_started"].is_set(), "Chromium did not start the private paced review transfer.")
                snapshot = None

                def cancelled():
                    nonlocal snapshot
                    snapshot = download_snapshot(download_id)
                    current = snapshot["current"] or {}
                    if current.get("state") == "complete":
                        raise RuntimeError("Chromium completed the fixture before cancellation was confirmed.")
                    return current.get("state") == "interrupted" and current.get("error") == "USER_CANCELED"

                try:
                    wait_for("Chromium did not positively confirm cancellation after CDM opened the selector.",
                             cancelled, timeout=10)
                finally:
                    print("Chromium handoff trace: " + json.dumps({
                        "capture": {"id": download_id, "at": accepted["at"],
                                    "sameInitialFixture": accepted.get("initialUrl") == url,
                                    "sameFinalFixture": accepted.get("finalUrl") == url},
                        "browserHttp": browser_http, "fixtureHttp": fixture["evidence"], "download": snapshot,
                    }), flush=True)
                ensure(queue_size(database) == baseline, "Opening the selector must not queue torrent payload data.")

                # Leave the first selector open. The ordinary production
                # handler rejects another review while it is busy.
                fallback_url = url + "?cdm-browser-fallback=1"
                page.locator("#fallback").click(no_wait_after=True)
                declined = panel.wait_for_function(
                    """url => window.cdmBrowserTestEvents.find(e => e.url === url)""",
                    arg=fallback_url, polling=100,
                ).json_value()
                ensure(declined["type"] == "CAPTURE_FALLBACK" and declined["status"] == "unsupported",
                       f"The busy app did not explicitly reject the second review: {declined['type']} / {declined.get('status')}.")
                def fallback_started():
                    page.wait_for_timeout(50)  # Pump Playwright download events.
                    return fixture["fallback_started"].is_set() and browser_downloads.get(fallback_url)

                download = wait_for("Chromium did not start the private paced fallback transfer.",
                                    fallback_started, timeout=10)
                fallback_id = declined["id"]
                ensure(type(fallback_id) is int and fallback_id >= 0, "Busy fallback did not identify a Chromium download.")
                before_release = download_snapshot(fallback_id)["current"] or {}
                ensure(before_release.get("state") == "in_progress",
                       "Browser fallback must still be in progress when CDM rejects the review.")
                print("Busy fallback acknowledged; releasing the fixture's final byte.", flush=True)
                fixture["release_fallback"].set()
                saved = work / "fallback.torrent"
                download.save_as(saved)
                ensure(any(event["fixture"] == "fallback" and event["event"] == "final-byte-sent"
                           for event in fixture["evidence"]), "The fallback bytes did not use the paced private server.")
                wait_for("Chromium did not report successful completion of the busy fallback.",
                         lambda: (download_snapshot(fallback_id)["current"] or {}).get("state") == "complete",
                         timeout=10)
                ensure(hashlib.sha256(saved.read_bytes()).digest() == hashlib.sha256(test_data).digest(),
                       "Chromium fallback did not save the original torrent metadata bytes.")
                ensure(selected_fixture_files(execute) == expected and queue_size(database) == baseline,
                       "Browser fallback altered the first selector or queued a transfer.")
            print("PASS: normal Chromium click -> Test Native Messaging -> installed CDM two-file selector; no queued job; busy-app rejection saved equal browser bytes.")
        finally:
            browser.close()


def main():
    ensure(sys.platform == "linux" and os.geteuid() != 0 and os.environ.get("DISPLAY"),
           "Run only as the non-root Linux Test user under Xvfb.")
    ensure(len(sys.argv) == 4, "Expected staged extension, pinned component and exact GitHub commit.")
    candidate, component, revision = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3]
    ensure(re.fullmatch(r"[0-9a-f]{40}", revision) is not None, "An exact source commit pins the fixture.")
    test_data = FIXTURE.read_bytes()
    ensure(hashlib.sha256(test_data).hexdigest() ==
           "f8ef313ad3605e6ee6a8126be4e4906213dffbe6efa9d23fed61dfbb180d8d95", "Unexpected synthetic torrent fixture bytes.")
    url = f"https://raw.githubusercontent.com/CacaPlay/clear-download-manager/{revision}/{FIXTURE.as_posix()}"
    with urlopen(url, timeout=15) as response:
        ensure(response.read(1024) == test_data, "Public exact-commit fixture differs from the local fixture.")

    with tempfile.TemporaryDirectory(prefix="cdm-chromium-test-") as scratch:
        work = Path(scratch)
        env = dict(os.environ)
        for key, name in [("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
                          ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime")]:
            directory = work / name
            directory.mkdir(mode=0o700)
            env[key] = str(directory)
        staged = Path(shutil.copytree(candidate, work / "isolated-extension"))
        (staged / "test-app-path.txt").write_text(APP + "\n", encoding="utf-8")
        with app_session(env) as execute:
            install_torrent_component(execute, component)
            run_browser(execute, env, work, staged, test_data, url)


if __name__ == "__main__":
    main()
