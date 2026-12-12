"""Exercise real video pixels and volume hit targets through the player page."""
import http.server
import io
import os
from pathlib import Path
import subprocess
import threading

from PIL import Image
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]


def color_bands(width, height):
    # Uneven color bands make loss of either vertical edge easy to detect.
    source = (bytes([255, 0, 0]) * width * (height // 4)
              + bytes([0, 255, 0]) * width * (height // 2)
              + bytes([0, 0, 255]) * width * (height // 4))
    return subprocess.run([
        "ffmpeg", "-v", "error", "-f", "rawvideo", "-pixel_format", "rgb24",
        "-video_size", f"{width}x{height}", "-framerate", "1", "-i", "-",
        "-c:v", "libvpx", "-f", "webm", "pipe:1",
    ], input=source, capture_output=True, check=True).stdout


def main():
    fixtures = {"/portrait.webm": color_bands(270, 480), "/square.webm": color_bands(360, 360)}

    class Handler(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, directory=ROOT, **kwargs)

        def log_message(self, *_args):
            pass

        def do_GET(self):
            if self.path not in fixtures:
                return super().do_GET()
            data = fixtures[self.path]
            self.send_response(200)
            self.send_header("Content-Type", "video/webm")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            with sync_playwright() as playwright:
                browser = playwright.chromium.launch(executable_path=os.environ.get("CDM_CHROMIUM"), headless=True)
                page = browser.new_page(viewport={"width": 1280, "height": 720}, reduced_motion="reduce")
                page.add_init_script("""
                    const listeners = {};
                    window.playerEvents = listeners;
                    window.__TAURI__ = {
                      core: {
                        convertFileSrc: path => '/' + path,
                        invoke: async (command, args) => {
                          if (command === 'player_media_snapshot') return {
                            job_id: 1, title: 'Fixture', status: 'completed',
                            progress: 100, kind: 'video', playable: true,
                            local_path: new URL(location).searchParams.get('fixture') + '.webm'
                          };
                          if (command === 'player_window_action' && args.action === 'fullscreen')
                            listeners['player-fullscreen-changed']?.({payload: true});
                          return null;
                        }
                      },
                      event: {listen: async (name, listener) => {
                        listeners[name] = listener;
                        return () => delete listeners[name];
                      }}
                    };
                """)
                errors = []
                for fixture in ("portrait", "square"):
                    page.goto(f"http://127.0.0.1:{server.server_port}/app-ui/player/index.html?job=1&fixture={fixture}")
                    page.wait_for_function("document.querySelector('video').readyState >= 2 && document.body.classList.contains('player-entry-complete')")
                    for width, height, fullscreen in [(960, 620, False), (1512, 864, False), (1680, 900, True)]:
                        page.set_viewport_size({"width": width, "height": height})
                        page.mouse.move(1, 1)
                        if fullscreen:
                            page.keyboard.press("f")
                            page.wait_for_selector('[data-player-fullscreen="on"]')
                        # Inspection of playback pixels is independent of chrome visibility.
                        page.add_style_tag(content=".player-titlebar,.player-controls{visibility:hidden!important}")
                        stage = page.locator(".player-media-wrap").bounding_box()
                        video = page.locator("video").bounding_box()
                        image = Image.open(io.BytesIO(page.screenshot())).convert("RGB")
                        x = round(stage["x"] + stage["width"] / 2)
                        top = round(stage["y"] + 14)
                        bottom = round(stage["y"] + stage["height"] - 14)
                        pixels = image.getpixel((x, top)), image.getpixel((x, bottom))
                        side = image.getpixel((8, round(stage["y"] + stage["height"] / 2)))
                        if not (pixels[0][0] > 200 and pixels[1][2] > 200 and max(side) < 20):
                            errors.append(f"{fixture} {width}x{height} fullscreen={fullscreen} stage={stage} video={video} bands={pixels} side={side}")
                page.set_viewport_size({"width": 1280, "height": 720})
                page.goto(f"http://127.0.0.1:{server.server_port}/app-ui/player/index.html?job=1&fixture=square")
                page.wait_for_function("document.querySelector('video').readyState >= 2")
                mute = page.locator('[data-player-action="mute"]')
                panel = page.locator("[data-player-volume-popover]")
                slider = panel.locator("input")
                mute.hover()
                page.wait_for_function("getComputedStyle(document.querySelector('[data-player-volume-popover]')).opacity === '1'")
                a, b, c = (target.bounding_box() for target in (mute, panel, slider))
                if not b["x"] >= a["x"] + a["width"] + 5:
                    errors.append(f"Volume overlaps/no gutter: mute={a} panel={b}")
                for dimension, size in (("x", "width"), ("y", "height")):
                    if abs(b[dimension] + b[size] / 2 - c[dimension] - c[size] / 2) > 1:
                        errors.append(f"Slider is off-center on {dimension}: panel={b} slider={c}")
                gutter_x = a["x"] + a["width"] + 2
                center_y = a["y"] + a["height"] / 2
                page.mouse.move(gutter_x, center_y)
                page.wait_for_timeout(200)  # Longer than the hover close grace period.
                assert panel.evaluate("node => getComputedStyle(node).visibility") == "visible"
                slider.hover()
                assert panel.evaluate("node => getComputedStyle(node).visibility") == "visible"
                page.mouse.move(1, 1)
                page.wait_for_function("getComputedStyle(document.querySelector('[data-player-volume-popover]')).visibility === 'hidden'")
                mute.focus()
                page.wait_for_function("getComputedStyle(document.querySelector('[data-player-volume-popover]')).visibility === 'visible'")
                page.keyboard.press("Tab")
                assert slider.evaluate("node => document.activeElement === node")
                assert not errors, "\n" + "\n".join(errors)
                print("Player geometry passed: portrait/square pixels, side bars, volume spacing and centering.")
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()
