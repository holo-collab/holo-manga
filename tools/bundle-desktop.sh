#!/bin/bash
# Builds Holo Manga for the desktop as one file: the app (running converted JavaScript
# extensions in-process via QuickJS / Apple JavaScriptCore) with the bot-check window and
# slim LGPL holo-ffmpeg packed inside (Linux/Windows/macOS). No bundled Java or libmpv needed.
#
#   tools/bundle-desktop.sh linux      -> dist/holo-manga-linux-x64
#   tools/bundle-desktop.sh windows    -> dist/holo-manga-windows-x64.exe  (needs cargo-xwin)
#   tools/bundle-desktop.sh macos      -> dist/Holo Manga.app and dist/holo-manga-macos-arm64.dmg
#                                         (on a Mac with Apple silicon and Xcode's command
#                                         line tools)
set -euo pipefail
os=${1:-linux}
root=$(cd "$(dirname "$0")/.." && pwd)
cache=${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}
stage=$root/target/bundle/$os
# A build without the tracker secrets quietly lacks most tracker sites: stop unless told to.
bash "$root/tools/check-tracker-secrets.sh" || exit 1
mkdir -p "$cache" "$root/dist"
rm -rf "$stage" && mkdir -p "$stage"

echo "== bot-check window and platform libraries"
case $os in
linux)
    (cd "$root" && cargo build -q --release -p holo-browser)
    cp "$root/target/release/holo-browser" "$stage/"
    ff_so=$cache/libholo_ffmpeg.so
    ff_stale=0
    if [ ! -f "$ff_so" ] || [ "$root/tools/build-linux-ffmpeg.sh" -nt "$ff_so" ]; then
        ff_stale=1
    else
        for f in "$root"/tools/windows-ffmpeg/*; do
            if [ -f "$f" ] && [ "$f" -nt "$ff_so" ]; then
                ff_stale=1
                break
            fi
        done
    fi
    if [ "$ff_stale" -eq 1 ]; then
        bash "$root/tools/build-linux-ffmpeg.sh" "$ff_so"
    fi
    grep -a -q -- "-Dgpl=false" "$ff_so" || { echo "FFmpeg library isn't the LGPL build" >&2; exit 1; }
    cp "$ff_so" "$stage/"
    target_dir=$root/target/release
    build=(cargo build -q --release -p holo-desktop)
    out=$root/dist/holo-manga-linux-x64
    exe=holo-desktop
    ;;
windows)
    triple=x86_64-pc-windows-msvc
    (cd "$root" && cargo xwin build -q --release --target $triple -p holo-browser)
    cp "$root/target/$triple/release/holo-browser.exe" "$stage/"
    # Real libass 0.17.3 (DirectWrite + FreeType + HarfBuzz + FriBidi + x86_64 SIMD) for Windows.
    if [ ! -f "$cache/libass-win64/lib/ass.lib" ]; then
        bash "$root/tools/build-libass-windows.sh" "$cache/libass-win64"
    fi
    # Slim LGPL FFmpeg library for Holo Manga's native holo-player backend on Windows
    # (no GPL, no bundled Java/libmpv). Built from FFmpeg 7.1.1 + static zlib + Schannel TLS.
    ff_dll=$cache/holo-ffmpeg.dll
    ff_stale=0
    if [ ! -f "$ff_dll" ] || [ "$root/tools/build-windows-ffmpeg.sh" -nt "$ff_dll" ]; then
        ff_stale=1
    else
        for f in "$root"/tools/windows-ffmpeg/*; do
            if [ -f "$f" ] && [ "$f" -nt "$ff_dll" ]; then
                ff_stale=1
                break
            fi
        done
    fi
    if [ "$ff_stale" -eq 1 ]; then
        bash "$root/tools/build-windows-ffmpeg.sh" "$ff_dll"
    fi
    grep -a -q -- "-Dgpl=false" "$ff_dll" || { echo "FFmpeg library isn't the LGPL build" >&2; exit 1; }
    cp "$ff_dll" "$stage/"
    target_dir=$root/target/$triple/release
    build=(cargo xwin build -q --release --target $triple -p holo-desktop)
    out=$root/dist/holo-manga-windows-x64.exe
    exe=holo-desktop.exe
    ;;
macos)
    (cd "$root" && cargo build -q --release -p holo-browser)
    cp "$root/target/release/holo-browser" "$stage/"
    # Static libass (CoreText + FreeType + HarfBuzz + FriBidi + libunibreak) for macOS.
    if [ ! -f "$cache/libass-macos/lib/libass.a" ]; then
        bash "$root/tools/build-libass-macos.sh" "$cache/libass-macos"
    fi
    # Slim LGPL FFmpeg dylib for Holo Manga's native Metal/VideoToolbox holo-player backend.
    ff_dylib=$cache/libholo_ffmpeg.dylib
    ff_stale=0
    if [ ! -f "$ff_dylib" ] || [ "$root/tools/build-macos-ffmpeg.sh" -nt "$ff_dylib" ]; then
        ff_stale=1
    else
        for f in "$root"/tools/windows-ffmpeg/*; do
            if [ -f "$f" ] && [ "$f" -nt "$ff_dylib" ]; then
                ff_stale=1
                break
            fi
        done
    fi
    if [ "$ff_stale" -eq 1 ]; then
        bash "$root/tools/build-macos-ffmpeg.sh" "$ff_dylib"
    fi
    grep -a -q -- "-Dgpl=false" "$ff_dylib" || { echo "FFmpeg library isn't the LGPL build" >&2; exit 1; }
    target_dir=$root/target/release
    build=(cargo build -q --release -p holo-desktop)
    out=$root/dist/holo-manga-macos-arm64
    exe=holo-desktop
    ;;
*) echo "say linux, windows or macos" >&2; exit 1 ;;
esac

echo "== packing"
zip=$root/target/bundle/parts-$os.zip
python3 - "$stage" "$zip" <<'EOF'
import sys, os, zipfile
stage, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for dirpath, _, files in os.walk(stage):
        for f in sorted(files):
            path = os.path.join(dirpath, f)
            z.write(path, os.path.relpath(path, stage))  # keeps each file's permissions
EOF
du -h "$zip" | cut -f1 | sed 's/^/parts packed: /'

echo "== the app, with the parts inside"
(cd "$root" && HOLO_BUNDLE="$zip" "${build[@]}")
cp "$target_dir/$exe" "$out"
# The finished program must really hold the tracker table the secrets file promised.
bash "$root/tools/check-tracker-table.sh" --platform desktop "$out" || { rm -f "$out"; exit 1; }
du -h "$out" | cut -f1 | sed "s#^#$out: #"

if [ "$os" = macos ]; then
    echo "== Holo Manga.app and the disk image"
    version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
    app="$root/dist/Holo Manga.app"
    rm -rf "$app" && mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"
    cp "$out" "$app/Contents/MacOS/holo-desktop"
    cp "$ff_dylib" "$app/Contents/Frameworks/libholo_ffmpeg.dylib"
    if xcrun --find actool >/dev/null 2>&1 && [ -d "$root/desktop/macos/Assets.xcassets" ]; then
        xcrun actool "$root/desktop/macos/Assets.xcassets" \
            --compile "$app/Contents/Resources" \
            --platform macosx \
            --minimum-deployment-target 11.0 \
            --app-icon AppIcon \
            --output-partial-info-plist "$stage/icon-partial.plist" >/dev/null
        rm -f "$stage/icon-partial.plist"
    else
        "$out" --write-icns="$app/Contents/Resources/AppIcon.icns"
    fi
    cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Holo Manga</string>
    <key>CFBundleDisplayName</key><string>Holo Manga</string>
    <key>CFBundleIdentifier</key><string>dev.mangareader.holo</string>
    <key>CFBundleExecutable</key><string>holo-desktop</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundleIconName</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.entertainment</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSBluetoothAlwaysUsageDescription</key><string>Discover and transfer your library securely to a nearby Holo Manga device over Bluetooth.</string>
</dict>
</plist>
EOF
    # An ad-hoc signature over the app (no Apple developer account): without one, a Mac
    # with Apple silicon calls a downloaded app "damaged". The libraries inside keep the
    # signatures their makers gave them.
    codesign --force --sign - "$app"
    dmg_dir=$root/target/bundle/dmg
    rm -rf "$dmg_dir" && mkdir -p "$dmg_dir"
    cp -R "$app" "$dmg_dir/"
    ln -s /Applications "$dmg_dir/Applications"
    dmg=$root/dist/holo-manga-macos-arm64.dmg
    rm -f "$dmg"
    hdiutil create -quiet -volname "Holo Manga" -srcfolder "$dmg_dir" -ov -format UDZO "$dmg"
    du -h "$dmg" | cut -f1 | sed "s#^#$dmg: #"
fi
