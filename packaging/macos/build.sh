#!/usr/bin/env bash
# Builds a universal (arm64 and x86_64) LayerLens.app in a .dmg, ad-hoc signed. Runs on macOS only.
set -euo pipefail
# shellcheck source=../common.sh
source "$(dirname "$0")/../common.sh"

export MACOSX_DEPLOYMENT_TARGET=11.0
need "$ICONS/icon-1024.png"

slices=()
for triple in aarch64-apple-darwin x86_64-apple-darwin; do
    build "$triple" layerlens
    slices+=("$TARGET_DIR/$triple/dist/layerlens")
done

rm -rf "${STAGE:?}/macos"
app=$STAGE/macos/dmg/LayerLens.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create "${slices[@]}" -output "$app/Contents/MacOS/layerlens"
render_template "$ROOT/packaging/macos/Info.plist" "$app/Contents/Info.plist"
licenses "$app/Contents/Resources/licenses" aarch64-apple-darwin x86_64-apple-darwin

iconset=$STAGE/macos/layerlens.iconset
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$ICONS/icon-1024.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$ICONS/icon-1024.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns -o "$app/Contents/Resources/layerlens.icns" "$iconset"

plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict --verbose=2 "$app"

licenses "$STAGE/macos/dmg/Licenses" aarch64-apple-darwin x86_64-apple-darwin
ln -s /Applications "$STAGE/macos/dmg/Applications"
hdiutil create -volname LayerLens -srcfolder "$STAGE/macos/dmg" -ov -format UDZO \
    "$DIST/LayerLens-$VERSION-macos-universal.dmg"
ls -l "$DIST"
