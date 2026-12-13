#!/usr/bin/env bash
# Diagnostic runtime from verified upstream binaries and this Debian environment.
# Debian FFmpeg and its libraries must be installed with apt, not redistributed by CI.
set -euo pipefail
out=${1:?Pass a dedicated output directory}
mkdir -p -- "$out"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
yt_version=2026.08.19
deno_version=2.9.8
curl --fail --location --silent --show-error --retry 2 \
  "https://github.com/yt-dlp/yt-dlp/releases/download/$yt_version/yt-dlp_linux" -o "$work/yt-dlp"
curl --fail --location --silent --show-error --retry 2 \
  "https://github.com/denoland/deno/releases/download/v$deno_version/deno-x86_64-unknown-linux-gnu.zip" -o "$work/deno.zip"
(
  cd -- "$work"
  sha256sum --check --strict <<'SUMS'
58162f9bfdc27458ea47bfcb311cf47028f17d8154a8bf7d689861d46399230a  yt-dlp
e890975bc2549807bbcc0b584ffafda72cc7c93349dd99c80483dd784f6c4609  deno.zip
SUMS
)
unzip -p "$work/deno.zip" deno > "$work/deno"
test -x /usr/bin/ffmpeg && test -x /usr/bin/ffprobe
install -m 0755 "$work/yt-dlp" "$work/deno" /usr/bin/ffmpeg /usr/bin/ffprobe "$out/"
test "$("$out/yt-dlp" --version)" = "$yt_version"
deno=$("$out/deno" --version)
[[ $deno == "deno $deno_version "* ]]
ffmpeg=$("$out/ffmpeg" -version)
ffprobe=$("$out/ffprobe" -version)
ffmpeg=${ffmpeg#ffmpeg version }
ffprobe=${ffprobe#ffprobe version }
OUT="$out" FFMPEG="${ffmpeg%% *}" FFPROBE="${ffprobe%% *}" python3 - <<'PY'
from pathlib import Path
import json, os

out = Path(os.environ["OUT"])
versions = {"libtorrent": "2.1.3", "yt-dlp": "2026.08.19", "deno": "2.9.8",
            "ffmpeg": os.environ["FFMPEG"], "ffprobe": os.environ["FFPROBE"]}
(out / "versions.json").write_text(json.dumps(versions) + "\n", encoding="utf-8")
PY
