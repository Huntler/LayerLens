#!/usr/bin/env bash
# Builds the Windows x86_64 installer and .zip. Runs on Windows in Git Bash; needs 7-Zip and Inno Setup 6.
set -euo pipefail
# shellcheck source=../common.sh
source "$(dirname "$0")/../common.sh"

triple=x86_64-pc-windows-msvc
need "$ICONS/icon-256.png"
# Link the C runtime into the binaries: no Visual C++ redistributable needed.
RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+crt-static" build "$triple" layerlens layerlens-gui

name=layerlens-$VERSION-windows-x86_64
dir=$STAGE/windows/$name
rm -rf "${STAGE:?}/windows"
mkdir -p "$dir"
cp "$TARGET_DIR/$triple/dist/layerlens.exe" "$TARGET_DIR/$triple/dist/layerlens-gui.exe" "$dir/"
licenses "$dir/licenses" "$triple"
"$ROOT/packaging/windows/png2ico.sh" "$ICONS/icon-256.png" "$dir/layerlens.ico"

rm -f "${DIST:?}/$name.zip"
(cd "$STAGE/windows" && 7z a -tzip -bd "$(cygpath -w "$DIST/$name.zip")" "$name" >/dev/null)

iscc=${ISCC:-/c/Program Files (x86)/Inno Setup 6/ISCC.exe}
# MSYS would rewrite the /D switches into paths.
MSYS_NO_PATHCONV=1 "$iscc" /Qp \
    "/DAppVersion=$VERSION" "/DBaseVersion=${VERSION%%-*}" \
    "/DSource=$(cygpath -w "$dir")" "/DOutput=$(cygpath -w "$DIST")" \
    "$(cygpath -w "$ROOT/packaging/windows/layerlens.iss")"
ls -l "$DIST"
