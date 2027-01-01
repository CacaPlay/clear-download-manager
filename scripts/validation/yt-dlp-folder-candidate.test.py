"""Offline tests for the explicitly unsigned MediaTools folder QA proof."""
import hashlib
import importlib.util
import json
from pathlib import Path
import stat
import tempfile
import unittest
import warnings
import zipfile

SPEC = importlib.util.spec_from_file_location(
    "folder_candidate", Path(__file__).resolve().parents[1] / "prepare-ytdlp-folder-candidate.py"
)
C = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(C)


def fixture_package(path, version, files):
    manifest = {
        "schemaVersion": 2,
        "id": "media-tools",
        "version": version,
        "files": [
            {"name": name, "sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}
            for name, data in sorted(files.items())
        ],
    }
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("component.json", C.canonical_json(manifest))
        for name, data in files.items():
            archive.writestr(name, data)
    return manifest, C.sha256_file(path)


class FolderCandidateTests(unittest.TestCase):
    def test_reject_windows_unsafe_paths_and_aliases(self):
        for name in ("../escape", "/absolute", "C:/escape", "x\\y", "x:stream", "a/../b",
                     "a//b", "a/./b", "a/CON.dll", "_internal/NUL", "a/trail.", "a/trail ",
                     "a/" + "x" * 241, "a/é.dll"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                C.safe_name(name)

    def test_reject_duplicate_case_collision_prefix_collision_and_symlink(self):
        examples = [
            [("one.dll", b"a"), ("ONE.dll", b"b")],
            [("same.dll", b"a"), ("same.dll", b"b")],
            [("folder", b"a"), ("folder/child", b"b")],
            [("Dir/a", b"a"), ("dir/b", b"b")],
        ]
        with tempfile.TemporaryDirectory() as tmp:
            for index, entries in enumerate(examples):
                path = Path(tmp, f"{index}.zip")
                with warnings.catch_warnings(), zipfile.ZipFile(path, "w") as archive:
                    warnings.simplefilter("ignore")
                    for name, data in entries:
                        archive.writestr(name, data)
                with zipfile.ZipFile(path) as archive, self.assertRaises(ValueError):
                    C.archive_members(archive)
            path = Path(tmp, "link.zip")
            with zipfile.ZipFile(path, "w") as archive:
                link = zipfile.ZipInfo("link.dll")
                link.create_system = 3
                link.external_attr = (stat.S_IFLNK | 0o777) << 16
                archive.writestr(link, "../outside")
            with zipfile.ZipFile(path) as archive, self.assertRaises(ValueError):
                C.archive_members(archive)

    def test_empty_support_file_is_verified_not_discarded(self):
        with tempfile.TemporaryDirectory() as tmp:
            package = Path(tmp, "folder.zip")
            manifest, digest = fixture_package(package, "1.0.2-qa.1", {
                "yt-dlp/yt-dlp.exe": b"executable",
                "yt-dlp/_internal/py.typed": b"",
                "yt-dlp/_internal/python310.dll": b"library",
            })
            root = Path(tmp, "store")
            root.mkdir()
            pin = C.stage_package(root, package, manifest, digest)
            known = {digest: manifest}
            C.activate(root, pin, known)
            active = C.resolve_active(root, known)
            self.assertTrue((active / "yt-dlp/_internal/py.typed").is_file())
            self.assertEqual((active / "yt-dlp/_internal/py.typed").stat().st_size, 0)

    def test_digest_mismatch_rejected_before_extraction(self):
        with tempfile.TemporaryDirectory() as tmp:
            package = Path(tmp, "folder.zip")
            manifest, digest = fixture_package(package, "1.0.2-qa.1", {"yt-dlp/yt-dlp.exe": b"a"})
            root = Path(tmp, "store")
            root.mkdir()
            with package.open("ab") as file:
                file.write(b"changed")
            with self.assertRaises(ValueError):
                C.stage_package(root, package, manifest, digest)
            self.assertFalse((root / "active.json").exists())

    def test_untrusted_self_declared_manifest_does_not_authorize_added_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            package = Path(tmp, "folder.zip")
            manifest, digest = fixture_package(package, "1.0.2-qa.1", {"yt-dlp/yt-dlp.exe": b"a"})
            trusted = json.loads(json.dumps(manifest))
            trusted["files"] = []
            root = Path(tmp, "store")
            root.mkdir()
            with self.assertRaises(ValueError):
                C.stage_package(root, package, trusted, digest)

    def test_atomic_switch_failure_and_verified_rollback(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp, "store")
            root.mkdir()
            old_files = {"yt-dlp.exe": b"old", "ffmpeg.exe": b"unchanged"}
            new_files = {"yt-dlp/yt-dlp.exe": b"new", "yt-dlp/_internal/python.dll": b"dll",
                         "ffmpeg.exe": b"unchanged"}
            old, old_hash = fixture_package(Path(tmp, "old.zip"), "1.0.1", old_files)
            new, new_hash = fixture_package(Path(tmp, "new.zip"), "1.0.2-qa.1", new_files)
            known = {old_hash: old, new_hash: new}
            old_pin = C.stage_package(root, Path(tmp, "old.zip"), old, old_hash)
            C.activate(root, old_pin, known)
            old_dir = C.resolve_active(root, known)
            new_pin = C.stage_package(root, Path(tmp, "new.zip"), new, new_hash)
            def interrupted():
                raise RuntimeError("injected before atomic pointer switch")
            with self.assertRaises(RuntimeError):
                C.activate(root, new_pin, known, before_commit=interrupted)
            self.assertEqual(C.resolve_active(root, known), old_dir)
            C.activate(root, new_pin, known)
            new_dir = C.resolve_active(root, known)
            self.assertNotEqual(new_dir, old_dir)
            self.assertEqual((old_dir / "yt-dlp.exe").read_bytes(), b"old")
            (new_dir / "yt-dlp/_internal/python.dll").write_bytes(b"bad")
            with self.assertRaises(ValueError):
                C.resolve_active(root, known)
            C.rollback(root, known)
            self.assertEqual(C.resolve_active(root, known), old_dir)
            self.assertEqual((new_dir / "yt-dlp/_internal/python.dll").read_bytes(), b"bad")

    def test_extra_file_and_reparse_point_fail_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            package = Path(tmp, "folder.zip")
            manifest, digest = fixture_package(package, "1.0.2-qa.1", {"yt-dlp/yt-dlp.exe": b"a"})
            root = Path(tmp, "store")
            root.mkdir()
            pin = C.stage_package(root, package, manifest, digest)
            known = {digest: manifest}
            C.activate(root, pin, known)
            active = C.resolve_active(root, known)
            extra = active / "yt-dlp/_internal-extra.dll"
            extra.write_bytes(b"unlisted")
            with self.assertRaises(ValueError):
                C.resolve_active(root, known)
            extra.unlink()
            executable = active / "yt-dlp/yt-dlp.exe"
            executable.unlink()
            try:
                executable.symlink_to(package)
            except OSError:
                self.skipTest("platform cannot create a symlink")
            with self.assertRaises(ValueError):
                C.resolve_active(root, known)

    def test_existing_version_never_replaced(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp, "store")
            root.mkdir()
            package = Path(tmp, "folder.zip")
            manifest, digest = fixture_package(package, "1.0.2-qa.1", {"yt-dlp/yt-dlp.exe": b"a"})
            pin = C.stage_package(root, package, manifest, digest)
            with self.assertRaises(ValueError):
                C.stage_package(root, package, manifest, digest)
            C.activate(root, pin, {digest: manifest})
            self.assertEqual((C.resolve_active(root, {digest: manifest}) / "yt-dlp/yt-dlp.exe").read_bytes(), b"a")

    def test_wrong_file_hash_rejected_even_if_package_hash_and_manifest_agree(self):
        with tempfile.TemporaryDirectory() as tmp:
            package = Path(tmp, "folder.zip")
            manifest = {"schemaVersion": 2, "id": "media-tools", "version": "1.0.2-qa.1",
                        "files": [{"name": "yt-dlp/yt-dlp.exe", "size": 4,
                                   "sha256": hashlib.sha256(b"good").hexdigest()}]}
            with zipfile.ZipFile(package, "w") as archive:
                archive.writestr("component.json", C.canonical_json(manifest))
                archive.writestr("yt-dlp/yt-dlp.exe", b"evil")
            root = Path(tmp, "store")
            root.mkdir()
            with self.assertRaises(ValueError):
                C.stage_package(root, package, manifest, C.sha256_file(package))
            self.assertFalse((root / "active.json").exists())
            self.assertFalse(any((root / "versions").iterdir()))

    def test_pointer_cannot_reference_untrusted_version(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp, "store")
            root.mkdir()
            package = Path(tmp, "folder.zip")
            manifest, digest = fixture_package(package, "1.0.2-qa.1", {"yt-dlp/yt-dlp.exe": b"a"})
            pin = C.stage_package(root, package, manifest, digest)
            C.activate(root, pin, {digest: manifest})
            with self.assertRaises(ValueError):
                C.resolve_active(root, {})
            pointer = json.loads((root / "active.json").read_text())
            pointer["active"]["directory"] = "../../outside"
            (root / "active.json").write_text(json.dumps(pointer))
            with self.assertRaises(ValueError):
                C.resolve_active(root, {digest: manifest})


if __name__ == "__main__":
    unittest.main()
