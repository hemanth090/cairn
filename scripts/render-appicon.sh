#!/usr/bin/env bash
# Regenerate the macOS icon PNG and .icns from packaging/render-appicon.swift.
# Requires macOS with Swift and iconutil.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

swift packaging/render-appicon.swift packaging/AppIcon-1024.png
rm -rf packaging/AppIcon.iconset
mkdir -p packaging/AppIcon.iconset

for size in 16 32 64 128 256 512; do
  sips -z "$size" "$size" packaging/AppIcon-1024.png \
    --out "packaging/AppIcon.iconset/icon_${size}x${size}.png" >/dev/null
done
sips -z 32 32 packaging/AppIcon-1024.png --out packaging/AppIcon.iconset/icon_16x16@2x.png >/dev/null
sips -z 64 64 packaging/AppIcon-1024.png --out packaging/AppIcon.iconset/icon_32x32@2x.png >/dev/null
sips -z 256 256 packaging/AppIcon-1024.png --out packaging/AppIcon.iconset/icon_128x128@2x.png >/dev/null
sips -z 512 512 packaging/AppIcon-1024.png --out packaging/AppIcon.iconset/icon_256x256@2x.png >/dev/null
cp packaging/AppIcon-1024.png packaging/AppIcon.iconset/icon_512x512@2x.png
iconutil -c icns packaging/AppIcon.iconset -o packaging/AppIcon.icns
rm -rf packaging/AppIcon.iconset
echo "Wrote packaging/AppIcon-1024.png and packaging/AppIcon.icns"
