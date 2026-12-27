#!/usr/bin/env bash
# Builds the Linux x86_64 AppImage and .tar.gz into target/packages (or $DIST_DIR).
# Needs a C linker, curl, file (for appimagetool) and the engine next to this repository. Release builds run on Ubuntu 22.04 (old glibc).
set -euo pipefail
# shellcheck source=../common.sh
source "$(dirname "$0")/../common.sh"

# Official releases, pinned by checksum.
APPIMAGETOOL_URL=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
APPIMAGETOOL_SHA=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
RUNTIME_URL=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
RUNTIME_SHA=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

fetch() { # URL SHA256 FILE
    [[ -f $3 ]] && echo "$2  $3" | sha256sum -c --status && return
    curl -fsSL --retry 3 -o "$3" "$1"
    echo "$2  $3" | sha256sum -c --status || { echo "error: checksum of $1 is wrong" >&2; exit 1; }
    chmod +x "$3"
}

triple=x86_64-unknown-linux-gnu
need "$ICONS/icon.svg" "$ICONS/icon-256.png"
build "$triple" layerlens

# The files under usr/, shared by both packages.
usr=$STAGE/linux/usr
rm -rf "${STAGE:?}/linux"
here=$ROOT/packaging/linux
install -Dm755 "$TARGET_DIR/$triple/dist/layerlens" "$usr/bin/layerlens"
install -Dm644 "$here/layerlens.desktop" "$usr/share/applications/layerlens.desktop"
install -Dm644 "$here/layerlens-mime.xml" "$usr/share/mime/packages/layerlens.xml"
mkdir -p "$usr/share/metainfo"
render_template "$here/layerlens.appdata.xml" "$usr/share/metainfo/layerlens.appdata.xml"
install -Dm644 "$ICONS/icon-256.png" "$usr/share/icons/hicolor/256x256/apps/layerlens.png"
install -Dm644 "$ICONS/icon.svg" "$usr/share/icons/hicolor/scalable/apps/layerlens.svg"
licenses "$usr/share/doc/layerlens" "$triple"

# .tar.gz
name=layerlens-$VERSION-linux-x86_64
mkdir -p "$STAGE/linux/$name"
cp -a "$usr/bin" "$usr/share" "$STAGE/linux/$name/"
install -m755 "$here/install.sh" "$STAGE/linux/$name/install.sh"
tar -C "$STAGE/linux" --owner=0 --group=0 -czf "$DIST/$name.tar.gz" "$name"

# AppImage. AppRun is the binary with the command line too: without a subcommand it opens the window.
appdir=$STAGE/linux/LayerLens.AppDir
mkdir -p "$appdir"
cp -a "$usr" "$appdir/usr"
ln -s usr/bin/layerlens "$appdir/AppRun"
cp "$usr/share/applications/layerlens.desktop" "$appdir/"
cp "$ICONS/icon-256.png" "$appdir/layerlens.png"
ln -s layerlens.png "$appdir/.DirIcon"

tools=$TARGET_DIR/packaging-tools
mkdir -p "$tools"
fetch "$APPIMAGETOOL_URL" "$APPIMAGETOOL_SHA" "$tools/appimagetool"
fetch "$RUNTIME_URL" "$RUNTIME_SHA" "$tools/runtime-x86_64"
# --appimage-extract-and-run: works without FUSE (containers, CI). --no-appstream: validated separately.
ARCH=x86_64 "$tools/appimagetool" --appimage-extract-and-run --no-appstream \
    --runtime-file "$tools/runtime-x86_64" "$appdir" "$DIST/LayerLens-$VERSION-x86_64.AppImage"
ls -l "$DIST"
