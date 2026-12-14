#!/usr/bin/env bash
set -euo pipefail

test "$(id -u)" -ne 0
test -n "${DISPLAY:-}" && test -n "${DBUS_SESSION_BUS_ADDRESS:-}"
runtime="$(realpath -- "$1")"
scratch="$(mktemp -d)"
export XDG_RUNTIME_DIR="$scratch/runtime"
export HOME="$scratch"
export XDG_CONFIG_HOME="$scratch/config"
mkdir -m 700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME"
pulse_pid=
cleanup() {
  if [[ -n "$pulse_pid" ]]; then
    kill "$pulse_pid" 2>/dev/null || true
    local pulse_status=0
    wait "$pulse_pid" || pulse_status=$?
    case "$pulse_status" in
      0|143) ;;
      *) echo "Private PulseAudio cleanup failed (exit $pulse_status)." >&2
         rm -rf -- "$scratch"
         exit 1 ;;
    esac
  fi
  rm -rf -- "$scratch"
  echo 'Private audio sink stopped and scratch directory removed.'
}
trap cleanup EXIT
# A private, clocked audio sink avoids relying on hardware or a host daemon.
# The socket directory itself is exclusively accessible to the test user.
socket="$XDG_RUNTIME_DIR/cdm-pulse"
export PULSE_SERVER="unix:$socket"
timeout --kill-after=3s 4m pulseaudio -n --daemonize=no --exit-idle-time=-1 --log-level=error \
  --load="module-native-protocol-unix socket=$socket auth-anonymous=1" \
  --load="module-null-sink sink_name=cdm_test_audio" \
  --log-target=stderr &
pulse_pid=$!
for _ in {1..30}; do
  if pactl info >/dev/null 2>&1; then break; fi
  kill -0 "$pulse_pid"
  sleep .1
done
pactl set-default-sink cdm_test_audio
for format in 'MP3 320 kbps' 'Mejor video'; do
  CDM_MEDIA_E2E_APP_BINARY=/usr/bin/clear-download-manager-test \
  CDM_MEDIA_E2E_NATIVE_DRIVER=/usr/local/bin/tauri-driver \
  CDM_MEDIA_E2E_RUNTIME_DIR="$runtime" \
  CDM_MEDIA_E2E_FORMAT="$format" \
    node scripts/validation/phase30_media_e2e.mjs
done
echo 'Both WebKitGTK media runs finished; stopping the private audio sink.'
