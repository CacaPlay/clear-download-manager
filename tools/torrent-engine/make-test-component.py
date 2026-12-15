"""Wrap a verified Windows build as the exact optional component the Test accepts."""
import argparse
import hashlib
import json
import re
import struct
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

ENGINE = "cdm-torrent-engine.exe"
ENGINE_VERSION = "2.1.3"
COMPONENT_VERSION = "2.0.0"
MAX_BINARY = 64 * 1024 * 1024


def sha(data):
    return hashlib.sha256(data).hexdigest()


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("build_zip", type=Path)
    cli.add_argument("output", type=Path)
    cli.add_argument("--github-env", type=Path)
    cli.add_argument("--component-version", default=COMPONENT_VERSION)
    args = cli.parse_args()
    if not re.fullmatch(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", args.component_version):
        cli.error("component version must be a semantic version")
    metadata = json.loads(args.build_zip.with_suffix(".json").read_text(encoding="utf-8-sig"))
    if metadata["libtorrent_version"] != ENGINE_VERSION or metadata["target"] != "windows-x86_64":
        raise ValueError("wrong component input")
    if metadata["zip_bytes"] != args.build_zip.stat().st_size or metadata["sha256"] != sha(args.build_zip.read_bytes()):
        raise ValueError("raw component size or digest mismatch")
    with ZipFile(args.build_zip) as src:
        if src.namelist().count(ENGINE) != 1 or not 0 < src.getinfo(ENGINE).file_size <= MAX_BINARY:
            raise ValueError("invalid engine entry")
        binary = src.read(ENGINE)
    pe = struct.unpack_from("<I", binary, 0x3c)[0]
    if binary[:2] != b"MZ" or binary[pe:pe+6] != b"PE\0\0\x64\x86":
        raise ValueError("not a Windows x64 PE")
    if len(binary) != metadata["executable_bytes"]:
        raise ValueError("executable size mismatch")

    digest = sha(binary)
    manifest = {
        "schemaVersion": 1,
        "id": "torrent-engine",
        "version": args.component_version,
        "capabilities": ["bittorrent"],
        "dependencies": [],
        "files": [{"artifact": "libtorrent", "name": ENGINE, "version": ENGINE_VERSION,
                   "sha256": digest, "size": len(binary)}],
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with ZipFile(args.output, "w", ZIP_DEFLATED, compresslevel=9) as package:
        package.writestr("component.json", json.dumps(manifest, separators=(",", ":")))
        package.writestr(ENGINE, binary)
    notes = {
        "component_version": args.component_version,
        "libtorrent_version": ENGINE_VERSION,
        "component_bytes": args.output.stat().st_size,
        "component_sha256": sha(args.output.read_bytes()),
        "installed_executable_bytes": len(binary),
        "executable_sha256": digest,
        "distribution_zip_with_notices_bytes": args.build_zip.stat().st_size,
    }
    args.output.with_suffix(".size.json").write_text(json.dumps(notes, indent=2)+"\n", encoding="utf-8")
    if args.github_env:
        with args.github_env.open("a", encoding="utf-8") as env:
            env.write(f"CDM_TEST_LIBTORRENT_SHA256={digest}\n")
            env.write(f"CDM_TEST_LIBTORRENT_BYTES={len(binary)}\n")
            env.write(f"CDM_TEST_LIBTORRENT_PACKAGE_BYTES={notes['component_bytes']}\n")
    print(json.dumps(notes))


if __name__ == "__main__":
    main()
