#!/usr/bin/env python3
"""Isolated Windows QA of the exact upstream 2026.12.12 runtimes; no install/signing.

Inputs are prepared by the caller from official upstream releases. The helper
has no network downloader and cannot change any app/catalog/profile.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import http.server
import importlib.util
import json
import os
import re
from pathlib import Path
import statistics
import subprocess
import tempfile
import threading
import time

SCRIPT = Path(__file__).resolve()
ROOT = SCRIPT.parents[2]
SPEC = importlib.util.spec_from_file_location("folder_candidate", ROOT / "scripts/prepare-ytdlp-folder-candidate.py")
C = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(C)
EVIDENCE = ROOT / "docs/audits/media-folder-candidate/runtime-refresh-evidence-20270102.json"
EVIDENCE_SHA256 = "3caf5ff5f1826d8282162c1b2661c519c73111c5819083134e8bacb41d78011c"
VERSION = "2026.12.12"
COMMIT = "86991dfea6bcfd83eb25c29579026f60460aed13"
PUBLISHER_FINGERPRINT = "AC0CBBE6848D6A873464AF4E57CF65933B5A7581"
PUBLISHER_KEY_SHA256 = "45d6b415928b5f3e228b461fa9e6d7eb56a824931c785ece00279a06c7a6d6e5"
FIXTURE_SHA256 = "0c27ef53761251d72128253288cb6ab3e47519edb9b07897d7e474d849f478fd"


def evidence():
    C.require_pinned_file(EVIDENCE, EVIDENCE_SHA256)
    data = C.parse_json(EVIDENCE.read_bytes())
    if data["status"] != "RESEARCH_ONLY_NOT_APPROVED_NOT_A_CATALOG":
        raise ValueError("unexpected evidence status")
    stable = data["stable"]
    if stable["version"] != VERSION or stable["sourceCommit"] != COMMIT:
        raise ValueError("unexpected runtime identity")
    pins = {record["path"]: record for record in stable["onedir"]["files"]}
    if len(pins) != 143 or sum(pin["bytes"] for pin in pins.values()) != 41_490_940:
        raise ValueError("unexpected pinned folder inventory")
    if data["publisherKey"]["fingerprint"] != PUBLISHER_FINGERPRINT or data["publisherKey"]["sha256"] != PUBLISHER_KEY_SHA256:
        raise ValueError("unexpected publisher key pin")
    return stable


def check_signed_sums(raw, stable):
    records = {}
    for line in raw.decode("ascii").splitlines():
        match = re.fullmatch(r"([0-9a-f]{64}) [ *](.+)", line)
        if not match or match[2] in records:
            raise ValueError("ambiguous publisher checksum manifest")
        records[match[2]] = match[1]
    for layout in ("standalone", "onedir"):
        pin = stable[layout]
        if records.get(pin["name"]) != pin["sha256"]:
            raise ValueError("signed checksum differs from pinned artifact")


def verify_publisher_signature(args, stable, directory):
    """Verify exact signed checksums before executing either runtime; no keyserver."""
    directory.mkdir()
    gpg_home = directory / "gpg-home"
    gpg_home.mkdir()
    key = directory / "public.key"
    sums = directory / "SHA2-256SUMS"
    signature = directory / "SHA2-256SUMS.sig"
    for source, target, pin in (
        (args.publisher_key, key, {"bytes": C.assert_regular(args.publisher_key).st_size,
                                   "sha256": PUBLISHER_KEY_SHA256}),
        (args.checksum_manifest, sums, stable["checksumManifest"]),
        (args.checksum_signature, signature, stable["checksumSignature"]),
    ):
        with C.regular_input(source) as stream:
            copy_file(stream, target, pin)
    gpg = args.gpg.resolve(strict=True)
    C.assert_regular(gpg)
    env = process_environment(directory)
    # Do not import a key or start a private GPG agent. Convert the exact
    # pinned public key into one dedicated keyring and verify without import.
    # Git for Windows may ship an MSYS GPG, which does not accept native
    # drive-letter paths in file operands. The subprocess cwd is the fresh QA
    # directory; use relative names and store the keyring inside its homedir.
    command = [gpg, "--no-options", "--batch", "--no-tty", "--homedir", gpg_home.name,
               "--no-auto-key-retrieve", "--status-fd", "1"]
    listing, _ = run(directory, command + ["--with-colons", "--show-keys", key.name], 30, env,
                     diagnostic="show public key")
    primary = []
    next_primary = False
    for line in listing.decode("utf-8", errors="replace").splitlines():
        fields = line.split(":")
        if fields[0] == "pub":
            next_primary = True
        elif fields[0] == "fpr" and next_primary:
            primary.append(fields[9])
            next_primary = False
    if primary != [PUBLISHER_FINGERPRINT]:
        raise ValueError("unexpected publisher fingerprint")
    keyring = gpg_home / "publisher-keyring.gpg"
    run(directory, command + ["--yes", "--output", keyring.relative_to(directory).as_posix(), "--dearmor", key.name], 30, env,
        diagnostic="dearmor public key")
    size = C.assert_regular(keyring).st_size
    if not 0 < size <= 128_000:
        raise ValueError("unexpected publisher keyring size")
    gpgv = gpg.with_name("gpgv.exe")
    if gpgv.is_file():
        C.assert_regular(gpgv)
        verify = [gpgv, "--homedir", gpg_home.name, "--keyring", keyring.name, "--status-fd", "1", signature.name, sums.name]
    else:
        verify = command + ["--no-default-keyring", "--keyring", keyring.name, "--verify", signature.name, sums.name]
    status, _ = run(directory, verify, 30, env, diagnostic="detached signature")
    require_valid_signature(status)
    check_signed_sums(sums.read_bytes(), stable)


def require_valid_signature(status):
    valid = [line.split() for line in status.decode("utf-8", errors="replace").splitlines()
             if line.startswith("[GNUPG:] VALIDSIG ")]
    if len(valid) != 1 or len(valid[0]) < 3 or PUBLISHER_FINGERPRINT not in (valid[0][2], valid[0][-1]):
        raise ValueError("missing expected valid publisher signature")


def copy_file(stream, target, pin):
    target.parent.mkdir(parents=True, exist_ok=True)
    with target.open("xb") as output:
        if C.stream_digest(stream, pin["bytes"], output) != pin["sha256"]:
            raise ValueError("member digest mismatch")


def prepare_inputs(standalone, official_zip, legacy, directory, stable):
    """Extract exact inputs in a caller-created fresh private temp directory."""
    result = {}
    for layout in ("standalone", "onedir"):
        path = directory / layout
        path.mkdir()
        result[layout] = path
    pin = stable["standalone"]
    with C.regular_input(standalone) as file:
        copy_file(file, result["standalone"] / "yt-dlp.exe", pin)
    zip_pin = stable["onedir"]
    pins = {record["path"]: record for record in zip_pin["files"]}
    with C.open_pinned_zip(official_zip, zip_pin["sha256"], zip_pin["bytes"]) as archive:
        members = C.archive_members(archive, allow_directories=True)
        if set(members) != set(pins):
            raise ValueError("unexpected upstream folder members")
        for name, pin in pins.items():
            if members[name].file_size != pin["bytes"]:
                raise ValueError("unexpected upstream folder member size")
            with archive.open(members[name]) as file:
                copy_file(file, result["onedir"] / name, pin)
    # Reuse only the prior exact verified supporting binaries, not its yt-dlp.
    _, old_manifest = C.legacy_inventory(legacy)
    supporting = {pin["name"]: pin for pin in old_manifest["files"] if pin["artifact"] != "yt-dlp"}
    if set(supporting) != {"ffmpeg.exe", "ffprobe.exe", "deno.exe"}:
        raise ValueError("unexpected old supporting inventory")
    with C.open_pinned_zip(legacy, C.LEGACY_PACKAGE_SHA256, C.LEGACY_PACKAGE_BYTES) as archive:
        members, _ = C.check_package(archive, old_manifest)
        for name, pin in supporting.items():
            for path in result.values():
                with archive.open(members[name]) as file:
                    copy_file(file, path / name, {"bytes": pin["size"], "sha256": pin["sha256"]})
    return result


def local_fixture():
    # Existing repository-created, small synthetic video. Never access external media.
    raw = (ROOT / "scripts/validation/fixtures/exact-media-v.mp4.b64").read_bytes()
    media = base64.b64decode(b"".join(raw.split()), validate=True)
    if not media or len(media) > 2_000_000 or hashlib.sha256(media).hexdigest() != FIXTURE_SHA256:
        raise ValueError("unexpected local fixture size")
    return media


def fixture_server(media):
    class Handler(http.server.BaseHTTPRequestHandler):
        def deliver(self, content):
            if self.path != "/synthetic.mp4":
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", "video/mp4")
            self.send_header("Content-Length", str(len(media)))
            self.end_headers()
            if content:
                self.wfile.write(media)

        def do_GET(self):
            self.deliver(True)

        def do_HEAD(self):
            self.deliver(False)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    return server, f"http://127.0.0.1:{server.server_port}/synthetic.mp4"


def process_environment(directory):
    system_root = os.environ["SystemRoot"]
    profile = directory / "qa-profile"
    profile.mkdir()
    for name in ("tmp", "roaming", "local", "home"):
        (profile / name).mkdir()
    return {
        "SystemRoot": system_root, "WINDIR": system_root, "PATH": str(Path(system_root) / "System32"),
        "TEMP": str(profile / "tmp"), "TMP": str(profile / "tmp"),
        "APPDATA": str(profile / "roaming"), "LOCALAPPDATA": str(profile / "local"),
        "HOME": str(profile / "home"), "USERPROFILE": str(profile / "home"),
    }


def run(directory, argv, timeout, env, *, diagnostic=None):
    start = time.perf_counter()
    p = subprocess.Popen([str(x) for x in argv], cwd=directory, env=env,
                         stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        stdout, stderr = p.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        # Taskkill is an absolute system executable and targets this QA process tree only.
        subprocess.run([str(Path(env["SystemRoot"]) / "System32" / "taskkill.exe"),
                        "/PID", str(p.pid), "/T", "/F"], env=env, cwd=directory,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10, check=False)
        p.kill()
        p.communicate(timeout=10)
        raise RuntimeError("QA process exceeded timeout") from None
    elapsed = time.perf_counter() - start
    if p.returncode or len(stdout) > 1_000_000 or len(stderr) > 1_000_000:
        # This helper only handles public software and an authored local fixture.
        # Keep diagnostics bounded and omit the private QA directory path.
        details = ""
        if diagnostic:
            log = stderr.decode("utf-8", errors="replace")[-1000:]
            details = f" [{diagnostic}]: {log.replace(str(directory), '<qa-temp>')}"
        raise RuntimeError(f"QA command failed (exit={p.returncode}){details}")
    return stdout, round(elapsed, 4)


def yt_args(path):
    return [path / "yt-dlp.exe", "--ignore-config", "--no-plugin-dirs", "--no-remote-components",
            "--no-cache-dir", "--proxy", "", "--socket-timeout", "5", "--retries", "0",
            "--no-playlist", "--ffmpeg-location", str(path),
            "--js-runtimes", f"deno:{path / 'deno.exe'}"]


def exercise(runtimes, media, url, repetitions):
    environments = {layout: process_environment(path) for layout, path in runtimes.items()}
    result = {layout: {"versionSeconds": [], "metadataSeconds": []} for layout in runtimes}
    # Alternate order to reduce warm-cache bias. This is not OS cold boot or public CDM A/B.
    for iteration in range(repetitions):
        for layout in (list(runtimes) if iteration % 2 == 0 else list(reversed(runtimes))):
            path, env = runtimes[layout], environments[layout]
            version, seconds = run(path, yt_args(path) + ["--version"], 30, env, diagnostic=f"{layout} version")
            if version.decode("utf-8").strip() != VERSION:
                raise ValueError("unexpected executed version")
            result[layout]["versionSeconds"].append(seconds)
            metadata, seconds = run(path, yt_args(path) + ["--skip-download", "--dump-single-json", url], 30, env, diagnostic=f"{layout} metadata")
            info = json.loads(metadata)
            if info.get("ext") != "mp4" or not info.get("formats") or not info.get("title"):
                raise ValueError("synthetic source metadata unsuccessful")
            result[layout]["metadataSeconds"].append(seconds)
    for layout, path in runtimes.items():
        env = environments[layout]
        deno, _ = run(path, [path / "deno.exe", "--version"], 30, env)
        ffmpeg, _ = run(path, [path / "ffmpeg.exe", "-version"], 30, env)
        if b"deno 2.9.8" not in deno or b"9.0.2" not in ffmpeg.splitlines()[0]:
            raise ValueError("unexpected supporting binary version")
        target = path / "synthetic-output.mp4"
        _, seconds = run(path, yt_args(path) + ["--no-part", "--output", str(target), url], 45, env, diagnostic=f"{layout} download")
        if C.sha256_file(target) != hashlib.sha256(media).hexdigest():
            raise ValueError("downloaded synthetic bytes differ")
        probe, _ = run(path, [path / "ffprobe.exe", "-v", "error", "-show_streams", "-of", "json", target], 30, env)
        if not any(x.get("codec_type") == "video" for x in json.loads(probe).get("streams", [])):
            raise ValueError("ffprobe did not validate downloaded video")
        result[layout].update({
            "versionMedianSeconds": statistics.median(result[layout]["versionSeconds"]),
            "metadataMedianSeconds": statistics.median(result[layout]["metadataSeconds"]),
            "syntheticDownloadSeconds": seconds,
            "syntheticDownloadByteVerified": True, "ffprobeVideoVerified": True,
            "supportingVersionsVerified": True,
        })
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--standalone", required=True, type=Path)
    parser.add_argument("--official-zip", required=True, type=Path)
    parser.add_argument("--legacy-package", required=True, type=Path)
    parser.add_argument("--publisher-key", required=True, type=Path)
    parser.add_argument("--checksum-manifest", required=True, type=Path)
    parser.add_argument("--checksum-signature", required=True, type=Path)
    parser.add_argument("--gpg", required=True, type=Path)
    parser.add_argument("--repetitions", type=int, choices=range(1, 11), default=5)
    args = parser.parse_args()
    if os.name != "nt":
        parser.error("Windows executable smoke only; use isolated Windows runner")
    stable = evidence()
    with tempfile.TemporaryDirectory(prefix="cdm-runtime-refresh-qa-") as tmp:
        verify_publisher_signature(args, stable, Path(tmp) / "publisher-verification")
        result = prepare_inputs(args.standalone, args.official_zip, args.legacy_package, Path(tmp), stable)
        media = local_fixture()
        server, url = fixture_server(media)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            measurements = exercise(result, media, url, args.repetitions)
        finally:
            server.shutdown()
            server.server_close()
            thread.join(10)
    # Only aggregate data printed; no user data/URLs/runtime artifacts are emitted.
    print(json.dumps({"qaOnly": True, "distributionApproved": False, "runtimeVersion": VERSION,
                      "standaloneSha256": stable["standalone"]["sha256"],
                      "onedirSha256": stable["onedir"]["sha256"],
                      "realNetworkOrCdmUiTest": False, "verifiedPinnedPublisherSignature": True,
                      "independentPublisherTrustVerified": False,
                      "repetitions": args.repetitions, "measurements": measurements}, indent=2))


if __name__ == "__main__":
    main()
