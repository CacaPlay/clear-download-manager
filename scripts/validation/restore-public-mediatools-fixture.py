"""Disposable Windows CI only: faithfully restore an existing officially
signed MediaTools generation. Never modify trust, compiled policy, catalog
sequence state, an existing active pointer, or a user's installation.
The unmodified public app performs its normal native validation on startup
and for every search. A separate same-length corruption control proves
that restoring signed bytes does not bypass the preflight.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import tempfile
import zipfile

PACKAGE_SHA = "179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88"
CATALOG_SHA = "d77727f2317b0d6ee86676617b3c714f8d6c6d8591452f7cd91315558c7a2c05"
PINS = {
    "yt-dlp.exe": "66674953fe251b89f4d08c5f0e35e0728679bd67ab3d7d05c0562af101dd3e7a",
    "deno.exe": "924397800533d3eb0ed0c889b20ad70e18b970d93acd8135bc043f425e528266",
    "ffmpeg.exe": "e88ac9e6896275df773cde74e48a88312c3c76814956682440a0f8e52c35b74f",
    "ffprobe.exe": "787482513fe1031d2b8ec400aae34204f6f18d1ea9cc27d8b0643e5d3772c6c3",
}

def digest(path):
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()

def safe(path):
    for p in (path, *path.parents):
        try:
            m = p.lstat()
        except FileNotFoundError:
            continue
        if stat.S_ISLNK(m.st_mode) or getattr(m, "st_file_attributes", 0) & 0x400:
            raise RuntimeError("unsafe reparse in disposable fixture")

def copy_pinned(archive, name, target, expected_size):
    entry = archive.getinfo(name)
    if entry.is_dir() or entry.file_size != expected_size or entry.flag_bits & 1:
        raise RuntimeError("invalid pinned ZIP entry")
    total = 0
    h = hashlib.sha256()
    with archive.open(entry) as source, target.open("xb") as dest:
        while chunk := source.read(64 * 1024):
            total += len(chunk)
            if total > expected_size:
                raise RuntimeError("oversized pinned ZIP entry")
            h.update(chunk)
            dest.write(chunk)
        dest.flush()
        os.fsync(dest.fileno())
    if total != expected_size or h.hexdigest() != PINS[name]:
        raise RuntimeError("installed pin mismatch")

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", choices=["stage","corrupt","restore"], required=True)
    parser.add_argument("--package", type=Path, required=True)
    parser.add_argument("--catalog", type=Path, required=True)
    args = parser.parse_args()
    if os.name != "nt" or os.environ.get("CI") != "true" or not os.environ.get("RUNNER_TEMP"):
        raise RuntimeError("disposable Windows runner only")
    safe(args.package); safe(args.catalog)
    if args.package.stat().st_size != 88957291 or digest(args.package) != PACKAGE_SHA or digest(args.catalog) != CATALOG_SHA:
        raise RuntimeError("exact published inputs required")
    catalog = json.loads(args.catalog.read_bytes())
    payload = catalog["payload"]
    [approved] = [c for c in payload["components"] if c["id"] == "media-tools"]
    if payload["catalogVersion"] != "2" or payload["sequence"] != 20 or approved["packageSha256"] != PACKAGE_SHA or approved["version"] != "1.0.1":
        raise RuntimeError("published catalog identity mismatch")
    with zipfile.ZipFile(args.package) as archive:
        if len(archive.namelist()) != 5 or set(archive.namelist()) != {"component.json", *PINS}:
            raise RuntimeError("package inventory mismatch")
        raw_manifest = archive.read("component.json")
        manifest = json.loads(raw_manifest)
        if any(manifest.get(k) != approved.get(k) for k in ("id","version","capabilities","files")):
            raise RuntimeError("signed catalog/manifest mismatch")
        if {f["name"]: f["sha256"] for f in manifest["files"]} != PINS:
            raise RuntimeError("signed pins mismatch")
        sizes = {f["name"]: f["size"] for f in manifest["files"]}
        root = Path(os.environ["LOCALAPPDATA"]) / "lat.cacaplay.cacatools.downloadmanager" / "components" / "media-tools"
        version = root / "versions" / ("1.0.1-" + PACKAGE_SHA[:16])
        pointer = root / "active.json"
        marker = Path(os.environ["RUNNER_TEMP"]) / "public-signed-media-fixture-receipt.json"
        safe(root); safe(version); safe(pointer); safe(marker)
        pointer_value = {"schemaVersion":1,"directory":version.name,"package_sha256":PACKAGE_SHA,"catalog_sequence":20,"catalog_sha256":CATALOG_SHA}
        if args.mode == "stage":
            if pointer.exists() or version.exists() or marker.exists():
                raise RuntimeError("refusing existing installation; disposable fixture required")
            version.mkdir(parents=True)
            for name, size in sizes.items():
                copy_pinned(archive,name,version/name,size)
            (version/"component.json").write_bytes(raw_manifest)
            (version/"catalog.json").write_bytes(args.catalog.read_bytes())
            # Exactly the native ActivePointer shape and signed proof. Never
            # fabricate the catalog high-water state or modify the catalog.
            temporary = root/"active.fixture.tmp"
            with temporary.open("x",encoding="utf-8") as f:
                json.dump(pointer_value,f,separators=(",",":"));f.flush();os.fsync(f.fileno())
            os.replace(temporary,pointer)
            marker.write_text(json.dumps({"fixtureOnly":True,"packageSha256":PACKAGE_SHA,"catalogSha256":CATALOG_SHA}),encoding="utf-8")
        else:
            # Only the version created by this exact fixture is mutable.
            if not marker.exists() or json.loads(pointer.read_bytes()) != pointer_value or digest(version/"catalog.json") != CATALOG_SHA:
                raise RuntimeError("fixture ownership or original proof mismatch")
            deno = version/"deno.exe"
            safe(deno)
            if args.mode == "corrupt":
                if digest(deno) != PINS["deno.exe"]:
                    raise RuntimeError("negative control requires genuine original bytes")
                length = deno.stat().st_size
                with deno.open("r+b") as handle:
                    byte=handle.read(1)
                    handle.seek(0);handle.write(bytes([byte[0]^1]));handle.flush();os.fsync(handle.fileno())
                if deno.stat().st_size != length or digest(deno) == PINS["deno.exe"]:
                    raise RuntimeError("negative control did not alter digest")
            else:
                temporary = version/"deno.fixture-recovery.tmp"
                copy_pinned(archive,"deno.exe",temporary,sizes["deno.exe"])
                os.replace(temporary,deno)
                if any(digest(version/name) != pin for name,pin in PINS.items()):
                    raise RuntimeError("restored pins mismatch")
        print(json.dumps({"fixtureOnly":True,"mode":args.mode,"catalogSequence":20,"files":4,"packageSha256":PACKAGE_SHA,"catalogSha256":CATALOG_SHA}))

if __name__ == "__main__":
    main()
