#!/usr/bin/env python3
"""Offline checks for the source-only runtime refresh QA helper (no executables)."""
import hashlib
import importlib.util
import io
from tempfile import TemporaryDirectory
from pathlib import Path
import unittest
from unittest.mock import MagicMock, patch

SCRIPT = Path(__file__).resolve()
SPEC = importlib.util.spec_from_file_location("refresh", SCRIPT.with_name("runtime-refresh-windows-qa.py"))
Q = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(Q)


class RuntimeRefreshWindowsQaTest(unittest.TestCase):
    def test_pinned_evidence(self):
        stable = Q.evidence()
        self.assertEqual(stable["version"], "2026.12.12")
        self.assertEqual(stable["onedir"]["fileCount"], 143)
        self.assertEqual(stable["standalone"]["sha256"],
                         "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6")

    def test_signed_sums_require_both_exact_artifacts_and_unique_names(self):
        stable = {
            "standalone": {"name": "yt-dlp.exe", "sha256": "a" * 64},
            "onedir": {"name": "yt-dlp_win.zip", "sha256": "b" * 64},
        }
        sums = (f'{"a" * 64}  yt-dlp.exe\n' + f'{"b" * 64} *yt-dlp_win.zip\n').encode()
        Q.check_signed_sums(sums, stable)
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            Q.check_signed_sums(sums + sums, stable)
        with self.assertRaisesRegex(ValueError, "differs"):
            Q.check_signed_sums(sums.replace(b"b" * 64, b"c" * 64), stable)

    def test_require_exact_signature_status(self):
        fingerprint = Q.PUBLISHER_FINGERPRINT
        good = f"[GNUPG:] VALIDSIG {fingerprint} 2026-12-12 123 0 4 0 1 8 00 {fingerprint}\n".encode()
        Q.require_valid_signature(good)
        for raw in (b"[GNUPG:] GOODSIG some-key", good + good,
                    good.replace(fingerprint.encode(), b"0" * 40)):
            with self.assertRaisesRegex(ValueError, "missing expected"):
                Q.require_valid_signature(raw)

    def test_publisher_gpg_operands_are_relative_to_private_cwd(self):
        # Git for Windows ships MSYS GPG: native drive-letter paths in its
        # file operands fail. Only the trusted executable path may be absolute.
        with TemporaryDirectory() as root:
            root = Path(root)
            directory = root / "qa temporary"
            args = MagicMock()
            gpg = root / "gpg.exe"
            gpg.touch()
            gpg.with_name("gpgv.exe").touch()
            args.gpg = gpg
            for attr in ("publisher_key", "checksum_manifest", "checksum_signature"):
                path = root / attr
                path.write_bytes(b"synthetic")
                setattr(args, attr, path)
            stable = {"checksumManifest": {}, "checksumSignature": {}}
            def fake_copy(stream, target, pin):
                target.write_bytes(b"synthetic")
            def fake_run(cwd, argv, timeout, env, *, diagnostic):
                self.assertEqual(cwd, directory)
                # Windows may represent Temp with an 8.3 alias while the helper
                # resolves the executable to its long path. Verify file identity.
                self.assertIn(argv[0], (gpg.resolve(strict=True), gpg.with_name("gpgv.exe").resolve(strict=True)))
                for operand in argv[1:]:
                    self.assertIsInstance(operand, str)
                    self.assertFalse(Path(operand).is_absolute())
                    self.assertNotIn(":", operand)
                self.assertEqual(argv[argv.index("--homedir") + 1], "gpg-home")
                if diagnostic == "show public key":
                    return f"pub:\nfpr:::::::::{Q.PUBLISHER_FINGERPRINT}:\n".encode(), 0
                if diagnostic == "dearmor public key":
                    self.assertEqual(argv[argv.index("--output") + 1], "gpg-home/publisher-keyring.gpg")
                    (cwd / argv[argv.index("--output") + 1]).write_bytes(b"ring")
                    return b"", 0
                self.assertEqual(argv[argv.index("--keyring") + 1], "publisher-keyring.gpg")
                self.assertEqual(argv[-2:], ["SHA2-256SUMS.sig", "SHA2-256SUMS"])
                return f"[GNUPG:] VALIDSIG {Q.PUBLISHER_FINGERPRINT}\n".encode(), 0
            with patch.object(Q, "copy_file", side_effect=fake_copy), \
                 patch.object(Q, "process_environment", return_value={}), \
                 patch.object(Q, "run", side_effect=fake_run) as runner, \
                 patch.object(Q, "check_signed_sums") as check_sums:
                Q.verify_publisher_signature(args, stable, directory)
                self.assertEqual(runner.call_count, 3)
                check_sums.assert_called_once_with(b"synthetic", stable)

    def test_fixture_is_local_nonempty_mp4(self):
        fixture = Q.local_fixture()
        self.assertLess(len(fixture), 2_000_000)
        self.assertEqual(fixture[4:8], b"ftyp")

    def test_invocation_has_isolation_flags_and_exact_tool_paths(self):
        path = Path("qa-temp")
        args = Q.yt_args(path)
        self.assertEqual(args[0], path / "yt-dlp.exe")
        for flag in ("--ignore-config", "--no-plugin-dirs", "--no-remote-components", "--no-cache-dir"):
            self.assertIn(flag, args)
        self.assertEqual(args[args.index("--proxy") + 1], "")
        self.assertEqual(args[args.index("--ffmpeg-location") + 1], str(path))
        self.assertEqual(args[args.index("--js-runtimes") + 1], f"deno:{path / 'deno.exe'}")

    def test_copy_rejects_wrong_hash_even_if_size_matches(self):
        destination = MagicMock()
        destination.open.return_value.__enter__.return_value = io.BytesIO()
        with self.assertRaisesRegex(ValueError, "member digest mismatch"):
            Q.copy_file(io.BytesIO(b"bad"), destination, {
                "bytes": 3, "sha256": hashlib.sha256(b"yes").hexdigest()
            })
        destination.open.assert_called_once_with("xb")

    def test_copy_verifies_content(self):
        destination = MagicMock()
        output = io.BytesIO()
        destination.open.return_value.__enter__.return_value = output
        Q.copy_file(io.BytesIO(b"yes"), destination, {
            "bytes": 3, "sha256": hashlib.sha256(b"yes").hexdigest()
        })
        self.assertEqual(output.getvalue(), b"yes")

    def test_no_external_fixture_request(self):
        # The server binds only loopback; no external network access is needed.
        fake_server = MagicMock(server_port=12345)
        with patch.object(Q.http.server, "ThreadingHTTPServer", return_value=fake_server) as constructor:
            server, url = Q.fixture_server(b"local")
        self.assertIs(server, fake_server)
        self.assertEqual(constructor.call_args.args[0], ("127.0.0.1", 0))
        self.assertEqual(url, "http://127.0.0.1:12345/synthetic.mp4")


if __name__ == "__main__":
    unittest.main()
