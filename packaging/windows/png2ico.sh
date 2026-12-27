#!/usr/bin/env bash
# Wraps a 256x256 PNG in an .ico file (Windows Vista and later read PNG data in icons).
# Usage: png2ico.sh IN.png OUT.ico
set -euo pipefail
size=$(($(wc -c < "$1")))
le32() { # little-endian bytes of $1
    local i
    for i in 0 8 16 24; do
        # shellcheck disable=SC2059  # the format is the escape sequence itself
        printf "\\x$(printf '%02x' $((($1 >> i) & 255)))"
    done
}
{
    printf '\x00\x00\x01\x00\x01\x00'             # header: one icon
    printf '\x00\x00\x00\x00\x01\x00\x20\x00'     # 256x256, 32 bits per pixel
    le32 "$size"
    le32 22                                       # offset of the data
    cat "$1"
} > "$2"
