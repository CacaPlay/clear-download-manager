#!/usr/bin/env python3
"""Prepare unsigned native v3 fixtures from two exact, pinned software archives.

The test runner alone may sign the fixtures with a test-only key. Nothing here
approves distribution, alters the shipping app, or writes a real user profile.
"""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path

SCRIPT = Path(__file__).resolve()
SPEC = importlib.util.spec_from_file_location("v3", SCRIPT.parents[1] / "prepare-ytdlp-folder-v3-qa.py")
v3 = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(v3)
candidate = v3.candidate


def prepare(official_zip: Path, legacy: Path, output: Path):
    output.mkdir(parents=True, exist_ok=False)
    stage = output / "candidate"
    stage.mkdir()
    # Both original software inputs are hash/size pinned.
    package, package_sha, manifest, _ = candidate.build_candidate(official_zip, legacy, stage)
    manifest_sha = hashlib.sha256(candidate.canonical_json(manifest)).hexdigest()
    if manifest_sha != v3.PINNED_MANIFEST:
        raise ValueError("rebuilt inventory differs from the previously proven manifest")
    if len(manifest["files"]) != 143 or sum(pin["size"] for pin in manifest["files"]) != 191_694_875:
        raise ValueError("rebuilt inventory count/size differs")
    # zlib builds may vary. The digest is computed from a package rebuilt
    # locally from both immutable original inputs and the exact pinned manifest.
    v3.repack(package, manifest, package_sha, package.stat().st_size, output / "generation-1")
    # Same exact software files, different disposable component version.
    v3.repack(package, manifest, package_sha, package.stat().st_size, output / "generation-2",
              native_version="1.0.2-folder-qa.2")
    report = {"candidateOnly": True, "distributionApproval": "PENDING_FOLDER_REVIEW",
              "originalZipSha256": candidate.FOLDER_SHA256, "legacyPackageSha256": candidate.LEGACY_PACKAGE_SHA256,
              "rebuiltCandidateSha256": package_sha, "rebuiltCandidateBytes": package.stat().st_size,
              "manifestSha256": manifest_sha, "files": 143, "installedBytes": 191_694_875,
              "compressedCandidateMatchesOriginalProof": package_sha == v3.PINNED_SHA256}
    (output / "prepare-report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--official-zip", type=Path, required=True)
    parser.add_argument("--legacy-package", type=Path, required=True)
    parser.add_argument("--output-directory", type=Path, required=True)
    args = parser.parse_args()
    prepare(args.official_zip, args.legacy_package, args.output_directory)
