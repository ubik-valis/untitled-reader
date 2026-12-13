#!/usr/bin/env bash
# Renders design/AppIcon.icon (the one source of the app icon, made for Apple's Icon Composer)
# into the icon files the other platforms need, so every platform shows the same icon.
# Runs on a Mac with Xcode 26 or later. Android uses vector drawables with the same shapes and
# colours (android/app/src/main/res/drawable), so it needs no pictures.
set -euo pipefail
cd "$(dirname "$0")/.."
ICTOOL="/Applications/Xcode.app/Contents/Applications/Icon Composer.app/Contents/Executables/ictool"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

render() { # rendition size output
  "$ICTOOL" design/AppIcon.icon --export-image --output-file "$3" --platform macOS \
    --rendition "$1" --width "$2" --height "$2" --scale 1 >/dev/null
}

render Default 1024 "$TMP/light.png"
render Dark 1024 "$TMP/dark.png"

# README and website
mkdir -p design/rendered
sips -z 512 512 "$TMP/light.png" --out design/rendered/icon-light-512.png >/dev/null
sips -z 512 512 "$TMP/dark.png" --out design/rendered/icon-dark-512.png >/dev/null

# Linux (freedesktop icon theme)
for s in 64 128 256 512; do
  d="linux/data/icons/hicolor/${s}x${s}/apps"
  mkdir -p "$d"
  sips -z $s $s "$TMP/light.png" --out "$d/com.ubik.untitledreader.png" >/dev/null
done

# Windows (.ico with PNG entries)
mkdir -p windows/Reader/Assets
for s in 16 24 32 48 64 128 256; do sips -z $s $s "$TMP/light.png" --out "$TMP/ico-$s.png" >/dev/null; done
python3 - "$TMP" windows/Reader/Assets/AppIcon.ico <<'PY'
import struct, sys
tmp, out = sys.argv[1], sys.argv[2]
sizes = [16, 24, 32, 48, 64, 128, 256]
blobs = [open(f"{tmp}/ico-{s}.png", "rb").read() for s in sizes]
offset = 6 + 16 * len(sizes)
header = struct.pack("<HHH", 0, 1, len(sizes))
entries = b""
for s, b in zip(sizes, blobs):
    entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(b), offset)
    offset += len(b)
open(out, "wb").write(header + entries + b"".join(blobs))
PY
echo "Icons written."
