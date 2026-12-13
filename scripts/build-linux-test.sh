#!/usr/bin/env bash
set -euo pipefail

if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
  echo 'CDM Linux Test requires a Linux x86_64 build environment.' >&2
  exit 1
fi

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
for dependency in node cargo pkg-config dpkg-deb; do
  command -v "$dependency" >/dev/null || { echo "Missing build tool: $dependency" >&2; exit 1; }
done
pkg-config --exists 'webkit2gtk-4.1' 'gtk+-3.0' || {
  echo 'Missing development libraries: libwebkit2gtk-4.1-dev and libgtk-3-dev.' >&2
  exit 1
}

profile=()
case "${1:-}" in
  '') ;;
  --debug) profile+=(--debug) ;;
  *) echo "Usage: $0 [--debug]" >&2; exit 2 ;;
esac
if [[ $# -gt 1 ]]; then
  echo "Usage: $0 [--debug]" >&2
  exit 2
fi

if [[ -n ${CDM_LINUX_TEST_PINS_FILE:-} ]]; then
  export CDM_LINUX_TEST_COMPONENT_PINS="$(cat -- "$CDM_LINUX_TEST_PINS_FILE")"
elif [[ ${1:-} != --debug ]]; then
  echo "A distributable CDM Linux Test requires CDM_LINUX_TEST_PINS_FILE." >&2
  exit 1
fi
node --test scripts/validation/linux-test-packaging.test.mjs
export CDM_TEST_EDITION=1
exec ./node_modules/.bin/tauri build --ci --no-sign --bundles deb \
  --config src-tauri/tauri.linux-test.conf.json "${profile[@]}" -- --locked --no-default-features
