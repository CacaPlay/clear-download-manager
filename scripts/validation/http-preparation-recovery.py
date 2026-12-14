#!/usr/bin/env python3
"""Exercise compact HTTP failure and recovery in the real DOM (mock native IPC)."""
import contextlib
import http.server
import json
import os
import threading
from pathlib import Path
from urllib.parse import urlencode

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[2]


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


def main():
    server = http.server.ThreadingHTTPServer(
        ("127.0.0.1", 0),
        lambda *args, **kwargs: QuietHandler(*args, directory=str(ROOT), **kwargs),
    )
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch(
                executable_path=os.environ.get("CDM_TEST_CHROMIUM"),
                args=["--no-sandbox"], headless=True,
            )
            for locale, theme, path, title, label, new_title in [
                ("en", "dark", "login", "The site sent a web page", "Direct file link", "The site denied access to the file"),
                ("es", "light", "login", "El sitio envió una página web", "Enlace directo", "El sitio no dio acceso al archivo"),
                ("en", "dark", "gone", "The file was not found", "Direct file link", "The site denied access to the file"),
            ]:
                page = browser.new_page(viewport={"width": 680, "height": 320}, reduced_motion="reduce", color_scheme=theme)
                page.add_init_script(script="""
                    const locale = %s;
                    window.fixtureCalls = [];
                    window.__TAURI__ = { core: { invoke: async (command, args = {}) => {
                      if (command === 'get_experience_settings') return { locale };
                      if (command === 'get_system_ui_languages') return [locale];
                      if (command === 'inspect_download_url') {
                        window.fixtureCalls.push(args.url);
                        const path = new URL(args.url).pathname;
                        if (path === '/login') return { kind: 'html_page', content_type: 'text/html' };
                        if (path === '/gone') return { kind: 'http_error', http_status: 404 };
                        if (path === '/blocked') return { kind: 'http_error', http_status: 403 };
                        return { kind: 'direct_file', suggested_filename: 'new.zip', normalized_url: args.url, content_length: 1024, content_type: 'application/zip' };
                      }
                      if (command === 'queue_http_download') window.queueArgs = args;
                      return {};
                    } } };
                """ % json.dumps(locale))
                params = urlencode({"preview": 1, "kind": "http", "source": f"https://example.test/{path}?private=not-for-display", "filename": "old.zip"})
                page.goto(f"http://127.0.0.1:{server.server_port}/app-ui/subwindow.html?{params}")
                heading = page.get_by_role("heading", name=title)
                expect(heading).to_be_visible()
                expect(heading).not_to_be_focused()
                expect(page.get_by_role("alert")).to_be_visible()
                expect(page.get_by_role("button", name="Retry", exact=True)).to_have_count(0)
                assert page.locator(".http-compact-content").evaluate("(e) => e.scrollHeight <= e.clientHeight")
                assert "not-for-display" not in page.locator(".http-compact-content").inner_text()
                field = page.get_by_role("textbox", name=label)
                expect(field).to_be_focused()
                assert field.evaluate("(e) => getComputedStyle(e).outlineStyle === 'solid' && getComputedStyle(e).boxShadow === 'none'")
                page.keyboard.press("Tab")
                expect(page.locator(".http-state-actions [data-action=close]")).to_be_focused()
                page.keyboard.press("Shift+Tab")
                expect(field).to_be_focused()
                field.fill("https://example.test/blocked")
                field.press("Enter")
                expect(page.get_by_role("heading", name=new_title)).to_be_visible()
                expect(field).to_be_focused()
                field.fill("https://example.test/new.zip")
                field.press("Enter")
                expect(page.locator("[data-role=filename]")).to_have_value("new.zip")
                expect(page.locator("[data-role=filename]")).to_be_focused()
                page.locator("button[data-action=download]").click()
                page.wait_for_function("window.queueArgs?.extensionFilename === 'new.zip'")
                page.close()
            browser.close()
        print("HTTP recovery: bilingual layout, access/missing states, keyboard replacement and clean queue payload passed.")
    finally:
        server.shutdown()
        with contextlib.suppress(Exception):
            server.server_close()


if __name__ == "__main__":
    main()
