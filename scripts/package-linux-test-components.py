"""Package pinned Linux x86-64 runtime binaries for the isolated CDM Test build."""

import argparse
from hashlib import file_digest, sha256
import json
from pathlib import Path
import re
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

MAX_FILE_BYTES = 256 * 1024 * 1024
RULES = {
    "torrent-engine": ("2.0.0", ["bittorrent"], [("libtorrent", "cdm-torrent-engine")]),
    "media-tools": (
        "1.0.1",
        ["media-extraction", "media-merge", "media-probe", "media-transcode", "js-runtime"],
        [(name, name) for name in ("yt-dlp", "ffmpeg", "ffprobe", "deno")],
    ),
}


def package(runtime, output, kind, versions):
    version, capabilities, inventory = RULES[kind]
    files = []
    binaries = []
    for artifact, name in inventory:
        executable = runtime / name
        if executable.is_symlink() or not executable.is_file():
            raise ValueError(f"{name}: expected a regular runtime file")
        if not 64 <= executable.stat().st_size <= MAX_FILE_BYTES:
            raise ValueError(f"{name}: runtime size is invalid")
        data = executable.read_bytes()
        if (data[:7] != b"\x7fELF\x02\x01\x01" or data[16:18] not in (b"\x02\0", b"\x03\0")
                or data[18:20] != b"\x3e\0"):
            raise ValueError(f"{name}: expected a Linux x86-64 ELF executable")
        pin_version = versions[artifact]
        if not re.fullmatch(r"[A-Za-z0-9.+_-]{1,64}", pin_version):
            raise ValueError(f"{name}: invalid runtime version")
        files.append({
            "artifact": artifact, "name": name, "version": pin_version,
            "sha256": sha256(data).hexdigest(), "size": len(data),
        })
        binaries.append((name, data))
    manifest = {
        "schemaVersion": 1, "id": kind, "version": version,
        "capabilities": capabilities, "dependencies": [], "files": files,
    }
    output.mkdir(parents=True, exist_ok=True)
    destination = output / f"{kind}-{version}-linux-x86_64.cdmcomponent"
    with ZipFile(destination, "w") as bundle:
        entries = [("component.json", json.dumps(manifest, separators=(",", ":")).encode())]
        for name, data in entries + binaries:
            bundle.writestr(ZipInfo(name), data, ZIP_DEFLATED, compresslevel=9)
    with destination.open("rb") as stream:
        digest = file_digest(stream, "sha256").hexdigest()
    return {"package_bytes": destination.stat().st_size, "package_sha256": digest, "manifest": manifest}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runtime", type=Path, help="directory containing verified native runtime files")
    parser.add_argument("versions_json", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--kind", choices=sorted(RULES), action="append", required=True)
    args = parser.parse_args()
    versions = json.loads(args.versions_json.read_text(encoding="utf-8"))
    packages = [package(args.runtime, args.output, kind, versions) for kind in dict.fromkeys(args.kind)]
    (args.output / "linux-test-component-pins.json").write_text(
        json.dumps(packages, separators=(",", ":")) + "\n", encoding="utf-8",
    )


if __name__ == "__main__":
    main()
