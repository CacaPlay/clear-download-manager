"""Sample actual Main, Multimedia and Settings light-mode contrast in Chromium.

Run npm run build:web first; optionally set CDM_PW_BINARY.
Uses synthetic preview data, not a Windows desktop or live download.
"""
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import os
import threading

from playwright.sync_api import sync_playwright


class QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


ROOT = Path(__file__).resolve().parents[2]
RGB_CONTRAST = """
    (element, { foreground, background, backgroundSelector, pseudo }) => {
      const sample = (color) => {
        const canvas = document.createElement('canvas');
        canvas.width = canvas.height = 1;
        const ctx = canvas.getContext('2d');
        ctx.fillStyle = color;
        ctx.fillRect(0, 0, 1, 1);
        return [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3);
      };
      const luminance = rgb => rgb.map(v => v / 255)
        .map(v => v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4)
        .reduce((sum, v, i) => sum + v * [.2126, .7152, .0722][i], 0);
      const fg = luminance(sample(getComputedStyle(element, pseudo || null)[foreground]));
      const bg = luminance(sample(getComputedStyle(
        backgroundSelector ? document.querySelector(backgroundSelector) : element
      )[background || 'backgroundColor']));
      return (Math.max(fg, bg) + .05) / (Math.min(fg, bg) + .05);
    }
"""


def contrast(locator, foreground="color", background_selector=None, pseudo=None):
    return locator.evaluate(RGB_CONTRAST, {
        "foreground": foreground, "backgroundSelector": background_selector, "pseudo": pseudo,
    })


def background_color(locator):
    return locator.evaluate("e => getComputedStyle(e).backgroundColor")


