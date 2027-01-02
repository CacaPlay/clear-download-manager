#!/usr/bin/env python3
"""Offline tests for the unsigned December v3 fixture builder."""
import copy
import hashlib
import importlib.util
import io
from pathlib import Path
import unittest
from zipfile import ZIP_STORED, ZipFile

SCRIPT = Path(__file__).resolve()
SPEC = importlib.util.spec_from_file_location("builder", SCRIPT.with_name("prepare-runtime-refresh-v3-qa.py"))
B = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(B)


class DecemberV3BuilderTests(unittest.TestCase):
    def stable(self):
        return B.load_evidence()["files"]

    def support(self):
        return {n: {"version": v, "size": s, "sha256": h} for n, (v, s, h) in B.PINNED_SUPPORT.items()}

    def test_manifest_exact_december_pins_and_generations(self):
        expected = ("99fe3a467542a05d4df37e6c024ce615aedaa53111cbba7a49c7328670944a0f",
                    "99e8b5e4bf94267238ebc6926e3869c0192fd08ad87bdf7bc09d08f8cb69e6f5")
        for version, digest in zip(B.GENERATIONS, expected):
            manifest = B.make_manifest(version, self.stable(), self.support())
            self.assertEqual(len(manifest["files"]), 146)
            self.assertEqual(sum(p["size"] for p in manifest["files"]), 202_104_092)
            self.assertEqual(hashlib.sha256(B.C.canonical_json(manifest)).hexdigest(), digest)
        with self.assertRaisesRegex(ValueError, "not a disposable"):
            B.make_manifest("1.0.3", self.stable(), self.support())

    def test_changed_support_and_duplicate_path_rejected(self):
        support = self.support()
        support["ffmpeg.exe"]["sha256"] = "0" * 64
        with self.assertRaisesRegex(ValueError, "support identity"):
            B.make_manifest(B.GENERATIONS[0], self.stable(), support)
        upstream = copy.deepcopy(self.stable())
        upstream[1]["path"] = upstream[0]["path"].upper()
        with self.assertRaises(ValueError):
            B.make_manifest(B.GENERATIONS[0], upstream, self.support())

    def test_native_names_do_not_broaden_runtime_policy(self):
        self.assertEqual(B.native_name("yt-dlp/_internal/python314.dll"), "yt-dlp/_internal/python314.dll")
        for name in ("yt-dlp/_internal/COM0.dll", "yt-dlp/_internal/x+1.dll", "yt-dlp/_internal/.hidden",
                     "yt-dlp/_internal/../x", "unknown.exe"):
            with self.assertRaises(ValueError):
                B.native_name(name)

    def test_zip_entry_is_deterministic_and_stored(self):
        def make():
            with io.BytesIO() as out:
                with ZipFile(out, "w", compression=ZIP_STORED) as z:
                    z.writestr(B.zip_entry("x"), b"synthetic")
                return out.getvalue()
        self.assertEqual(make(), make())
        with ZipFile(io.BytesIO(make())) as z:
            self.assertEqual(z.getinfo("x").compress_type, ZIP_STORED)
            self.assertEqual(z.getinfo("x").date_time, (2020, 1, 1, 0, 0, 0))

    def test_verify_package_checks_manifest_and_each_byte(self):
        body = b"synthetic"
        manifest = {"schemaVersion": 2, "layout": "yt-dlp-onedir", "version": B.GENERATIONS[0],
                    "files": [{"name": "yt-dlp/yt-dlp.exe", "version": B.VERSION, "size": len(body),
                               "sha256": hashlib.sha256(body).hexdigest()}]}
        def make(data):
            out = io.BytesIO()
            with ZipFile(out, "w", compression=ZIP_STORED) as z:
                z.writestr(B.zip_entry("component.json"), B.C.canonical_json(manifest))
                z.writestr(B.zip_entry("yt-dlp/yt-dlp.exe"), data)
            return out
        with make(body) as out, ZipFile(out) as z:
            B.verify_package(z, manifest)
        with make(b"tampered!") as out, ZipFile(out) as z:
            with self.assertRaisesRegex(ValueError, "member digest"):
                B.verify_package(z, manifest)


if __name__ == "__main__":
    unittest.main()
