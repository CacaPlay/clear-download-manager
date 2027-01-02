"""Compile and exercise the exact app private-metadata helper, not Tauri."""
from __future__ import annotations

import hashlib
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HELPERS = (
    "src-tauri/src/media/private_info.rs",
    "src-tauri/src/media/private_info/windows.rs",
)


def main() -> None:
    manifest = dict(
        (name, digest)
        for line in (ROOT / "MANIFEST.sha256").read_text(encoding="utf-8").splitlines()
        if line
        for digest, name in [line.split("  ", 1)]
    )
    lock = ROOT / "src-tauri" / "Cargo.lock"
    original = tomllib.loads(lock.read_text(encoding="utf-8"))
    pins = {
        (package["name"], package["version"], package.get("source"), package.get("checksum"))
        for package in original["package"]
    }
    assert any(name == "ring" and version == "0.17.14" for name, version, _, _ in pins)
    assert any(name == "tempfile" and version == "3.27.0" for name, version, _, _ in pins)
    with tempfile.TemporaryDirectory(prefix="cdm-private-info-harness-") as temporary:
        harness = Path(temporary)
        (harness / "src" / "private_info").mkdir(parents=True)
        for relative in HELPERS:
            content = (ROOT / relative).read_text(encoding="utf-8").encode("utf-8")
            if hashlib.sha256(content).hexdigest() != manifest[relative]:
                raise RuntimeError("helper source failed manifest check")
            suffix = relative.removeprefix("src-tauri/src/media/")
            (harness / "src" / suffix).write_bytes(content)
        (harness / "src" / "lib.rs").write_text("mod private_info;\n", encoding="utf-8")
        (harness / "Cargo.toml").write_text(
            '[package]\nname = "cdm-private-info-harness"\n'
            'version = "0.0.0"\nedition = "2021"\n'
            '[dependencies]\nring = "=0.17.14"\n'
            '[dev-dependencies]\ntempfile = "=3.27.0"\n',
            encoding="utf-8",
        )
        shutil.copyfile(lock, harness / "Cargo.lock")
        # Prune only unused dependencies from the app lock. Reject new or
        # changed registry dependencies before running the actual test harness.
        subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--manifest-path", str(harness / "Cargo.toml")],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        selected = tomllib.loads((harness / "Cargo.lock").read_text(encoding="utf-8"))
        for package in selected["package"]:
            if package["name"] == "cdm-private-info-harness" and "source" not in package:
                continue
            identity = (package["name"], package["version"], package.get("source"), package.get("checksum"))
            if identity not in pins:
                raise RuntimeError(f"harness added an unpinned dependency: {package['name']}")
        subprocess.run(
            ["cargo", "test", "--locked", "--manifest-path", str(harness / "Cargo.toml")],
            check=True,
        )


if __name__ == "__main__":
    main()
