"""Stage or register the Linux-only, unpacked CDM Test Chromium extension."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import tempfile

HOST = "lat.cacaplay.cleardownloadmanager.test"
PUBLIC_ID = "aonppfnabjnicjjeoofkfjofolfibggp"
HOST_BINARY = "clear-download-manager-test-native-host"
BROWSERS = {"chrome": "google-chrome", "chromium": "chromium", "edge": "microsoft-edge"}
PACKAGE_FILES = (
    "manifest.json", "app-compat.json", "service-worker.js", "sidepanel.html",
    "sidepanel.css", "sidepanel.js", "i18n.js", "thumbnail-service.js",
    "content", "sdk", "icons", "assets", "_locales",
)


def stage(root, native, output):
    output.mkdir(parents=True, exist_ok=False)
    extension = output / "extension"
    extension.mkdir()
    for name in PACKAGE_FILES:
        source = root / "extension" / name
        if source.is_dir():
            shutil.copytree(source, extension / name)
        else:
            shutil.copyfile(source, extension / name)
    for name in ("LICENSE.md", "COPYING", "NOTICE.md"):
        shutil.copyfile(root / name, extension / name)
    manifest_path = extension / "manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    manifest.pop("key", None)
    manifest["name"] = "Clear Download Manager Test"
    manifest["action"]["default_title"] = "Clear Download Manager Test"
    manifest_path.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    compatibility = extension / "sdk/compatibility.js"
    code = compatibility.read_text(encoding="utf-8")
    original = "export const HOST_NAME = 'lat.cacaplay.cleardownloadmanager';"
    if code.count(original) != 1:
        raise ValueError("Unexpected production host contract")
    compatibility.write_text(code.replace(original, f"export const HOST_NAME = '{HOST}';"), encoding="utf-8")
    target = output / HOST_BINARY
    shutil.copyfile(native, target)
    target.chmod(0o700)
    shutil.copyfile(Path(__file__), output / "register-linux-test-extension.py")


def register(extension_id, browser, native, config_home):
    if not re.fullmatch(r"[a-p]{32}", extension_id) or extension_id == PUBLIC_ID:
        raise ValueError("Use the ID for the unpacked Test extension, not the published extension")
    if not config_home.is_absolute() or native.is_symlink():
        raise ValueError("The Chrome configuration and Linux Test host must be local paths")
    native = native.resolve(strict=True)
    if native.name != HOST_BINARY or not native.is_file() or not os.access(native, os.X_OK):
        raise ValueError("The executable Test host is missing")
    folder = config_home / BROWSERS[browser] / "NativeMessagingHosts"
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    destination = folder / f"{HOST}.json"
    body = {
        "name": HOST,
        "description": "Clear Download Manager Test bridge",
        "type": "stdio",
        "path": str(native),
        "allowed_origins": [f"chrome-extension://{extension_id}/"],
    }
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=folder, delete=False) as handle:
        temp = Path(handle.name)
        try:
            json.dump(body, handle)
            handle.write("\n")
            handle.flush()
            temp.replace(destination)
        finally:
            temp.unlink(missing_ok=True)
    return destination


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    staging = commands.add_parser("stage")
    staging.add_argument("repository", type=Path)
    staging.add_argument("native_host", type=Path)
    staging.add_argument("output", type=Path)
    registration = commands.add_parser("register")
    registration.add_argument("extension_id")
    registration.add_argument("--browser", choices=sorted(BROWSERS), default="chrome")
    args = parser.parse_args()
    if args.command == "stage":
        stage(args.repository, args.native_host, args.output)
    else:
        config_home = Path(os.environ.get("XDG_CONFIG_HOME", ""))
        if not config_home.is_absolute():
            config_home = Path.home() / ".config"
        print(register(args.extension_id, args.browser, Path(__file__).resolve().with_name(HOST_BINARY), config_home))


if __name__ == "__main__":
    main()
