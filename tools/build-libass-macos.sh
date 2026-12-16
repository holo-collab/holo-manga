#!/bin/bash
# Prepares static arm64 libass + harfbuzz + fribidi + freetype + unibreak archives for macOS
# (CoreText font fallback) into ${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}/libass-macos/lib.
#
#   tools/build-libass-macos.sh [out-dir]
set -euo pipefail

CACHE="${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}"
OUT="${1:-$CACHE/libass-macos}"
DL_DIR="${HOLO_MACOS_MPV_DL:-$HOME/holo-mpv/dl}"
ARCH="${HOLO_MACOS_ARCH:-arm64}"

mkdir -p "$OUT/lib"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

LIBS=(Libass Libfreetype Libfribidi Libharfbuzz Libunibreak)

for name in "${LIBS[@]}"; do
    zip="$DL_DIR/${name}.zip"
    if [ ! -f "$zip" ]; then
        echo "missing $zip (set HOLO_MACOS_MPV_DL or place mpvkit static xcframework zips in $DL_DIR)" >&2
        exit 1
    fi
    member="${name}.xcframework/macos-arm64_x86_64/${name}.framework/Versions/A/${name}"
    unzip -q -o "$zip" "$member" -d "$TMP"
    lower=$(printf '%s' "${name#Lib}" | tr '[:upper:]' '[:lower:]')
    lipo "$TMP/$member" -thin "$ARCH" -output "$OUT/lib/lib${lower}.a"
done

ls -lh "$OUT/lib/"
