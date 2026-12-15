#!/usr/bin/env python3
"""Verify installed WebKitGTK search and desktop layout without a remote provider."""
import os
from pathlib import Path
import runpy
import tempfile

native = runpy.run_path(str(Path(__file__).with_name("linux-chromium-capture.py")))
app_session, ensure, wait_for = (native[name] for name in ("app_session", "ensure", "wait_for"))
FIXTURE = """#!/usr/bin/env python3
import json, sys
request = next((word for word in sys.argv if word.startswith('ytsearch')), '')
query = request.partition(':')[2].lower()
if query == 'cdm provider rejection':
    print('ERROR: HTTP Error 403: Forbidden', file=sys.stderr)
    raise SystemExit(1)
if query not in ('cdm search fixture', 'cdm genuinely empty'):
    raise SystemExit(2)
first = sys.argv[sys.argv.index('--playlist-start') + 1] == '1'
entries = [{'id':'cdm-search-fixture', 'title':'CDM native fixture result',
            'webpage_url':'https://example.test/media'}] if first and query == 'cdm search fixture' else []
print(json.dumps({'entries': entries}))
"""


def main():
    ensure(os.geteuid() != 0 and os.environ.get("DISPLAY"), "Run under the private desktop as the Test user.")
    with tempfile.TemporaryDirectory(prefix="cdm-search-layout-") as name:
        work = Path(name)
        runtime = work / "helpers"
        runtime.mkdir()
        for helper in ("ffmpeg", "ffprobe"):
            (runtime / helper).symlink_to("/usr/bin/" + helper)
        fake = runtime / "yt-dlp"
        fake.write_text(FIXTURE, encoding="utf-8")
        fake.chmod(0o700)
        env = dict(os.environ, CDM_MEDIA_E2E_ACCEPTANCE="1", CDM_MEDIA_E2E_RUNTIME_DIR=str(runtime),
                   CDM_MEDIA_E2E_URLS="", CDM_MEDIA_E2E_REPORT=str(work / "unused-playlist.json"))
        for key, subdir in [("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
                            ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime")]:
            directory = work / subdir
            directory.mkdir(mode=0o700)
            env[key] = str(directory)

        with app_session(env) as execute:
            wait_for("Native unified search input did not mount.",
                     lambda: execute("return !!document.querySelector('[data-dm-unified-input]')"))

            wait_for("Linux beta label did not replace the orange developer marker.",
                     lambda: execute("""return !!document.querySelector('#linux-beta-notice summary')
                        && !document.querySelector('[data-progress-engine-diagnostic]');"""))
            ensure(execute("""const beta = document.querySelector('#linux-beta-notice');
                       beta.querySelector('summary').click();
                       return beta.open && !beta.querySelector('[data-linux-beta-report]').disabled;"""),
                   "Linux beta feedback is not accessible from its toggle.")
            execute("document.querySelector('#linux-beta-notice summary').click();")

            def enter(query):
                execute("""const input = document.querySelector('[data-dm-unified-input]');
                    input.focus();
                    input.value = arguments[0];
                    input.dispatchEvent(new Event('input', { bubbles:true }));
                    return true;""", query)

            enter("cdm search fixture")
            wait_for("Fixture did not traverse native search and produce a real list option.",
                     lambda: execute("""return [...document.querySelectorAll('[data-dm-suggestion-index]')]
                        .some(el => el.textContent.includes('CDM native fixture result'));"""))
            enter("cdm provider rejection")
            wait_for("Provider rejection again looked like an empty search.",
                     lambda: execute("""return !!document.querySelector('[data-dm-unified-retry-component]')
                        && /proveedor no permitió|provider did not allow/i.test(
                          document.querySelector('.dm-unified-suggestions').textContent);"""))
            enter("cdm genuinely empty")
            wait_for("A successful empty list was not distinguished from a provider failure.",
                     lambda: execute("""const empty = document.querySelector('.dm-suggestion-empty');
                        return !!empty && /No se encontraron coincidencias|No matches found/i.test(empty.textContent)
                          && !document.querySelector('[data-dm-unified-retry-component]');"""))
            enter("")
            print("PASS: installed WebKitGTK list shows native fixture, explicit retry on 403, and an honest empty state.", flush=True)

            def sidebar():
                return execute("""const rail = document.querySelector('.dm-zen-sidebar');
                    const brand = document.querySelector('.dm-nav-wordmark');
                    const top = document.querySelector('.dm-zen-top');
                    if (!rail || !brand || !top) return null;
                    const viewport = document.documentElement.clientWidth;
                    const bounds = top.getBoundingClientRect();
                    const brandBounds = brand.getBoundingClientRect();
                    return {width: viewport, collapsed: rail.classList.contains('has-collapsed-sidebar'),
                      fits: bounds.left >= -1 && bounds.right <= viewport + 1,
                      brandFits: [...brand.querySelectorAll('strong,small')]
                        .every(el => {
                          const range = document.createRange(); range.selectNodeContents(el);
                          return [...range.getClientRects()].every(rect =>
                            rect.left >= brandBounds.left - 2 && rect.right <= brandBounds.right + 2);
                        })};""")

            first = wait_for("Native desktop sidebar did not mount.", sidebar)

            def toggle():
                ok = execute("""const b = document.querySelector('[data-dm-nav-toggle]');
                    if (!b) return false;
                    b.click(); return true;""")
                ensure(ok, "Desktop sidebar toggle missing.")

            if first["collapsed"]:
                toggle()

            def expanded():
                value = sidebar()
                return value if value and not value["collapsed"] and value["fits"] and value["brandFits"] else None

            shown = wait_for("Expanded sidebar or download toolbar exceeds its native desktop viewport.", expanded, timeout=10)
            toggle()
            wait_for("Collapsed sidebar or download toolbar exceeds its native desktop viewport.",
                     lambda: (x := sidebar()) and x["collapsed"] and x["fits"], timeout=10)
            print(f"PASS: installed expanded/collapsed desktop rail and toolbar fit at {shown['width']} CSS pixels.",
                  flush=True)


if __name__ == "__main__":
    main()
