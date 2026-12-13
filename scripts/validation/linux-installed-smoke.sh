#!/usr/bin/env bash
set -euo pipefail
binary=/usr/bin/clear-download-manager-test
[[ -x "$binary" && -n ${DISPLAY:-} ]]
work=$(mktemp -d)
export HOME="$work/home" XDG_DATA_HOME="$work/data" XDG_CONFIG_HOME="$work/config" XDG_CACHE_HOME="$work/cache"
mkdir -p "$HOME" "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME"
pid=
cleanup() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  if [[ -f "$work/app.log" ]]; then cat "$work/app.log"; fi
  rm -rf -- "$work"
}
trap cleanup EXIT
"$binary" >"$work/app.log" 2>&1 &
pid=$!
timeout 30 xdotool search --sync --onlyvisible --name '^Clear Download Manager Test$' >/dev/null
kill -0 "$pid"
profile="$XDG_DATA_HOME/lat.cacaplay.cacatools.downloadmanager.test"
test "$(stat -c '%a' "$profile/ExtensionBridge")" = 700
test ! -d "$XDG_DATA_HOME/lat.cacaplay.cacatools.downloadmanager"
"$binary" --open-torrent 'magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567'
kill -0 "$pid"
echo "PASS: installed Debian package opened under a private Test profile and accepted a second launch."
