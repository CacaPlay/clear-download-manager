#!/usr/bin/env python3
"""Real CDM Deb package, real public media, no browser credentials or mocks."""
import json
import os
from pathlib import Path
import runpy
import sqlite3
import subprocess
import sys
import tempfile
from time import sleep
from urllib.error import HTTPError

native = runpy.run_path(str(Path(__file__).with_name("linux-chromium-capture.py")))
raw_wd, session, wait = (native[key] for key in ("webdriver", "app_session", "wait_for"))


def wd(route, body=None, method=None):
    try:
        return raw_wd(route, body, method)
    except HTTPError as error:
        detail = error.read(1500).decode(errors="replace")
        endpoint = "/".join(route.split("/")[3:])
        raise RuntimeError(f"Desktop test step {method or ('POST' if body is not None else 'GET')} /{endpoint}: "
                           f"HTTP {error.code} {detail}") from error
PROFILE = "lat.cacaplay.cacatools.downloadmanager.test"
SOURCES = {
    "Vimeo": "https://vimeo.com/1084537",
    "Dailymotion": "https://www.dailymotion.com/video/xqdlrf",
    "YouTube": "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
}

def require(result, message):
    if not result:
        raise RuntimeError(message)

def phase(label, result):
    print(f"{label}: {result}", flush=True)

