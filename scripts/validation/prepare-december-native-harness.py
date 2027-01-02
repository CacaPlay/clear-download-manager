#!/usr/bin/env python3
"""Dedicated Windows native QA preparation; no production signing or activation."""
import argparse
import importlib.util
import os
from pathlib import Path
import tempfile

SCRIPT = Path(__file__).resolve()


def load_module(name, filename):
    spec = importlib.util.spec_from_file_location(name, SCRIPT.with_name(filename))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inputs", required=True, type=Path)
    parser.add_argument("--gpg", required=True, type=Path)
    args = parser.parse_args()
    if os.name != "nt":
        parser.error("dedicated Windows harness preparation only")
    root = args.inputs.resolve(strict=True)
    if root.name != "december-native-inputs":
        parser.error("dedicated fresh input directory required")
    smoke = load_module("runtime_smoke", "runtime-refresh-windows-qa.py")
    builder = load_module("december_builder", "prepare-runtime-refresh-v3-qa.py")
    smoke.C.assert_directory(root)
    args.publisher_key = root / "public.key"
    args.checksum_manifest = root / "SHA2-256SUMS"
    args.checksum_signature = root / "SHA2-256SUMS.sig"
    # Exact successful Windows verification path; independent key history and
    # source-review status remain separate evidence.
    with tempfile.TemporaryDirectory(prefix="cdm-december-publisher-") as tmp:
        smoke.verify_publisher_signature(args, smoke.evidence(), Path(tmp) / "verification")
    print("DECEMBER_PINNED_PUBLISHER_SIGNATURE_VERIFIED")
    builder.prepare(root / "yt-dlp_win.zip", root / "media-tools-1.0.1.cdmcomponent",
                    root / "candidate")


if __name__ == "__main__":
    main()
