#!/usr/bin/env bash
# Builds Rune Notes.app and a distributable zip. Unsigned: intended for source
# builds and GitHub releases, not Mac App Store submission.
set -euo pipefail

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
APP="dist/Rune Notes.app"
ZIP="dist/RuneNotes-${VERSION}-macos.zip"

cargo build --release --locked
rm -rf "$APP" "$ZIP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/rune-notes "$APP/Contents/MacOS/rune-notes"
cp packaging/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cp LICENSE THIRD_PARTY_NOTICES.md "$APP/Contents/Resources/"
mkdir -p "$APP/Contents/Resources/licenses"
cp licenses/*.txt "$APP/Contents/Resources/licenses/"
sed "s/__VERSION__/${VERSION}/g" packaging/Info.plist > "$APP/Contents/Info.plist"
if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || true
fi
COPYFILE_DISABLE=1 ditto -c -k --keepParent --norsrc --noextattr "$APP" "$ZIP"
echo "Built $APP"
echo "Packaged $ZIP"
