#!/usr/bin/env python3
"""Build reproducible unsigned December 2026 MediaTools v3 QA fixtures only.

No download, signing, catalog generation, installation, profile access, or
distribution approval. All software inputs must be the previously verified
official artifacts. Output is for an isolated native test harness.
"""
from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import stat
from zipfile import ZIP_STORED, ZipFile, ZipInfo

SCRIPT = Path(__file__).resolve()
ROOT = SCRIPT.parents[2]
SPEC = importlib.util.spec_from_file_location("historical", ROOT / "scripts/prepare-ytdlp-folder-candidate.py")
C = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(C)
EVIDENCE = ROOT / "docs/audits/media-folder-candidate/runtime-refresh-evidence-20270102.json"
EVIDENCE_SHA = "3caf5ff5f1826d8282162c1b2661c519c73111c5819083134e8bacb41d78011c"
VERSION = "2026.12.12"
UPSTREAM_COMMIT = "86991dfea6bcfd83eb25c29579026f60460aed13"
GENERATIONS = ("1.0.3-folder-refresh-qa.1", "1.0.3-folder-refresh-qa.2")
EXES = {"yt-dlp/yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe", "deno.exe"}
# Computed twice from each exact official input in a memory-only audit.
# A cross-platform ZIP implementation difference must fail closed.
EXPECTED_GENERATIONS = {
    GENERATIONS[0]: ("99fe3a467542a05d4df37e6c024ce615aedaa53111cbba7a49c7328670944a0f",
                     "7ce3b81886c7e3ebc6c1276acf2dd7e04222edc3edcd09d7cfa4562834b49521", 202_153_083),
    GENERATIONS[1]: ("99e8b5e4bf94267238ebc6926e3869c0192fd08ad87bdf7bc09d08f8cb69e6f5",
                     "41b60281a8d273fceff7050fb8507a346f9aac1eaa5d9d870ce699de57850bad", 202_153_083),
}
PINNED_SUPPORT = {
    "ffmpeg.exe": ("9.0.2", 31_374_848, "e88ac9e6896275df773cde74e48a88312c3c76814956682440a0f8e52c35b74f"),
    "ffprobe.exe": ("9.0.2", 31_156_736, "787482513fe1031d2b8ec400aae34204f6f18d1ea9cc27d8b0643e5d3772c6c3"),
    "deno.exe": ("2.9.8", 98_081_568, "924397800533d3eb0ed0c889b20ad70e18b970d93acd8135bc043f425e528266"),
}


def load_evidence():
    C.require_pinned_file(EVIDENCE, EVIDENCE_SHA)
    evidence = C.parse_json(EVIDENCE.read_bytes())
    stable = evidence["stable"]
    if (evidence["status"] != "RESEARCH_ONLY_NOT_APPROVED_NOT_A_CATALOG"
            or stable["version"] != VERSION or stable["sourceCommit"] != UPSTREAM_COMMIT):
        raise ValueError("unexpected QA evidence")
    return stable["onedir"]


def native_name(name):
    # Match the native folder_v3 inventory rules without relaxing them.
    C.safe_name(name)
    if len(name) > 220 or any(len(p) > 100 or p.startswith(".") or
                             not re.fullmatch(r"[A-Za-z0-9_.-]+", p) or re.fullmatch(r"(?:COM|LPT)[0-9]", p.split(".", 1)[0].upper())
                             for p in name.split("/")):
        raise ValueError("invalid native inventory path")
    if name not in EXES and not name.startswith("yt-dlp/_internal/"):
        raise ValueError("unexpected native inventory path")
    return name


def make_manifest(generation, upstream, support):
    if generation not in GENERATIONS:
        raise ValueError("not a disposable QA generation")
    files = []
    if len(upstream) != 143 or sum(p["bytes"] for p in upstream) != 41_490_940:
        raise ValueError("invalid external folder pin count or byte total")
    for p in upstream:
        files.append({"name": native_name("yt-dlp/" + p["path"]), "version": VERSION,
                      "size": p["bytes"], "sha256": p["sha256"]})
    if set(support) != set(PINNED_SUPPORT):
        raise ValueError("unexpected legacy support inventory")
    for name, p in support.items():
        if (p["version"], p["size"], p["sha256"]) != PINNED_SUPPORT[name]:
            raise ValueError("legacy support identity changed")
        files.append({"name": native_name(name), "version": p["version"],
                      "size": p["size"], "sha256": p["sha256"]})
    files.sort(key=lambda p: p["name"])
    nodes = {}
    names = set()
    for p in files:
        name = p["name"]
        if name.lower() in names or type(p["size"]) != int or not 0 <= p["size"] <= C.MAX_FILE_BYTES:
            raise ValueError("ambiguous native inventory file")
        if (name in EXES and p["size"] == 0) or not C.HEX_DIGEST.fullmatch(p["sha256"]):
            raise ValueError("invalid native file pin")
        names.add(name.lower())
        C.register_path(nodes, name, False)
    if not EXES <= {p["name"] for p in files} or len(files) != 146 or sum(p["size"] for p in files) != 202_104_092:
        raise ValueError("incomplete native inventory")
    return {"schemaVersion": 2, "layout": "yt-dlp-onedir", "version": generation, "files": files}


def zip_entry(name):
    # Fixed ordering/timestamp/permissions, stored compression only; no dependence
    # on zlib and no production download-size claim. Keep candidate local.
    info = ZipInfo(name, date_time=(2020, 1, 1, 0, 0, 0))
    info.create_system = 3
    info.external_attr = (stat.S_IFREG | 0o644) << 16
    info.compress_type = ZIP_STORED
    return info