def check(source, runtime, quality):
    with tempfile.TemporaryDirectory(prefix="cdm-live-media-") as root:
        work = Path(root)
        env = dict(os.environ, CDM_MEDIA_E2E_ACCEPTANCE="1",
                   CDM_MEDIA_E2E_RUNTIME_DIR=str(runtime), CDM_MEDIA_E2E_URLS="",
                   CDM_MEDIA_E2E_REPORT=str(work / "unused-fixtures.json"))
        for key in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR"):
            path = work / key
            path.mkdir(mode=0o700)
            env[key] = str(path)
        db_path = work / "XDG_DATA_HOME" / PROFILE / "clear-download-manager.sqlite3"

        try:
            probe = subprocess.run(
                [str(runtime / "yt-dlp"), "--ignore-config", "--compat-options", "no-certifi",
                 "--skip-download", "--dump-single-json", "--no-playlist", "--socket-timeout", "8",
                 "--retries", "0", source], capture_output=True, timeout=24, check=True)
            formats = json.loads(probe.stdout).get("formats", [])
            compact = {(str(f.get("protocol")), f.get("width") or 0, f.get("height") or 0)
                       for f in formats if f.get("vcodec") != "none"}
            phase("PROVIDER FORMATS (protocol, width, height)", sorted(compact))
        except (OSError, ValueError, subprocess.SubprocessError):
            phase("PROVIDER FORMATS", "unavailable")
        with session(env) as js:
            route = "/session/" + js.session_id
            def handles():
                return wd(route + "/window/handles")
            def switch(handle):
                wd(route + "/window", {"handle": handle}, "POST")
            def select_window(which, selector):
                for handle in handles():
                    if handle in which:
                        continue
                    switch(handle)
                    if js("return !!document.querySelector(arguments[0]);", selector):
                        return handle
                return None
            def click(selector):
                if not js("const b=document.querySelector(arguments[0]); return !!b && !b.disabled;", selector):
                    return False
                element = wd(route + "/element", {"using": "css selector", "value": selector})
                token = element["element-6066-11e4-a52e-4f735466cecf"]
                wd(route + "/element/" + token + "/click", {}, "POST")
                return True
            def input_value(selector, value):
                return js("""const e=document.querySelector(arguments[0]); if (!e) return false;
                    e.focus(); e.value=arguments[1];
                    e.dispatchEvent(new Event('input',{bubbles:true})); return true;""", selector, value)

            main = handles()[0]
            print("Desktop ready; analyzing provider URL.", flush=True)
            wait("The installed CDM toolbar did not appear.",
                 lambda: js("return !!document.querySelector('[data-dm-unified-input]');"))
            require(input_value("[data-dm-unified-input]", source), "Could not enter the URL.")
            require(js("""const b=document.querySelector('[data-dm-unified-submit]');
                if (!b || b.disabled) return false; b.click(); return true;"""), "Could not click Analyze.")
            prep = wait("The preparation window did not open.",
                        lambda: select_window({main}, "[data-role=url]"))
            def analysis():
                return js("""const title = document.querySelector('.media-title')?.textContent;
                    const button = document.querySelector('[data-action=download]');
                    const message = document.querySelector('[data-role=footer-status]')?.textContent;
                    const error = document.querySelector('[data-action=retry],[data-action=retry-analysis]');
                    return title && button && !button.disabled ? {title} :
                        error ? {error: document.querySelector('main.content')?.innerText?.slice(0, 240) || message} : null;""")
            try:
                analyzed = wait("Analysis did not offer a playable download.", analysis, timeout=38)
            except RuntimeError:
                body = js("return document.querySelector('main.content')?.innerText?.slice(0,240);")
                raise RuntimeError("Analysis did not offer a download: " + (body or "no status"))
            require(not analyzed.get("error"), analyzed.get("error"))
            phase("ANALYSIS", analyzed["title"])

            def playable():
                status = js("""const v=document.querySelector('.player-video');
                    const s=document.querySelector('.player-shell'); if (!v || !s) return null;
                    return { t:v.currentTime, size:v.videoWidth, paused:v.paused, ready:v.readyState,
                             state:s.dataset.playerState, source:s.dataset.playerSource };""")
                if status and status["state"] == "error":
                    return {"error": js("return document.querySelector('.player-state-card')?.innerText?.slice(0,200);")}
                return status if status and status["size"] > 0 and status["t"] > 1 else None

            online_ok = False
            preview = None
            try:
                require(click("[data-action=preview]"), "Could not click Preview.")
                preview = wait("No online preview window.", lambda: select_window({main, prep}, ".player-shell"))
                for _ in range(5):
                    if js("return document.querySelector('.player-video')?.currentTime > 0;"):
                        break
                    sleep(.5)
                if js("return document.querySelector('.player-video')?.paused;"):
                    click("[data-player-action=play]")
                state = wait("Online preview never decoded advancing video.", playable, timeout=32)
                require(not state.get("error") and state.get("source") == "preview", state)
                require(sqlite3.connect(db_path).execute("select count(*) from media_jobs").fetchone()[0] == 0,
                        "Preview inadvertently enqueued a download.")
                phase("PREVIEW", f"playing ({state['size']}px)")
                online_ok = True
            except RuntimeError as error:
                phase("PREVIEW FAILED", error)
            finally:
                if preview and preview in handles():
                    switch(preview)
                    wd(route + "/window", method="DELETE")
            switch(prep)

            height = None if quality == "best" else js("""const q=document.querySelector('select[data-role=quality]');
                if (!q || q.disabled) return 0;
                const heights=[...q.options].map(o=>Number(o.value)).filter(x=>x>0);
                const height=heights.filter(x=>x<=480).sort((a,b)=>b-a)[0]
                    || heights.sort((a,b)=>a-b)[0];
                if (!height) return 0;
                q.value=String(height); q.dispatchEvent(new Event('change',{bubbles:true}));
                return height;""")
            require(height or quality == "best", "No real numeric resolution was selectable.")
            phase("QUALITY", f"{height}p" if height else "Best available")
            require(input_value("[data-role=filename]", "CDM live QA"), "Could not set output name.")
            require(click("[data-action=download]"), "Could not confirm the download.")
            switch(main)
            def downloaded():
                with sqlite3.connect(db_path) as connection:
                    row = connection.execute(
                        "select j.id,j.status,j.progress,m.output_path,m.error from jobs j "
                        "join media_jobs m on m.job_id = j.id where m.requested_filename = ?",
                        ("CDM live QA",)).fetchone()
                return row if row and (row[1] == "failed" or (row[1] == "completed" and row[2] == 100 and row[3])) else None

            job = wait("Video did not complete at 100%.", downloaded, timeout=150)
            if job[1] != "completed":
                for partial in work.glob(f"**/.cdm-work/{job[0]}/*"):
                    if partial.is_file() and partial.suffix in {".mp4", ".webm", ".mkv"}:
                        probe = subprocess.run(["ffprobe", "-v", "error", "-show_entries",
                            "stream=codec_type,width,height", "-of", "compact=p=0", str(partial)],
                            timeout=10, capture_output=True, text=True)
                        phase("STAGED FILE DIMENSIONS", probe.stdout.strip())
                raise RuntimeError("Download failed: " + str(job[4] or "")[:200])
            path = Path(job[3])
            require(path.is_file() and path.stat().st_size > 0, "No final video file was written.")
            result = subprocess.check_output(["ffprobe", "-v", "error", "-show_entries",
                "stream=codec_type,height:format=duration", "-of", "json", str(path)], timeout=12)
            meta = json.loads(result)
            require(any(s.get("codec_type") == "audio" for s in meta["streams"]), "No saved audio stream.")
            require(any(s.get("codec_type") == "video" and (height is None or s.get("height") == height) for s in meta["streams"]),
                    "The downloaded resolution did not match the chosen quality.")
            phase("DOWNLOAD", f"100%; {path.stat().st_size} bytes, {meta['format']['duration']} s, video + audio")

            phase("FINAL VIDEO HEIGHT", next(s["height"] for s in meta["streams"] if s["codec_type"] == "video"))
            require(click(f'[data-dm-open-player="{job[0]}"]'), "No player control on the completed download.")
            def local_player_or_chooser():
                player = select_window({main}, ".player-shell")
                if player:
                    return "player"
                switch(main)
                return "chooser" if js("return !!document.querySelector('dialog.local-video-player-dialog[open]')") else None

            ready = wait("Neither the local player nor its chooser opened.", local_player_or_chooser, timeout=12)
            if ready == "chooser":
                radio = 'dialog.local-video-player-dialog input[value="builtin"]'
                require(click(radio), "Could not choose the built-in player.")
                once = 'dialog.local-video-player-dialog .local-video-player-actions button:first-child'
                wait("The Just once action did not become enabled.", lambda: js(
                    "return document.querySelector(arguments[0])?.disabled === false;", once))
                require(click(once), "Could not open the built-in player.")
                wait("No local player window.", lambda: select_window({main}, ".player-shell"))
            sleep(1)
            if js("return document.querySelector('.player-video')?.paused;"):
                click("[data-player-action=play]")
            state = wait("Local player never decoded advancing video.", playable, timeout=15)
            require(not state.get("error") and state.get("source") == "local", state)
            phase("LOCAL PLAYBACK", f"playing ({state['size']}px)")
            return online_ok


if __name__ == "__main__":
    require(os.geteuid() != 0 and os.environ.get("DISPLAY"), "Need an isolated desktop user.")
    provider, runtime_path, quality = sys.argv[1:]
    try:
        sys.exit(0 if check(SOURCES[provider], Path(runtime_path).resolve(strict=True), quality) else 1)
    except (RuntimeError, OSError) as ex:
        phase("FAILED", ex)
        sys.exit(1)
