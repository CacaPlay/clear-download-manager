"""Stage an unsigned v2 catalog and exact Torrent Engine assets. Does not publish."""

import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path
from zipfile import ZipFile

ENGINE_VERSION = "2.1.3"
COMPONENT_VERSION = "2.0.0"
NOTICE = "LIBTORRENT-THIRD-PARTY-NOTICES.txt"
REPOSITORY = "https://github.com/CacaPlay/clear-download-manager/releases/download"


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def collect_notices(archive):
    with ZipFile(archive) as package:
        names = [entry.filename for entry in package.infolist() if not entry.is_dir()]
        licenses = sorted(name for name in names if name.startswith("licenses/"))
        if len(licenses) != len(set(licenses)) or any(
            not re.fullmatch(r"licenses/[a-z0-9_-]+\.txt", name) for name in licenses
        ):
            raise ValueError("invalid or duplicate notice name")
        if not {
            "licenses/libtorrent.txt",
            "licenses/try_signal.txt",
            "licenses/openssl.txt",
            "licenses/boost-json.txt",
        }.issubset(licenses):
            raise ValueError("missing notices from the verified Windows build")
        notices = ["Clear Download Manager Torrent Engine 2.0.0 (libtorrent 2.1.3): third-party notices\n"]
        for name in licenses:
            if not 0 < package.getinfo(name).file_size <= 256 * 1024:
                raise ValueError(f"invalid notice size: {name}")
            contents = package.read(name).decode("utf-8-sig").rstrip()
            if not contents:
                raise ValueError(f"empty notice: {name}")
            notices.append(f"--- {name.removeprefix('licenses/')} ---\n{contents}\n")
    return "\n".join(notices) + "\n"


def run(args):
    if not re.fullmatch(r"components-[1-9][0-9]{0,19}-[1-9][0-9]{0,7}", args.tag):
        raise ValueError("expected an immutable components-* release tag")
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)", args.minimum_cdm_version):
        raise ValueError("expected an exact stable CDM version")
    if not 1 <= args.sequence < 2**53 or not 0 < args.expires_at - args.issued_at <= 90 * 86400:
        raise ValueError("invalid v2 catalog sequence or lifetime")
    legacy = json.loads(args.verified_legacy_catalog.read_text(encoding="utf-8"))
    base = legacy["payload"]
    if base["catalogVersion"] != "1" or base["schemaVersion"] != 2 or not legacy["signature"]:
        raise ValueError("input must be a signed v1 catalog already verified by the release verifier")
    if base["keyId"] != "component-catalog-2026-01":
        raise ValueError("unexpected production key ID")
    source_components = {component["id"]: component for component in base["components"]}
    if len(base["components"]) != 2 or set(source_components) != {"media-tools", "torrent-engine"}:
        raise ValueError("the signed v1 catalog does not have the exact component set")
    if any(file["artifact"] == "aria2" for file in source_components["media-tools"]["files"]):
        raise ValueError("MediaTools must not contain aria2")
    if tuple(map(int, source_components["torrent-engine"]["version"].split("."))) >= tuple(
        map(int, COMPONENT_VERSION.split("."))
    ):
        raise ValueError("new Torrent Engine version must exceed the v1 component")

    notices = collect_notices(args.build_zip)
    args.output.mkdir(parents=True, exist_ok=False)
    component_name = f"torrent-engine-{COMPONENT_VERSION}.cdmcomponent"
    component_path = args.output / component_name
    size_path = component_path.with_suffix(".size.json")
    wrapper = Path(__file__).with_name("make-test-component.py")
    subprocess.run([sys.executable, str(wrapper), str(args.build_zip), str(component_path)], check=True)
    size_path.unlink()
    with ZipFile(component_path) as package:
        manifest = json.loads(package.read("component.json"))
        files = manifest["files"]
        if manifest["version"] != COMPONENT_VERSION or len(files) != 1 or files[0]["version"] != ENGINE_VERSION:
            raise ValueError("component/runtime versions do not match the v2 inventory")
    notice_path = args.output / NOTICE
    notice_path.write_bytes(notices.encode("utf-8"))
    torrent = dict(
        id="torrent-engine",
        version=COMPONENT_VERSION,
        releaseTag=args.tag,
        assetName=component_name,
        packageUrl=f"{REPOSITORY}/{args.tag}/{component_name}",
        packageBytes=component_path.stat().st_size,
        packageSha256=sha256(component_path),
        capabilities=["bittorrent"],
        minimumCdmVersion=args.minimum_cdm_version,
        files=files,
        correspondingSources=[],
        licenseNotices=[
            dict(runtimeId="libtorrent", spdx="BSD-3-Clause", noticeFile=NOTICE, noticeSha256=sha256(notice_path))
        ],
    )
    payload = dict(
        schemaVersion=2,
        catalogVersion="2",
        sequence=args.sequence,
        keyId=base["keyId"],
        issuedAt=args.issued_at,
        expiresAt=args.expires_at,
        components=[source_components["media-tools"], torrent],
    )
    (args.output / "component-catalog-v2.unsigned.json").write_text(
        json.dumps(payload, indent=2) + "\n", encoding="utf-8"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build_zip", type=Path)
    parser.add_argument("verified_legacy_catalog", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--minimum-cdm-version", required=True)
    for argument in ("sequence", "issued-at", "expires-at"):
        parser.add_argument(f"--{argument}", type=int, required=True)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
