#!/bin/bash
# Draws a page of the app to a PNG with no window (see `tools/shot.sh --help`).
#   tools/shot.sh library /path/out.png --theme light --look classic
#   tools/shot.sh all /path/outdir      every page and variant
#   tools/shot.sh gaps                  gap under the header buttons, per sub-page
set -e
cd "$(dirname "$0")/.."
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export VK_DRIVER_FILES="${VK_DRIVER_FILES:-/usr/share/vulkan/icd.d/radeon_icd.json}"
# Dependencies are built optimised once (see [profile.shot] in Cargo.toml); the shipped app does not use it.
if ! cargo build -q --profile shot -p manga-ui --features wgpu --example shot 2>target/shot-build.log; then
  grep -v '^warning' target/shot-build.log | tail -40; rm -f target/shot-build.log; exit 1
fi
rm -f target/shot-build.log
exec timeout 120 target/shot/examples/shot "$@"
