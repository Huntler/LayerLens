#!/usr/bin/env bash
# Installs this LayerLens folder for the current user (default ~/.local; or: install.sh PREFIX).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
prefix=${1:-$HOME/.local}
mkdir -p "$prefix"
prefix=$(cd "$prefix" && pwd)
cp -R "$here/bin" "$here/share" "$prefix/"
# Point the launcher at the installed binary, in case PREFIX/bin is not on PATH.
sed -i "s|^Exec=layerlens|Exec=\"$prefix/bin/layerlens\"|" "$prefix/share/applications/layerlens.desktop"
if command -v update-mime-database >/dev/null; then update-mime-database "$prefix/share/mime"; fi
if command -v update-desktop-database >/dev/null; then update-desktop-database "$prefix/share/applications"; fi
echo "Installed to $prefix."
