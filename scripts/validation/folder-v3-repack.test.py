import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from zipfile import ZipFile

SCRIPT = Path(__file__).resolve().parents[1] / "prepare-ytdlp-folder-v3-qa.py"
SPEC = importlib.util.spec_from_file_location("v3", SCRIPT)
v3 = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(v3)


class Repack(unittest.TestCase):
    def test_repack_preserves_every_pin_and_never_approves(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            files = {"yt-dlp/yt-dlp.exe": b"synthetic", "yt-dlp/_internal/empty": b"",
                     "ffmpeg.exe": b"ffmpeg", "ffprobe.exe": b"ffprobe", "deno.exe": b"deno"}
            manifest = {"schemaVersion": 2, "id": "media-tools", "version": "1.0.2-folder-qa.1",
                        "candidateOnly": True, "distributionApproval": "PENDING_FOLDER_REVIEW",
                        "files": [{"name": name, "size": len(body), "sha256": hashlib.sha256(body).hexdigest(),
                                   "version": "2026.08.19", "artifact": "test"} for name, body in files.items()]}
            source = root / "source.zip"
            with ZipFile(source, "w") as archive:
                archive.writestr(v3.candidate.zip_entry("component.json"), v3.candidate.canonical_json(manifest))
                for name, body in files.items():
                    archive.writestr(v3.candidate.zip_entry(name), body)
            package = v3.repack(source, manifest, v3.candidate.sha256_file(source), source.stat().st_size, root / "out")
            proof = json.loads((root / "out/catalog-v3.UNSIGNED-PENDING.json").read_text())
            self.assertEqual(proof["signature"], "")
            self.assertEqual(proof["payload"]["folderDistributionApproval"], "PENDING_FOLDER_REVIEW")
            self.assertEqual(proof["payload"]["packageSha256"], v3.candidate.sha256_file(package))
            with ZipFile(package) as archive:
                actual = json.loads(archive.read("component.json"))
                self.assertEqual(actual, proof["payload"]["manifest"])
                self.assertEqual(set(archive.namelist()), set(files) | {"component.json"})
                for name, body in files.items():
                    self.assertEqual(archive.read(name), body)
            second = v3.repack(source, manifest, v3.candidate.sha256_file(source), source.stat().st_size,
                               root / "second", native_version="1.0.2-folder-qa.2")
            with ZipFile(second) as archive:
                second_manifest = json.loads(archive.read("component.json"))
                self.assertEqual(second_manifest["version"], "1.0.2-folder-qa.2")
                self.assertEqual(second_manifest["files"], proof["payload"]["manifest"]["files"])
            with self.assertRaises(ValueError):
                v3.repack(source, manifest, v3.candidate.sha256_file(source), source.stat().st_size,
                          root / "other", native_version="1.0.3")
            with self.assertRaises(ValueError):
                v3.repack(source, manifest, "0" * 64, source.stat().st_size, root / "bad")


if __name__ == "__main__":
    unittest.main()