def assemble(destination, folder, legacy, manifest, old_manifest):
    folder_members = C.archive_members(folder, allow_directories=True)
    legacy_members, _ = C.check_package(legacy, old_manifest)
    expected_folder = {p["name"].removeprefix("yt-dlp/") for p in manifest["files"]
                       if p["name"].startswith("yt-dlp/")}
    if set(folder_members) != expected_folder:
        raise ValueError("official archive members differ from exact pinned inventory")
    with ZipFile(destination, mode="w", compression=ZIP_STORED, allowZip64=False) as out:
        out.writestr(zip_entry(C.MANIFEST_NAME), C.canonical_json(manifest))
        for pin in manifest["files"]:
            name = pin["name"]
            archive, entry = ((folder, folder_members[name.removeprefix("yt-dlp/")])
                              if name.startswith("yt-dlp/") else (legacy, legacy_members[name]))
            if entry.file_size != pin["size"]:
                raise ValueError("candidate input length differs from manifest")
            with archive.open(entry) as source, out.open(zip_entry(name), "w") as target:
                if C.stream_digest(source, pin["size"], target) != pin["sha256"]:
                    raise ValueError("candidate input digest differs from manifest")
    return manifest


def verify_package(archive, manifest):
    members = C.archive_members(archive)
    pins = {p["name"]: p for p in manifest["files"]}
    if set(members) != set(pins) | {C.MANIFEST_NAME}:
        raise ValueError("unexpected QA package inventory")
    if members[C.MANIFEST_NAME].file_size > C.MAX_MANIFEST_BYTES:
        raise ValueError("manifest exceeds bound")
    if archive.read(members[C.MANIFEST_NAME]) != C.canonical_json(manifest):
        raise ValueError("native manifest bytes differ")
    for name, p in pins.items():
        if members[name].file_size != p["size"] or members[name].compress_type != ZIP_STORED:
            raise ValueError("unexpected QA package member layout")
        with archive.open(members[name]) as source:
            if C.stream_digest(source, p["size"]) != p["sha256"]:
                raise ValueError("QA package member digest differs")


def prepare(folder_path, legacy_path, output):
    upstream = load_evidence()
    _, old = C.legacy_inventory(legacy_path)
    support = {p["name"]: p for p in old["files"] if p["artifact"] != "yt-dlp"}
    output.mkdir(parents=True, exist_ok=False)
    reports = []
    with (C.open_pinned_zip(folder_path, upstream["sha256"], upstream["bytes"]) as folder,
          C.open_pinned_zip(legacy_path, C.LEGACY_PACKAGE_SHA256, C.LEGACY_PACKAGE_BYTES) as legacy):
        for generation in GENERATIONS:
            manifest = make_manifest(generation, upstream["files"], support)
            manifest_sha = hashlib.sha256(C.canonical_json(manifest)).hexdigest()
            expected_manifest, expected_package, expected_bytes = EXPECTED_GENERATIONS[generation]
            if manifest_sha != expected_manifest:
                raise ValueError("December QA manifest digest mismatch")
            paths = []
            try:
                for suffix in ("", ".repro"):
                    path = output / f"media-tools-{generation}{suffix}.unsigned.cdmcomponent"
                    paths.append(path)
                    with path.open("xb") as stream:
                        assemble(stream, folder, legacy, manifest, old)
                        stream.flush()
                        os.fsync(stream.fileno())
                    with ZipFile(path) as archive:
                        verify_package(archive, manifest)
                digest = C.sha256_file(paths[0])
                if C.sha256_file(paths[1]) != digest or paths[0].stat().st_size != paths[1].stat().st_size:
                    raise ValueError("byte reproduction mismatch")
                if digest != expected_package or paths[0].stat().st_size != expected_bytes:
                    raise ValueError("December QA package differs from pinned memory-only reproduction")
                reports.append({"version": generation, "files": len(manifest["files"]),
                                "installedBytes": sum(p["size"] for p in manifest["files"]),
                                "packageBytes": paths[0].stat().st_size, "packageSha256": digest,
                                "manifestSha256": manifest_sha,
                                "sameEnvironmentByteReproduced": True})
                (output / f"{generation}.manifest.json").write_bytes(C.canonical_json(manifest) + b"\n")
            except BaseException:
                for path in paths:
                    path.unlink(missing_ok=True)
                raise
            finally:
                if len(paths) == 2:
                    paths[1].unlink(missing_ok=True)
    report = {"candidateOnly": True, "distributionApproval": "PENDING_DECEMBER_SOURCE_REVIEW",
              "upstreamVersion": VERSION, "upstreamSourceCommit": UPSTREAM_COMMIT,
              "upstreamFolderSha256": upstream["sha256"], "legacyPackageSha256": C.LEGACY_PACKAGE_SHA256,
              "evidenceSha256": EVIDENCE_SHA, "compression": "ZIP_STORED",
              "notAnActivationProof": True, "fixtureSignaturesGenerated": False,
              "generations": reports}
    (output / "prepare-report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--official-zip", required=True, type=Path)
    parser.add_argument("--legacy-package", required=True, type=Path)
    parser.add_argument("--new-output-directory", required=True, type=Path)
    args = parser.parse_args()
    prepare(args.official_zip, args.legacy_package, args.new_output_directory)


if __name__ == "__main__":
    main()
