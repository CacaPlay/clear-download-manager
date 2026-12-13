"""Stage a separate unpacked extension and native host for CDM Test."""
import json
from pathlib import Path, PurePosixPath
import shutil
import sys
from zipfile import ZipFile

STABLE_HOST = "lat.cacaplay.cleardownloadmanager"
TEST_HOST = STABLE_HOST + ".test"


def stage(package, native_host, registration_script, output):
    output.mkdir(parents=True, exist_ok=False)
    extension = output / "extension"
    with ZipFile(package) as source:
        for info in source.infolist():
            name = PurePosixPath(info.filename)
            if name.is_absolute() or ".." in name.parts or "\\" in info.filename or ":" in info.filename:
                raise ValueError("unexpected file path in extension archive")
            target = extension.joinpath(*name.parts)
            if info.is_dir():
                target.mkdir(parents=True, exist_ok=True)
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(source.read(info))
    manifest_file = extension / "manifest.json"
    manifest = json.loads(manifest_file.read_text(encoding="utf-8"))
    if not manifest.pop("key", None):
        raise ValueError("expected the locally packaged Chrome extension with its existing key")
    manifest["name"] = "Clear Download Manager Test"
    manifest["action"]["default_title"] = "Clear Download Manager Test"
    manifest_file.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    compatibility = extension / "sdk" / "compatibility.js"
    code = compatibility.read_text(encoding="utf-8")
    original = f"export const HOST_NAME = '{STABLE_HOST}';"
    if code.count(original) != 1:
        raise ValueError("unexpected extension host")
    compatibility.write_text(code.replace(original, f"export const HOST_NAME = '{TEST_HOST}';"), encoding="utf-8")
    shutil.copy2(native_host, output / "clear-download-manager-test-native-host.exe")
    shutil.copyfile(registration_script, output / "register-test-extension.ps1")


if __name__ == "__main__":
    stage(*(Path(parameter) for parameter in sys.argv[1:]))
