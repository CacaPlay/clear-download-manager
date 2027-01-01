#!/usr/bin/env python3
"""Convert the pinned unsigned folder candidate to the native v3 package schema.

This is QA tooling only. No keys, approved proof, network, profile installation,
or production catalog manipulation. Output cannot be accepted by Rust until
the independent folder distribution review and QA signing are complete.
"""
import argparse
import importlib.util
import os
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED

SCRIPT = Path(__file__).resolve()
SPEC = importlib.util.spec_from_file_location("candidate", SCRIPT.with_name("prepare-ytdlp-folder-candidate.py"))
candidate = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(candidate)
PINNED_SHA256 = "2c34180c7c321aecac32ca7a61e889bf582e7457b475bd01a55a17a02cddd445"
PINNED_BYTES = 87_242_302
PINNED_MANIFEST = "e6350611b2c9eb05803b64db89aaa1f8787e5a6486d43bb02571b4ccbed651fa"


def repack(source, expected, package_sha, package_bytes, out, *, native_version=None):
    if expected.get("candidateOnly") is not True or expected.get("distributionApproval") != "PENDING_FOLDER_REVIEW":
        raise ValueError("input is not the unsigned folder QA candidate")
    pins = candidate.expected_files(expected)
    if native_version is not None and native_version != "1.0.2-folder-qa.2":
        raise ValueError("only the second disposable QA generation is supported")
    manifest = {"schemaVersion": 2, "layout": "yt-dlp-onedir", "version": native_version or expected["version"],
                "files": [{key: pins[name][key] for key in ("name", "version", "size", "sha256")}
                          for name in sorted(pins)]}
    out.mkdir(parents=False, exist_ok=False)
    package = out / "media-tools-folder-v3.unsigned.cdmcomponent"
    with candidate.open_pinned_zip(source, package_sha, package_bytes) as zipped:
        entries, _ = candidate.check_package(zipped, expected)
        with package.open("xb") as stream:
            with ZipFile(stream, "w", compression=ZIP_DEFLATED, compresslevel=6) as target:
                target.writestr(candidate.zip_entry(candidate.MANIFEST_NAME), candidate.canonical_json(manifest))
                for pin in manifest["files"]:
                    name = pin["name"]
                    with zipped.open(entries[name]) as file, target.open(candidate.zip_entry(name), "w") as dest:
                        if candidate.stream_digest(file, pin["size"], dest) != pin["sha256"]:
                            raise ValueError("candidate member hash mismatch")
            stream.flush()
            os.fsync(stream.fileno())
    payload = {"schemaVersion": 3, "catalogVersion": "3", "keyId": "", "sequence": 0, "issuedAt": 0,
               "expiresAt": 0, "minimumCdmVersion": "1.1.6", "platform": "windows-x64",
               "packageBytes": package.stat().st_size, "packageSha256": candidate.sha256_file(package),
               "folderDistributionApproval": "PENDING_FOLDER_REVIEW", "distributionReviewSha256": "",
               "manifest": manifest}
    (out / "catalog-v3.UNSIGNED-PENDING.json").write_bytes(candidate.canonical_json({"payload": payload, "signature": ""}) + b"\n")
    return package


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("new_output_directory", type=Path)
    args = parser.parse_args()
    manifest_path = SCRIPT.parent.parent / "docs/audits/media-folder-candidate/manifest.json"
    raw = manifest_path.read_bytes().rstrip(b"\n")
    import hashlib
    if hashlib.sha256(raw).hexdigest() != PINNED_MANIFEST:
        raise ValueError("pinned manifest mismatch")
    package = repack(args.candidate, candidate.parse_json(raw), PINNED_SHA256, PINNED_BYTES, args.new_output_directory)
    print(f"Unsigned QA package only: {package.name}")


if __name__ == "__main__":
    main()
