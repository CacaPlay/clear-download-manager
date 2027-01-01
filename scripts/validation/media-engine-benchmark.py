"""Diagnostic only: compare identical official yt-dlp builds without installing MediaTools."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time
import urllib.request
import zipfile

VERSION = "2026.08.19"
BASE = f"https://github.com/yt-dlp/yt-dlp/releases/download/{VERSION}"
ASSETS = {
    "yt-dlp.exe": "66674953fe251b89f4d08c5f0e35e0728679bd67ab3d7d05c0562af101dd3e7a",
    "yt-dlp_win.zip": "30b4c14aafab6082becff7881e41b76df46dc43ea7633479410a91e29da492bf",
}

def summarize(samples):
    ms = sorted(s["ms"] for s in samples if s["ok"])
    return {
        "successes": len(ms), "failures": len(samples) - len(ms),
        "median_ms": round(statistics.median(ms), 2) if ms else None,
        "p95_ms": round(ms[math.ceil(len(ms) * .95)-1], 2) if ms else None,
    }

def search_args():
    # Metadata only, no account credentials, no media transfer.
    return ["--ignore-config", "--flat-playlist", "--dump-single-json",
            "--skip-download", "--no-warnings", "--socket-timeout", "4",
            "--retries", "0", "--extractor-retries", "0",
            "--playlist-start", "1", "--playlist-end", "10",
            "ytsearch10:NASA public domain Hubble images"]

def get_asset(name, directory):
    path = directory / name
    h = hashlib.sha256()
    with urllib.request.urlopen(
        urllib.request.Request(f"{BASE}/{name}", headers={"User-Agent": "CDM-metadata-benchmark"}),
        timeout=60,
    ) as src, path.open("xb") as dest:
        total = 0
        while chunk := src.read(1024 * 1024):
            total += len(chunk)
            if total > 100_000_000:
                raise RuntimeError("asset exceeds size bound")
            h.update(chunk)
            dest.write(chunk)
    if h.hexdigest() != ASSETS[name]:
        raise RuntimeError(f"checksum mismatch: {name}")
    return path

def measure(exe, args, mode):
    start = time.perf_counter()
    p = subprocess.Popen([str(exe), *args], cwd=exe.parent,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        out, err = p.communicate(timeout=30)
    except subprocess.TimeoutExpired:
        # Kill tree before returning a timeout observation on Windows.
        subprocess.run(["taskkill", "/PID", str(p.pid), "/T", "/F"],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                       timeout=10, check=False)
        if p.poll() is None:
            p.kill()
        p.communicate(timeout=10)
        return {"ok": False, "ms": round((time.perf_counter()-start)*1000, 2), "error": "timeout"}
    result = {"ok": p.returncode == 0, "ms": round((time.perf_counter()-start)*1000, 2)}
    if p.returncode != 0:
        result["error"] = err.decode("utf-8", "replace")[-600:].strip()
        return result
    if mode == "version":
        result["version"] = out.decode("utf-8", "replace").strip()
        result["ok"] = result["version"] == VERSION
    else:
        try:
            entries = json.loads(out)["entries"]
            result["count"] = sum(isinstance(x, dict) and bool(x.get("id")) for x in entries)
            result["ok"] = result["count"] > 0
            if not result["ok"]:
                result["error"] = "no validated metadata results"
        except (ValueError, KeyError, TypeError):
            result.update(ok=False, error="invalid metadata JSON")
    return result

def paired(exes, args, mode, n):
    samples = {name: [] for name in exes}
    for i in range(n):
        names = list(exes)
        if i % 2:
            names.reverse()
        for name in names:
            samples[name].append(measure(exes[name], args, mode))
    return {name: {"samples": rows, **summarize(rows)} for name, rows in samples.items()}

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--search-pairs", type=int, default=5, choices=range(0, 11))
    opts = parser.parse_args()
    if os.name != "nt":
        raise SystemExit("This diagnostic must run on Windows.")
    # Pin the original CDM asset independently of the official folder asset.
    root = Path(__file__).resolve().parents[2]
    catalog = json.loads((root / "distribution/components/component-catalog-v2.json").read_text())
    item = next(f for c in catalog["payload"]["components"] if c["id"] == "media-tools"
                for f in c["files"] if f["artifact"] == "yt-dlp")
    if item["version"] != VERSION or item["sha256"] != ASSETS["yt-dlp.exe"]:
        raise RuntimeError("baseline no longer matches CDM signed catalog")
    with tempfile.TemporaryDirectory(prefix="cdm-media-benchmark-") as tmp:
        d = Path(tmp)
        binary = get_asset("yt-dlp.exe", d)
        zipped = get_asset("yt-dlp_win.zip", d)
        folder = d / "folder"
        with zipfile.ZipFile(zipped) as z:
            z.extractall(folder)
        matches = list(folder.rglob("yt-dlp.exe"))
        if len(matches) != 1:
            raise RuntimeError("unexpected folder executable layout")
        exes = {"standalone": binary, "folder": matches[0]}
        first = paired(exes, ["--version"], "version", 1)
        if any(not x["successes"] for x in first.values()):
            raise RuntimeError(f"version comparison failed: {first}")
        warm = paired(exes, ["--version"], "version", 20)
        search = paired(exes, search_args(), "search", opts.search_pairs)
        report = {
            "version": VERSION, "asset_sha256": ASSETS,
            "scope": "CLI diagnostic; first invocation is not a guaranteed cold OS cache; no app UI or media downloads",
            "first_invocation": first, "warm_invocation": warm,
            "metadata_search": search,
        }
        opts.output.parent.mkdir(parents=True, exist_ok=True)
        opts.output.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
        # Avoid printing response text or other provider details in the step log.
        print(json.dumps({key: {name: {k: v for k,v in row.items() if k != "samples"}
                                for name,row in report[key].items()}
                          for key in ("first_invocation", "warm_invocation", "metadata_search")}, indent=2))

if __name__ == "__main__":
    main()
