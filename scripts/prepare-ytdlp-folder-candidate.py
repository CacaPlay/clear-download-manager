#!/usr/bin/env python3
"""Build and exercise an UNSIGNED, OFFLINE MediaTools onedir QA candidate.

This is deliberately not an application installer, updater, catalog signer,
or production resolver. The CLI never writes an application's profile. It
uses hash-pinned software inputs and a disposable private test store.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import statistics
import tempfile
import time
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[1]
UPSTREAM_VERSION = "2026.08.19"
UPSTREAM_SOURCE_COMMIT = "3a08beaf031ab68f966401ead017ac81fe8486cf"
FOLDER_ASSET = "yt-dlp_win.zip"
FOLDER_URL = f"https://github.com/yt-dlp/yt-dlp/releases/download/{UPSTREAM_VERSION}/{FOLDER_ASSET}"
FOLDER_SHA256 = "30b4c14aafab6082becff7881e41b76df46dc43ea7633479410a91e29da492bf"
FOLDER_BYTES = 18_087_041
FOLDER_FILES = 140
FOLDER_INSTALLED_BYTES = 31_081_723
LEGACY_CATALOG_SHA256 = "d77727f2317b0d6ee86676617b3c714f8d6c6d8591452f7cd91315558c7a2c05"
LEGACY_PACKAGE_SHA256 = "179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88"
LEGACY_PACKAGE_BYTES = 88_957_291
CANDIDATE_VERSION = "1.0.2-folder-qa.1"
CANDIDATE_NAME = f"media-tools-{CANDIDATE_VERSION}.unsigned.cdmcomponent"
MAX_FILES = 512
MAX_FILE_BYTES = 256 * 1024 * 1024
MAX_COMPONENT_BYTES = 512 * 1024 * 1024
MAX_MANIFEST_BYTES = 256 * 1024
MANIFEST_NAME = "component.json"
HEX_DIGEST = re.compile(r"[0-9a-f]{64}\Z")
SAFE_SEGMENT = re.compile(r"[A-Za-z0-9_.+\-]+\Z")
RESERVED_WINDOWS = {"CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"} | {
    f"{family}{number}" for family in ("COM", "LPT") for number in range(1, 10)
}
VERSION_LEAF = re.compile(r"[A-Za-z0-9_.+\-]{1,160}\Z")
CHUNK = 128 * 1024


def canonical_json(value):
    return json.dumps(value, ensure_ascii=True, sort_keys=True, separators=(",", ":")).encode("utf-8")


def reject_duplicate_json(pairs):
    result = {}
    for name, value in pairs:
        if name in result:
            raise ValueError(f"duplicate JSON key: {name}")
        result[name] = value
    return result


def parse_json(raw):
    if len(raw) > MAX_MANIFEST_BYTES:
        raise ValueError("manifest JSON exceeds size limit")
    return json.loads(raw, object_pairs_hook=reject_duplicate_json)


def safe_name(name):
    """Validate Windows-portable relative names without normalizing aliases."""
    if not isinstance(name, str) or not name or len(name) > 240:
        raise ValueError("invalid relative path")
    for part in name.split("/"):
        if (
            not SAFE_SEGMENT.fullmatch(part) or part in (".", "..")
            or part.endswith((".", " "))
            or part.split(".", 1)[0].upper() in RESERVED_WINDOWS
        ):
            raise ValueError(f"unsafe component path: {name!r}")
    return name


def register_path(nodes, name, directory):
    """Reject case aliases and file/directory prefix conflicts."""
    parts = safe_name(name).split("/")
    for index in range(1, len(parts) + 1):
        path = "/".join(parts[:index])
        is_dir = index < len(parts) or directory
        key = path.lower()
        previous = nodes.get(key)
        if previous is not None and previous != (path, is_dir):
            raise ValueError(f"conflicting Windows component path: {path!r}")
        nodes[key] = (path, is_dir)


def archive_members(archive, allow_directories=False):
    names = set()
    nodes = {}
    members = {}
    total = 0
    if len(archive.infolist()) > MAX_FILES:
        raise ValueError("too many archive entries")
    for entry in archive.infolist():
        directory = entry.is_dir()
        name = entry.filename[:-1] if directory else entry.filename
        if entry.orig_filename != entry.filename or name.lower() in names:
            raise ValueError("duplicate or ambiguous ZIP name")
        names.add(name.lower())
        register_path(nodes, name, directory)
        mode = stat.S_IFMT(entry.external_attr >> 16)
        if entry.flag_bits & 1 or entry.external_attr & 0x0400:
            raise ValueError("encrypted or reparse ZIP member")
        if mode not in (0, stat.S_IFDIR if directory else stat.S_IFREG):
            raise ValueError("unsupported ZIP entry type")
        if directory:
            if not allow_directories or entry.file_size:
                raise ValueError("unexpected directory entry")
            continue
        if entry.file_size > MAX_FILE_BYTES or entry.file_size < 0:
            raise ValueError("member exceeds individual size limit")
        total += entry.file_size
        if total > MAX_COMPONENT_BYTES:
            raise ValueError("archive exceeds expanded size limit")
        members[name] = entry
    return members


def assert_regular(path):
    metadata = Path(path).lstat()
    if not stat.S_ISREG(metadata.st_mode) or getattr(metadata, "st_file_attributes", 0) & 0x400:
        raise ValueError(f"not a regular non-linked file: {path}")
    return metadata


def assert_directory(path):
    metadata = Path(path).lstat()
    if not stat.S_ISDIR(metadata.st_mode) or getattr(metadata, "st_file_attributes", 0) & 0x400:
        raise ValueError(f"not a regular non-linked directory: {path}")


@contextmanager
def regular_input(path):
    """Keep the verified descriptor open; do not re-open a mutable ZIP path."""
    path = Path(path)
    before = assert_regular(path)
    fd = os.open(path, os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0))
    with os.fdopen(fd, "rb") as stream:
        opened = os.fstat(stream.fileno())
        if not stat.S_ISREG(opened.st_mode) or (opened.st_dev, opened.st_ino, opened.st_size) != (before.st_dev, before.st_ino, before.st_size):
            raise ValueError("input changed before opening")
        yield stream


def sha256_file(path):
    with regular_input(path) as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def require_pinned_file(path, digest, size=None):
    metadata = assert_regular(path)
    if metadata.st_size > MAX_COMPONENT_BYTES or (size is not None and metadata.st_size != size):
        raise ValueError(f"unexpected size for pinned input {path.name}")
    if sha256_file(path) != digest:
        raise ValueError(f"SHA-256 mismatch for pinned input {path.name}")


@contextmanager
def open_pinned_zip(path, digest, size=None):
    with regular_input(path) as stream:
        length = os.fstat(stream.fileno()).st_size
        if length > MAX_COMPONENT_BYTES or (size is not None and length != size):
            raise ValueError("unexpected pinned archive size")
        if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
            raise ValueError("pinned archive SHA-256 mismatch")
        stream.seek(0)
        with ZipFile(stream) as archive:
            yield archive


def stream_digest(stream, size, writer=None):
    hasher = hashlib.sha256()
    read_bytes = 0
    while data := stream.read(CHUNK):
        read_bytes += len(data)
        if read_bytes > size or read_bytes > MAX_FILE_BYTES:
            raise ValueError("archive data expands beyond its declaration")
        hasher.update(data)
        if writer is not None:
            writer.write(data)
    if read_bytes != size:
        raise ValueError("archive entry length mismatch")
    return hasher.hexdigest()


def inventory(archive, members):
    result = []
    for name, entry in sorted(members.items()):
        with archive.open(entry) as stream:
            digest = stream_digest(stream, entry.file_size)
        result.append({"name": name, "size": entry.file_size, "sha256": digest})
    return result


def expected_files(manifest):
    if manifest.get("id") != "media-tools" or manifest.get("schemaVersion") not in (1, 2):
        raise ValueError("unsupported QA manifest")
    version = manifest.get("version", "")
    if not VERSION_LEAF.fullmatch(version) or version in (".", ".."):
        raise ValueError("invalid version")
    records = manifest.get("files")
    if not isinstance(records, list) or not records or len(records) >= MAX_FILES:
        raise ValueError("invalid file inventory")
    files = {}
    nodes = {}
    total = 0
    register_path(nodes, MANIFEST_NAME, False)
    for record in records:
        if not isinstance(record, dict):
            raise ValueError("invalid file record")
        name = safe_name(record.get("name"))
        size = record.get("size")
        digest = record.get("sha256", "")
        if (
            name == MANIFEST_NAME or name in files
            or type(size) is not int or not 0 <= size <= MAX_FILE_BYTES
            or not isinstance(digest, str) or not HEX_DIGEST.fullmatch(digest)
        ):
            raise ValueError("invalid file pin")
        register_path(nodes, name, False)
        files[name] = record
        total += size
    if total > MAX_COMPONENT_BYTES:
        raise ValueError("manifest exceeds expanded size limit")
    return files


def check_package(archive, manifest):
    members = archive_members(archive)
    files = expected_files(manifest)
    if set(members) != set(files) | {MANIFEST_NAME}:
        raise ValueError("missing or unlisted package members")
    entry = members[MANIFEST_NAME]
    if entry.file_size > MAX_MANIFEST_BYTES:
        raise ValueError("manifest too large")
    if parse_json(archive.read(entry)) != manifest:
        raise ValueError("package manifest differs from the externally trusted inventory")
    for name, record in files.items():
        if members[name].file_size != record["size"]:
            raise ValueError("package entry size differs from its pin")
    return members, files


def sync_directory(path):
    # The proof runs in a private temporary directory. Native Windows rollout
    # must reuse CDM's durable Win32 activation helper, not this Python code.
    if os.name != "nt":
        fd = os.open(path, os.O_RDONLY | getattr(os, "O_DIRECTORY", 0))
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def verify_tree(directory, manifest):
    """Verify every expected byte and reject undeclared paths and links."""
    directory = Path(directory)
    assert_directory(directory)
    files = expected_files(manifest)
    expected_paths = set(files) | {MANIFEST_NAME}
    expected_dirs = {
        "/".join(name.split("/")[:index])
        for name in expected_paths for index in range(1, len(name.split("/")))
    }
    actual_files = set()
    actual_dirs = set()
    pending = [(directory, "")]
    while pending:
        current, prefix = pending.pop()
        with os.scandir(current) as entries:
            for entry in entries:
                name = safe_name(f"{prefix}/{entry.name}" if prefix else entry.name)
                path = Path(entry.path)
                metadata = path.lstat()
                if getattr(metadata, "st_file_attributes", 0) & 0x400 or stat.S_ISLNK(metadata.st_mode):
                    raise ValueError("unexpected reparse point in installed version")
                if stat.S_ISDIR(metadata.st_mode):
                    if name not in expected_dirs:
                        raise ValueError(f"unlisted directory: {name}")
                    actual_dirs.add(name)
                    pending.append((path, name))
                elif stat.S_ISREG(metadata.st_mode):
                    if name not in expected_paths:
                        raise ValueError(f"unlisted file: {name}")
                    actual_files.add(name)
                    if name == MANIFEST_NAME:
                        if metadata.st_size > MAX_MANIFEST_BYTES or path.read_bytes() != canonical_json(manifest):
                            raise ValueError("installed manifest changed")
                    else:
                        pin = files[name]
                        if metadata.st_size != pin["size"] or sha256_file(path) != pin["sha256"]:
                            raise ValueError(f"installed file failed integrity check: {name}")
                else:
                    raise ValueError(f"unsupported installed entry: {name}")
    if actual_files != expected_paths or actual_dirs != expected_dirs:
        raise ValueError("installed version has missing entries")
    return directory


def stage_package(root, package, manifest, digest):
    """Prepare a new content-addressed version in a private QA store."""
    root, package = Path(root), Path(package)
    assert_directory(root)
    versions = root / "versions"
    versions.mkdir(exist_ok=True)
    assert_directory(versions)
    final_leaf = f"{manifest['version']}-{digest[:16]}"
    if not VERSION_LEAF.fullmatch(final_leaf):
        raise ValueError("invalid version directory")
    final = versions / final_leaf
    if os.path.lexists(final):
        raise ValueError("refusing to overwrite an existing version directory")
    staged = Path(tempfile.mkdtemp(prefix=".stage-", dir=versions))
    try:
        with open_pinned_zip(package, digest) as archive:
            members, files = check_package(archive, manifest)
            for name, record in sorted(files.items()):
                target = staged.joinpath(*name.split("/"))
                target.parent.mkdir(parents=True, exist_ok=True)
                assert_directory(target.parent)
                with archive.open(members[name]) as input_stream, target.open("xb") as output:
                    if stream_digest(input_stream, record["size"], output) != record["sha256"]:
                        raise ValueError(f"file hash mismatch: {name}")
                    output.flush()
                    os.fsync(output.fileno())
            with (staged / MANIFEST_NAME).open("xb") as output:
                output.write(canonical_json(manifest))
                output.flush()
                os.fsync(output.fileno())
            verify_tree(staged, manifest)
            for path in sorted((p for p in staged.rglob("*") if p.is_dir()), key=lambda p: len(p.parts), reverse=True):
                sync_directory(path)
            sync_directory(staged)
        if os.path.lexists(final):
            raise ValueError("version directory became occupied")
        # Both directories live under the same private temporary QA root.
        # The production implementation must serialize operations under the
        # existing ComponentManager operation lock and use no-clobber promotion.
        os.rename(staged, final)
        sync_directory(versions)
    except BaseException:
        if staged.exists():
            shutil.rmtree(staged)
        raise
    return {
        "version": manifest["version"],
        "directory": final_leaf,
        "packageSha256": digest,
        "manifestSha256": hashlib.sha256(canonical_json(manifest)).hexdigest(),
    }


def verify_pin(root, pin, trusted):
    if not isinstance(pin, dict) or set(pin) != {"version", "directory", "packageSha256", "manifestSha256"}:
        raise ValueError("invalid activation pin")
    digest = pin["packageSha256"]
    manifest = trusted.get(digest)
    if manifest is None:
        raise ValueError("version not in the externally trusted QA inventory")
    leaf = pin["directory"]
    if (
        not isinstance(leaf, str) or not VERSION_LEAF.fullmatch(leaf)
        or leaf != f"{manifest['version']}-{digest[:16]}"
        or pin["version"] != manifest["version"]
        or pin["manifestSha256"] != hashlib.sha256(canonical_json(manifest)).hexdigest()
    ):
        raise ValueError("activation pointer differs from trusted pin")
    versions = Path(root) / "versions"
    assert_directory(versions)
    return verify_tree(versions / leaf, manifest)


def read_pointer(root):
    path = Path(root) / "active.json"
    assert_regular(path)
    if path.stat().st_size > MAX_MANIFEST_BYTES:
        raise ValueError("activation pointer too large")
    value = parse_json(path.read_bytes())
    if not isinstance(value, dict) or set(value) != {"schemaVersion", "active", "previous"} or value["schemaVersion"] != 1:
        raise ValueError("invalid activation pointer")
    return value


def write_pointer(root, active, previous, before_commit=None):
    root = Path(root)
    assert_directory(root)
    path = root / "active.json"
    if os.path.lexists(path):
        assert_regular(path)
    fd, name = tempfile.mkstemp(prefix=".active-", suffix=".tmp", dir=root)
    temporary = Path(name)
    try:
        with os.fdopen(fd, "wb") as output:
            output.write(canonical_json({"schemaVersion": 1, "active": active, "previous": previous}))
            output.flush()
            os.fsync(output.fileno())
        if before_commit:
            before_commit()
        os.replace(temporary, path)
        sync_directory(root)
    finally:
        temporary.unlink(missing_ok=True)


def activate(root, pin, trusted, before_commit=None):
    verify_pin(root, pin, trusted)
    previous = None
    if os.path.lexists(Path(root) / "active.json"):
        previous = read_pointer(root)["active"]
        verify_pin(root, previous, trusted)
    write_pointer(root, pin, previous, before_commit)


def resolve_active(root, trusted):
    return verify_pin(root, read_pointer(root)["active"], trusted)


def rollback(root, trusted):
    pointer = read_pointer(root)
    previous = pointer["previous"]
    if previous is None:
        raise ValueError("no previous verified version")
    verify_pin(root, previous, trusted)
    write_pointer(root, previous, pointer["active"])


def legacy_inventory(path):
    catalog_path = ROOT / "distribution/components/component-catalog-v2.json"
    require_pinned_file(catalog_path, LEGACY_CATALOG_SHA256)
    catalog = parse_json(catalog_path.read_bytes())
    record = next(c for c in catalog["payload"]["components"] if c["id"] == "media-tools")
    if record["packageSha256"] != LEGACY_PACKAGE_SHA256 or record["packageBytes"] != LEGACY_PACKAGE_BYTES:
        raise ValueError("legacy catalog pin changed")
    manifest = {
        "schemaVersion": 1, "id": record["id"], "version": record["version"],
        "capabilities": record["capabilities"], "dependencies": [], "files": record["files"],
    }
    with open_pinned_zip(path, LEGACY_PACKAGE_SHA256, LEGACY_PACKAGE_BYTES) as archive:
        members, files = check_package(archive, manifest)
        for name, pin in files.items():
            with archive.open(members[name]) as stream:
                if stream_digest(stream, pin["size"]) != pin["sha256"]:
                    raise ValueError(f"legacy runtime pin mismatch: {name}")
    return record, manifest


def folder_inventory(path):
    with open_pinned_zip(path, FOLDER_SHA256, FOLDER_BYTES) as archive:
        members = archive_members(archive, allow_directories=True)
        if set(name for name in members if not name.startswith("_internal/")) != {"yt-dlp.exe"}:
            raise ValueError("official archive has an unexpected layout")
        records = inventory(archive, members)
    if len(records) != FOLDER_FILES or sum(f["size"] for f in records) != FOLDER_INSTALLED_BYTES:
        raise ValueError("official folder inventory differs from the pinned release")
    if not next(f for f in records if f["name"] == "yt-dlp.exe")["size"]:
        raise ValueError("empty entry point")
    return records


def zip_entry(name):
    entry = ZipInfo(name, date_time=(2020, 1, 1, 0, 0, 0))
    entry.compress_type = ZIP_DEFLATED
    entry.create_system = 3
    entry.external_attr = (stat.S_IFREG | 0o644) << 16
    return entry


def build_candidate(folder_path, legacy_path, output):
    old_record, old_manifest = legacy_inventory(legacy_path)
    folder_records = folder_inventory(folder_path)
    files = [
        {**record, "name": f"yt-dlp/{record['name']}", "artifact": "yt-dlp" if record["name"] == "yt-dlp.exe" else "yt-dlp-support", "version": UPSTREAM_VERSION}
        for record in folder_records
    ] + [record.copy() for record in old_manifest["files"] if record["artifact"] != "yt-dlp"]
    files.sort(key=lambda record: record["name"])
    manifest = {
        "schemaVersion": 2, "id": "media-tools", "version": CANDIDATE_VERSION,
        "layout": "yt-dlp-onedir", "candidateOnly": True, "distributionApproval": "PENDING_FOLDER_REVIEW",
        "capabilities": old_manifest["capabilities"], "dependencies": [],
        "entryPoints": {"yt-dlp": "yt-dlp/yt-dlp.exe", "ffmpeg": "ffmpeg.exe", "ffprobe": "ffprobe.exe", "deno": "deno.exe"},
        "files": files,
        "provenance": {
            "legacyCatalogSha256": LEGACY_CATALOG_SHA256, "legacyPackageSha256": LEGACY_PACKAGE_SHA256,
            "upstreamFolder": {"url": FOLDER_URL, "sha256": FOLDER_SHA256, "bytes": FOLDER_BYTES, "sourceCommit": UPSTREAM_SOURCE_COMMIT},
            # References are evidence only. The previously approved yt-dlp
            # source/distributor notice explicitly identifies the onefile EXE.
            "previousCorrespondingSources": old_record["correspondingSources"],
            "previousLicenseNotices": old_record["licenseNotices"],
        },
    }
    expected_files(manifest)
    assert_directory(output)
    package = output / CANDIDATE_NAME
    # The candidate artifact is created exclusively in a new output folder.
    # It is never copied into CDM's runtime/component directory.
    with (open_pinned_zip(folder_path, FOLDER_SHA256, FOLDER_BYTES) as folder,
          open_pinned_zip(legacy_path, LEGACY_PACKAGE_SHA256, LEGACY_PACKAGE_BYTES) as legacy):
        members_folder = archive_members(folder, allow_directories=True)
        members_legacy, _ = check_package(legacy, old_manifest)
        with package.open("xb") as stream:
            try:
                with ZipFile(stream, "w", compression=ZIP_DEFLATED, compresslevel=6) as archive:
                    archive.writestr(zip_entry(MANIFEST_NAME), canonical_json(manifest))
                    for pin in files:
                        name = pin["name"]
                        source, info = (folder, members_folder[name.removeprefix("yt-dlp/")]) if name.startswith("yt-dlp/") else (legacy, members_legacy[name])
                        with source.open(info) as file, archive.open(zip_entry(name), "w") as out:
                            if stream_digest(file, pin["size"], out) != pin["sha256"]:
                                raise ValueError("source changed during candidate assembly")
                stream.flush()
                os.fsync(stream.fileno())
            except BaseException:
                stream.close()
                package.unlink(missing_ok=True)
                raise
    digest = sha256_file(package)
    (output / "candidate.manifest.json").write_bytes(canonical_json(manifest) + b"\n")
    (output / "candidate.files.sha256").write_text("".join(f"{pin['sha256']}  {pin['name']}\n" for pin in files), encoding="ascii")
    return package, digest, manifest, old_manifest


def measure_verification(path, manifest):
    times = []
    for _ in range(5):
        start = time.perf_counter()
        verify_tree(path, manifest)
        times.append((time.perf_counter() - start) * 1000)
    return {"medianMs": round(statistics.median(times), 2), "samplesMs": [round(t, 2) for t in times]}


def prove_switch(legacy_path, old_manifest, package, digest, manifest):
    trusted = {LEGACY_PACKAGE_SHA256: old_manifest, digest: manifest}
    with tempfile.TemporaryDirectory(prefix="cdm-folder-qa-") as temporary:
        # There is NO CLI option to select a real component/profile directory.
        root = Path(temporary)
        old = stage_package(root, legacy_path, old_manifest, LEGACY_PACKAGE_SHA256)
        activate(root, old, trusted)
        old_dir = resolve_active(root, trusted)
        new = stage_package(root, package, manifest, digest)
        def interrupt():
            raise RuntimeError("injected interruption before pointer switch")
        try:
            activate(root, new, trusted, before_commit=interrupt)
        except RuntimeError:
            pass
        else:
            raise AssertionError("interrupted activation unexpectedly succeeded")
        if resolve_active(root, trusted) != old_dir:
            raise ValueError("old version was not recovered")
        activate(root, new, trusted)
        new_dir = resolve_active(root, trusted)
        if new_dir == old_dir:
            raise ValueError("folder activation did not switch versions")
        if not all(sha256_file(old_dir / name) == sha256_file(new_dir / name) for name in ("ffmpeg.exe", "ffprobe.exe", "deno.exe")):
            raise ValueError("a non-yt-dlp runtime changed")
        legacy_verification = measure_verification(old_dir, old_manifest)
        folder_verification = measure_verification(new_dir, manifest)
        if not (new_dir / "yt-dlp/yt-dlp.exe").is_file() or not (new_dir / "yt-dlp/_internal/python310.dll").is_file():
            raise ValueError("folder layout missing after activation")
        # Corrupt a disposable copy, not the package or official ZIP.
        bad = new_dir / "yt-dlp/_internal/python310.dll"
        with bad.open("r+b") as file:
            first = file.read(1)
            file.seek(0)
            file.write(bytes([first[0] ^ 1]))
        try:
            resolve_active(root, trusted)
        except ValueError:
            pass
        else:
            raise AssertionError("mutated support DLL accepted")
        rollback(root, trusted)
        if resolve_active(root, trusted) != old_dir:
            raise ValueError("old version was not recovered")
        if not new_dir.is_dir() or not bad.is_file():
            raise ValueError("rollback unexpectedly removed a version")
        return {
            "legacyInstalledAndVerified": True, "failedActivationKeptLegacy": True,
            "folderInstalledAndVerified": True, "nonYtdlpBytesIdentical": True,
            "alteredSupportDllRejected": True, "rollbackVerifiedLegacy": True,
            "bothVersionDirectoriesRetainedUntilProofCleanup": True,
            "legacyVerification": legacy_verification, "folderVerification": folder_verification,
            "windowsExecutableLaunched": False, "productionCatalogSigned": False,
        }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--official-zip", type=Path, required=True)
    parser.add_argument("--legacy-package", type=Path, required=True)
    parser.add_argument("--output-directory", type=Path, required=True, help="new QA output directory, not a CDM component/profile path")
    args = parser.parse_args()
    output = args.output_directory
    output.mkdir(parents=True, exist_ok=False)
    package, digest, manifest, legacy = build_candidate(args.official_zip, args.legacy_package, output)
    proof = prove_switch(args.legacy_package, legacy, package, digest, manifest)
    report = {
        "candidateOnly": True, "distributionApproval": "PENDING_FOLDER_REVIEW", "package": package.name,
        "packageSha256": digest, "packageBytes": package.stat().st_size,
        "manifestSha256": hashlib.sha256(canonical_json(manifest)).hexdigest(),
        "files": len(manifest["files"]), "installedBytes": sum(file["size"] for file in manifest["files"]),
        "legacyPackageBytes": LEGACY_PACKAGE_BYTES, "legacyInstalledBytes": sum(file["size"] for file in legacy["files"]),
        "officialFolderBytes": FOLDER_BYTES, "officialFolderInstalledBytes": FOLDER_INSTALLED_BYTES,
        "officialFolderFiles": FOLDER_FILES, "officialFolderSha256": FOLDER_SHA256,
        "proof": proof,
    }
    (output / "candidate.proof.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