def main():
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(QuietHandler, directory=ROOT / "dist")) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{server.server_port}"
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch(
                executable_path=os.environ.get("CDM_PW_BINARY"),
                args=[] if os.name == "nt" else ["--no-sandbox", "--disable-gpu", "--single-process"],
            )
            context = browser.new_context(color_scheme="light", locale="fr-FR", viewport={"width": 1280, "height": 800})
            page = context.new_page()
            context.route("**/*", lambda route: route.continue_() if route.request.url.startswith(base) else route.abort())
            page.set_default_timeout(8000)
            media = context.new_page()
            media.add_init_script("""
              window.__TAURI__ = { event: { listen: async () => () => {} },
                core: { invoke: async (cmd) => {
                  if (cmd === 'get_appearance_settings') return JSON.parse(sessionStorage.getItem('test-appearance'));
                  if (cmd === 'inspect_download_url') return { kind: 'media' };
                  if (cmd === 'analyze_media_url_with_session_for_window') return {
                    kind: 'video', title: 'Fixture', duration_seconds: 5, formats: [
                      { id: 'bestvideo*+bestaudio/best', label: 'Best available', audio_only: false },
                      { id: 'bestaudio/best', label: 'Best audio', audio_only: true }
                    ]
                  };
                  return {};
                } }
              };
            """)
            media.goto(base + "/app-ui/subwindow.html?preview=1")
            primary_ratios = []
            focus_ratios = []
            for palette in [
                *(f"preset={name}" for name in (
                    "cyan", "caca-green", "emerald", "teal", "caca-blue", "indigo",
                    "violet", "magenta", "rose", "crimson", "amber",
                )),
                *(f"accent=%23{color}" for color in ("ffffff", "000000", "ffff00", "777777")),
            ]:
                page.goto(f"{base}/?preview=1&{palette}")
                settings = page.locator("[data-dm-open-settings]")
                settings.wait_for()
                assert page.locator("html").get_attribute("lang") == "en"
                assert page.locator("html").get_attribute("data-theme") == "light"
                assert page.get_by_text("Viaje a Japón 2024.jpg", exact=True).count() >= 1
                primary = page.locator(".dm-add-menu-toggle")
                ratio = contrast(primary)
                assert ratio >= 4.5, (palette, "New download", ratio)
                primary_ratios.append(ratio)
                page.keyboard.press("Tab")
                primary.focus()
                assert primary.evaluate("e => e.matches(':focus-visible') && getComputedStyle(e).outlineWidth === '2px'")
                ratio = contrast(primary, "outlineColor", ".dm-host")
                assert ratio >= 3, (palette, "Main focus", ratio)
                focus_ratios.append(ratio)
                appearance = page.evaluate("""async () => {
                  const { appearancePresets, defaultAppearance } = await import('/app-ui/modules/appearance/index.js');
                  const preset = new URL(location.href).searchParams.get('preset');
                  const { intensity } = appearancePresets.find(({ id }) => id === preset) || defaultAppearance;
                  const accent = document.documentElement.style.getPropertyValue('--accent-base');
                  return { theme: 'light', accent, preset: preset || 'custom', intensity };
                }""")
                media.evaluate("appearance => sessionStorage.setItem('test-appearance', JSON.stringify(appearance))", appearance)
                media.goto(base + "/app-ui/subwindow.html?preview=1&source=https%3A%2F%2Fexample.org%2Ffixture")
                analyze = media.locator('[data-action=analyze]')
                analyze.wait_for()
                download = media.locator('[data-action=download]:enabled')
                download.wait_for()
                neutral = media.locator('.actions [data-action=close]')
                assert background_color(primary) == background_color(analyze) == background_color(download), (palette, background_color(primary), background_color(analyze), background_color(download))
                assert background_color(neutral) != background_color(primary), (palette, "Cancel is neutral")
                for button in (analyze, download):
                    ratio = contrast(button)
                    assert ratio >= 4.5, (palette, button.get_attribute("data-action"), ratio)
                    primary_ratios.append(ratio)
                    ratio = contrast(button, "borderTopColor", ".app-window")
                    assert ratio >= 3, (palette, "Multimedia primary boundary", ratio)
                    button.hover()
                    assert background_color(button) == background_color(primary), (palette, "hover fill")
                    media.keyboard.press("Tab")
                    button.focus()
                    assert button.evaluate("e => e.matches(':focus-visible') && getComputedStyle(e).outlineWidth === '2px'")
                    ratio = contrast(button, "outlineColor", ".app-window")
                    assert ratio >= 3, (palette, "Multimedia focus", ratio)
                    focus_ratios.append(ratio)
                settings.press("Enter")
                page.wait_for_selector(".settings-page-general")
                select = page.locator("[data-experience-field=locale]")
                ratio = contrast(select, "borderTopColor", ".settings-workspace")
                assert ratio >= 3, (palette, "Language picker boundary", ratio)
                select.press("Tab")
                select.focus()
                assert select.evaluate("e => e.matches(':focus-visible') && getComputedStyle(e).outlineWidth === '2px'")
                ratio = contrast(select, "outlineColor", ".settings-workspace")
                assert ratio >= 3, (palette, "Settings focus", ratio)
                focus_ratios.append(ratio)
            page.locator("[data-settings-category=downloads]").click()
            page.wait_for_selector(".settings-page-downloads")
            assert page.get_by_role("button", name="Decrease HTTP concurrency").count() == 1
            assert page.get_by_role("button", name="Increase media concurrency").count() == 1
            page.locator("[data-settings-category=appearance]").click()
            page.wait_for_selector(".settings-page-appearance")
            assert page.get_by_role("button", name="Cyan blue", exact=True).count() == 2
            page.locator(".settings-advanced-toggle").click()
            assert page.get_by_role("heading", name="Typography and content", exact=True).is_visible()
            print(f"PASS: 15 light palettes; lowest sampled CTA {min(primary_ratios):.2f}:1, focus {min(focus_ratios):.2f}:1; English controls and original title.")
            browser.close()
        server.shutdown()


if __name__ == "__main__":
    main()
