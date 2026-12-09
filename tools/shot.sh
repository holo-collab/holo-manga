#!/bin/bash
# Draws a page of the app to a PNG with no window (see `tools/shot.sh --help`).
#   tools/shot.sh library /path/out.png --theme light --look classic
#   tools/shot.sh all /path/outdir      every page and variant
#   tools/shot.sh gaps                  gap under the header buttons, per sub-page
#   tools/shot.sh parts <outdir>        every part of the app side by side, per look (sheets + numbers)
set -e
cd "$(dirname "$0")/.."
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export VK_DRIVER_FILES="${VK_DRIVER_FILES:-/usr/share/vulkan/icd.d/radeon_icd.json}"
# Text is drawn with Roboto, as on the phone. The app finds it through HOLO_FONT_DIR (a folder that holds
# Roboto-Regular/Medium/Bold/Light.ttf); without it the picture would use another font with other widths.
if [ -z "$HOLO_FONT_DIR" ]; then
  for d in "$HOME/scratch-ios/fonts" "$HOME/.fonts" /usr/share/fonts/truetype/roboto; do
    [ -f "$d/Roboto-Regular.ttf" ] && HOLO_FONT_DIR="$d" && break
  done
fi
[ -f "$HOLO_FONT_DIR/Roboto-Regular.ttf" ] || { echo "shot: no Roboto found; set HOLO_FONT_DIR to a folder with Roboto-Regular.ttf" >&2; exit 1; }
export HOLO_FONT_DIR
# Dependencies are built optimised once (see [profile.shot] in Cargo.toml); the shipped app does not use it.
if ! cargo build -q --profile shot -p manga-ui --features wgpu --example shot 2>target/shot-build.log; then
  grep -v '^warning' target/shot-build.log | tail -40; rm -f target/shot-build.log; exit 1
fi
rm -f target/shot-build.log
# The parts sweep draws a few hundred states: it gets longer.
[ "$1" = parts ] && SHOT_TIMEOUT="${SHOT_TIMEOUT:-3000}"
exec timeout "${SHOT_TIMEOUT:-120}" target/shot/examples/shot "$@"
