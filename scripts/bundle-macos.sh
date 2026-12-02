#!/bin/sh
# Build Elba.app (and a .dmg) for macOS. Run it on a Mac:  sh scripts/bundle-macos.sh
# No Apple Developer account is needed: the app is signed ad-hoc with the hardened runtime.
# Options (environment):  UNIVERSAL=1  build arm64 + x86_64 into one binary (needs both rustup targets)
set -eu
cd "$(dirname "$0")/.."

[ "$(uname)" = "Darwin" ] || { echo "This script builds the macOS app and must run on a Mac." >&2; exit 1; }
command -v cargo >/dev/null 2>&1 || { echo "Rust is not installed: https://rustup.rs" >&2; exit 1; }

# ELBA_VERSION overrides the number from Cargo.toml (the release workflow passes the tag).
VERSION=${ELBA_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' crates/elba-desktop/Cargo.toml | head -1)}
VERSION=${VERSION#v}          # tag v3.0.0-alpha.1 -> 3.0.0-alpha.1 (the file name)
PLIST_VERSION=${VERSION%%-*}  # 3.0.0 (macOS wants digits and dots in Info.plist)
OUT=dist
APP="$OUT/Elba.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

if [ "${UNIVERSAL:-0}" = "1" ]; then
  rustup target add aarch64-apple-darwin x86_64-apple-darwin
  cargo build --release --locked -p elba-desktop --target aarch64-apple-darwin
  cargo build --release --locked -p elba-desktop --target x86_64-apple-darwin
  lipo -create -output "$APP/Contents/MacOS/Elba" \
    target/aarch64-apple-darwin/release/elba-desktop target/x86_64-apple-darwin/release/elba-desktop
else
  cargo build --release --locked -p elba-desktop
  cp target/release/elba-desktop "$APP/Contents/MacOS/Elba"
fi

sed "s/@VERSION@/$PLIST_VERSION/g" assets/macos/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist" >/dev/null

# Icon: one 1024 px picture becomes the whole .icns set.
ICONSET=$(mktemp -d)/Elba.iconset
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/macos/icon-1024.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d assets/macos/icon-1024.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Elba.icns"

# Ad-hoc signature with the hardened runtime (SPEC S29).
codesign --force --options runtime --sign - "$APP"
codesign --verify --strict "$APP"

# A plain disk image: the app plus a shortcut to Applications.
DMG="$OUT/Elba-$VERSION.dmg"
STAGE=$(mktemp -d)
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
rm -f "$DMG"
hdiutil create -quiet -volname "Elba" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
shasum -a 256 "$DMG" | tee "$DMG.sha256"

echo ""
echo "Done: $APP and $DMG"
echo "First launch: macOS will refuse an app that is not notarized. Either"
echo "  System Settings > Privacy & Security > scroll down > \"Open Anyway\", or"
echo "  xattr -dr com.apple.quarantine /Applications/Elba.app"
