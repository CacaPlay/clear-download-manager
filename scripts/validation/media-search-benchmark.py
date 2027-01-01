"""Compare metadata-only transport using the verified official Windows folder runtime."""
import argparse
import importlib.util
import itertools
import json
import os
from pathlib import Path
import queue
import subprocess
import tempfile
import threading
import time
import zipfile

spec = importlib.util.spec_from_file_location(
    "engine_benchmark", Path(__file__).with_name("media-engine-benchmark.py"))
engine = importlib.util.module_from_spec(spec)
spec.loader.exec_module(engine)
QUERY = "NASA public domain Hubble images"

def search_args(limit, offset, progressive):
    end = limit + offset
    return ["--ignore-config", "--flat-playlist",
            *(["-j", "--lazy-playlist"] if progressive else ["--dump-single-json"]),
            "--skip-download", "--no-warnings", "--socket-timeout", "4",
            "--retries", "0", "--extractor-retries", "0",
            "--playlist-start", str(offset+1), "--playlist-end", str(end),
            f"ytsearch{end}:{QUERY}"]

def unique_ids(rows):
    return list(dict.fromkeys(x["id"] for x in rows
                if isinstance(x, dict) and isinstance(x.get("id"), str) and x["id"]))

def elapsed(start):
    return round((time.perf_counter()-start)*1000, 2)

def kill_tree(p):
    subprocess.run(["taskkill", "/PID", str(p.pid), "/T", "/F"],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                   timeout=10, check=False)
    if p.poll() is None:
        p.kill()
    p.wait(timeout=10)

def batch(exe, count, offset):
    p = subprocess.Popen([str(exe), *search_args(count, offset, False)],
                         cwd=exe.parent, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    try:
        out, _ = p.communicate(timeout=20)
    except subprocess.TimeoutExpired:
        kill_tree(p)
        return [], "timeout"
    if p.returncode:
        return [], f"exit_{p.returncode}"
    try:
        return unique_ids(json.loads(out)["entries"]), None
    except (ValueError, KeyError, TypeError):
        return [], "invalid_json"

def stream(exe, start):
    p = subprocess.Popen([str(exe), *search_args(20,0,True)], cwd=exe.parent,
                         stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    events = queue.Queue()
    def read():
        try:
            for line in p.stdout:
                events.put((elapsed(start), line))
        finally:
            events.put((elapsed(start), None))
    reader = threading.Thread(target=read, daemon=True)
    reader.start()
    ids = []
    first = ten = None
    malformed = 0
    deadline = time.monotonic()+20
    error = None
    try:
        while True:
            at, line = events.get(timeout=max(0.01,deadline-time.monotonic()))
            if line is None:
                break
            try:
                row = json.loads(line)
            except ValueError:
                malformed += 1
                continue
            for value in unique_ids([row]):
                if value in ids:
                    continue
                ids.append(value)
                if first is None:
                    first = at
                if len(ids) == 10:
                    ten = at
        p.wait(timeout=max(0.01,deadline-time.monotonic()))
        if p.returncode:
            error = f"exit_{p.returncode}"
    except (queue.Empty, subprocess.TimeoutExpired):
        error = "timeout"
        kill_tree(p)
    reader.join(timeout=2)
    if malformed and not error:
        error = "invalid_json_lines"
    return ids, first, ten, error

def trial(exe, mode):
    start = time.perf_counter()
    first = ten = None
    if mode == "two_batches":
        ids, err = batch(exe,10,0)
        if ids:
            first = elapsed(start)
        if len(ids) >= 10:
            ten = first
        if not err:
            extra, err = batch(exe,10,10)
            ids = list(dict.fromkeys(ids+extra))
            if first is None and ids:
                first = elapsed(start)
            if ten is None and len(ids) >= 10:
                ten = elapsed(start)
    elif mode == "one_json":
        ids, err = batch(exe,20,0)
        if ids:
            first = elapsed(start)
        if len(ids) >= 10:
            ten = first
    else:
        ids, first, ten, err = stream(exe,start)
    count = len(ids)
    return {"ok": err is None and count >= 20, "count": count,
            "firstMs": first, "tenMs": ten, "totalMs": elapsed(start),
            "error": err or ("incomplete" if count < 20 else None)}

def summarize_trials(rows):
    def metric(key):
        return engine.summarize([{"ok":r["ok"] and r[key] is not None,"ms":r[key]} for r in rows])
    return {"completeCount":sum(r["ok"] for r in rows),
            "counts":[r["count"] for r in rows],
            "first":metric("firstMs"),"ten":metric("tenMs"),"total":metric("totalMs")}

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--output",type=Path,required=True)
    opts = parser.parse_args()
    if os.name != "nt":
        raise SystemExit("Windows diagnostic only")
    with tempfile.TemporaryDirectory(prefix="cdm-search-bench-") as tmp:
        d = Path(tmp)
        z = engine.get_asset("yt-dlp_win.zip",d)
        folder = d/"folder"
        with zipfile.ZipFile(z) as archive:
            archive.extractall(folder)
        matches = list(folder.rglob("yt-dlp.exe"))
        if len(matches) != 1:
            raise RuntimeError("Unexpected executable layout")
        exe = matches[0]
        if not engine.measure(exe,["--version"],"version")["ok"]:
            raise RuntimeError("Runtime version mismatch")
        modes = ("two_batches","one_json","stream_jsonl")
        samples = {mode:[] for mode in modes}
        # Six order-balanced trials per mode; no downloads, no credentials.
        for order in itertools.permutations(modes):
            for mode in order:
                samples[mode].append(trial(exe,mode))
        summary = {mode:summarize_trials(rows) for mode,rows in samples.items()}
        report = {"version":engine.VERSION,"query":QUERY,
                  "scope":"engine metadata delivery, no app UI or media transfer",
                  "summary":summary,"samples":samples}
        opts.output.parent.mkdir(parents=True,exist_ok=True)
        opts.output.write_text(json.dumps(report,indent=2),encoding="utf-8")
        print(json.dumps(summary,indent=2))

if __name__ == "__main__":
    main()
