"""Verify the staged v2 asset inventory after Rust verifies its production signature."""

import argparse
import hashlib
import json
import re
from pathlib import Path
from zipfile import ZipFile

COMPONENT_NAME = "torrent-engine-2.0.0.cdmcomponent"
ENGINE_NAME = "cdm-torrent-engine.exe"
NOTICES_NAME = "LIBTORRENT-THIRD-PARTY-NOTICES.txt"
CATALOG_NAME = "component-catalog-v2.json"
UNSIGNED_NAME = "component-catalog-v2.unsigned.json"


def require(condition, error):
    if not condition:
        raise ValueError(error)


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def check_assets(directory, old_catalog, tag, minimum_cdm_version):
    require(re.fullmatch(r"components-[1-9][0-9]{0,19}-[1-9][0-9]{0,7}", tag), "invalid component tag")
    required = {CATALOG_NAME, COMPONENT_NAME, NOTICES_NAME}
    paths = {p.name: p for p in directory.iterdir()}
    require(required <= paths.keys() <= required | {UNSIGNED_NAME}, "unexpected stable component release inventory")
    require(all(p.is_file() and not p.is_symlink() for p in paths.values()), "invalid release inventory file type")
    legacy = read_json(old_catalog)["payload"]
    require(legacy["catalogVersion"] == "1", "expected the v1 predecessor")
    document = read_json(paths[CATALOG_NAME])
    require(set(document) == {"payload", "signature"} and bool(document["signature"]), "expected a signed envelope")
    v2 = document["payload"]
    require(v2["schemaVersion"] == 2 and v2["catalogVersion"] == "2", "expected v2 catalog")
    require(v2["sequence"] > legacy["sequence"] and v2["keyId"] == legacy["keyId"], "catalog sequence or signing identity changed incorrectly")
    if UNSIGNED_NAME in paths:
        require(read_json(paths[UNSIGNED_NAME]) == v2, "signed payload differs from staged v2")
    old_media = [c for c in legacy["components"] if c["id"] == "media-tools"]
    new_media = [c for c in v2["components"] if c["id"] == "media-tools"]
    require(len(old_media) == 1 and new_media == old_media, "MediaTools must not change")
    torrents = [c for c in v2["components"] if c["id"] == "torrent-engine"]
    require(len(v2["components"]) == 2 and len(torrents) == 1, "unexpected v2 component set")
    engine = torrents[0]
    package_url = f"https://github.com/CacaPlay/clear-download-manager/releases/download/{tag}/{COMPONENT_NAME}"
    expected = {
        "version": "2.0.0", "assetName": COMPONENT_NAME, "releaseTag": tag,
        "packageUrl": package_url, "minimumCdmVersion": minimum_cdm_version,
        "capabilities": ["bittorrent"], "correspondingSources": [],
    }
    require(all(engine.get(k) == val for k, val in expected.items()), "incorrect Torrent Engine contract")
    component = paths[COMPONENT_NAME].read_bytes()
    require(len(component) == engine["packageBytes"] and hashlib.sha256(component).hexdigest() == engine["packageSha256"], "component package digest mismatch")
    expected_notices = [{
        "runtimeId": "libtorrent", "spdx": "BSD-3-Clause", "noticeFile": NOTICES_NAME,
        "noticeSha256": hashlib.sha256(paths[NOTICES_NAME].read_bytes()).hexdigest(),
    }]
    require(engine["licenseNotices"] == expected_notices, "libtorrent notices mismatch")
    with ZipFile(paths[COMPONENT_NAME]) as archive:
        require(sorted(archive.namelist()) == sorted(["component.json", ENGINE_NAME]), "package must contain only its manifest and libtorrent engine")
        installed = archive.read(ENGINE_NAME)
        files = [{
            "artifact": "libtorrent", "name": ENGINE_NAME, "version": "2.1.3",
            "sha256": hashlib.sha256(installed).hexdigest(), "size": len(installed),
        }]
        manifest = {
            "schemaVersion": 1, "id": "torrent-engine", "version": "2.0.0",
            "capabilities": ["bittorrent"], "dependencies": [], "files": files,
        }
        require(json.loads(archive.read("component.json")) == manifest and engine["files"] == files, "package contents do not match the signed inventory")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("old_catalog", type=Path)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--minimum-cdm-version", required=True)
    args = parser.parse_args()
    check_assets(args.directory, args.old_catalog, args.tag, args.minimum_cdm_version)
    print("PASS: v2 asset inventory and unchanged MediaTools match the catalog.")


if __name__ == "__main__":
    main()
