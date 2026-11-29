#!/bin/bash
# Build "Stream Tube.app" for Apple Silicon (arm64, macOS 27+).
# Usage: packaging/macos/build-app.sh [--dmg]
set -euo pipefail
cd "$(dirname "$0")/../.."
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
# built outside ~/Documents: iCloud's file provider adds xattrs that break codesign
OUT="${OUT_DIR:-$HOME/Applications}"; mkdir -p "$OUT"
APP="$OUT/Stream Tube.app"

cargo build --release --target aarch64-apple-darwin
BIN=target/aarch64-apple-darwin/release/streamtube

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Frameworks" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/streamtube"

# icon
ICONSET=$(mktemp -d)/AppIcon.iconset; mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/logo.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s*2)) $((s*2)) assets/logo.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"

sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"

python3 -I packaging/macos/bundle_dylibs.py /opt/homebrew/lib/libmpv.2.dylib "$APP/Contents/Frameworks"

xattr -cr "$APP"
# ad-hoc sign inside-out; set CODESIGN_IDENTITY to a Developer ID to sign for real
ID="${CODESIGN_IDENTITY:--}"
for f in "$APP"/Contents/Frameworks/*.dylib; do codesign --force --sign "$ID" "$f" >/dev/null; done
codesign --force --sign "$ID" --options runtime \
  --entitlements packaging/macos/entitlements.plist "$APP"
echo "built $APP"

if [ "${1:-}" = "--dmg" ]; then
  # the disk image shows the app next to an Applications shortcut to drag it onto
  STAGE=$(mktemp -d)
  ditto "$APP" "$STAGE/Stream Tube.app"
  ln -s /Applications "$STAGE/Applications"
  hdiutil create -volname "Stream Tube" -srcfolder "$STAGE" -ov -format UDZO "$OUT/StreamTube-$VERSION-arm64.dmg"
  rm -rf "$STAGE"
  echo "built $OUT/StreamTube-$VERSION-arm64.dmg"
fi
