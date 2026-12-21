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
#   HOLO_APPSTORE=1 tools/bundle-desktop.sh macos -> dist/appstore/Holo Manga.app + HoloManga-MacAppStore.pkg
#                                         (Mac App Store App Sandbox build, bundle ID app.holocollab.manga)
set -euo pipefail
os=${1:-linux}
appstore=${HOLO_APPSTORE:-0}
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
    export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-12.0}"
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
    if [ "$appstore" = "1" ]; then
        build=(cargo build -q --release -p holo-desktop --features appstore)
        out=$root/dist/appstore/holo-manga-macos-arm64
        mkdir -p "$root/dist/appstore"
    else
        build=(cargo build -q --release -p holo-desktop)
        out=$root/dist/holo-manga-macos-arm64
    fi
    exe=holo-desktop
    ;;
*) echo "say linux, windows or macos" >&2; exit 1 ;;
esac

if [ "$os" = macos ] && [ "$appstore" = "1" ]; then
    echo "== Mac App Store build (no embedded zip; helpers live pre-signed in Contents/Helpers)"
    (cd "$root" && HOLO_BUNDLE="" "${build[@]}")
else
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
fi
cp "$target_dir/$exe" "$out"
# The finished program must really hold the tracker table the secrets file promised.
if [ "$appstore" = "1" ]; then
    HOLO_ALLOW_MISSING_TRACKERS="${HOLO_ALLOW_MISSING_TRACKERS:-comick}" bash "$root/tools/check-tracker-table.sh" --platform desktop "$out" || { rm -f "$out"; exit 1; }
else
    bash "$root/tools/check-tracker-table.sh" --platform desktop "$out" || { rm -f "$out"; exit 1; }
fi
du -h "$out" | cut -f1 | sed "s#^#$out: #"

if [ "$os" = macos ]; then
    raw_ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
    num_ver=$(printf '%s' "$raw_ver" | sed -E 's/^([0-9]+(\.[0-9]+){0,2}).*/\1/')
    if [ "$appstore" = "1" ]; then
        echo "== Holo Manga.app (Mac App Store / App Sandbox)"
        short_ver=${HOLO_VERSION:-$num_ver}
        build_ver=${HOLO_BUILD_NUMBER:-1}
        bundle_id=${MACOS_BUNDLE_ID:-app.holocollab.manga}
        app="$root/dist/appstore/Holo Manga.app"
    else
        echo "== Holo Manga.app and the disk image"
        short_ver=${HOLO_VERSION:-$raw_ver}
        build_ver=${HOLO_BUILD_NUMBER:-$raw_ver}
        bundle_id=${MACOS_BUNDLE_ID:-dev.mangareader.holo}
        app="$root/dist/Holo Manga.app"
    fi
    rm -rf "$app" && mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Helpers" "$app/Contents/Resources"
    cp "$out" "$app/Contents/MacOS/holo-desktop"
    cp "$ff_dylib" "$app/Contents/Frameworks/libholo_ffmpeg.dylib"
    cp "$root/target/release/holo-browser" "$app/Contents/Helpers/holo-browser"
    if [ -f "$root/desktop/macos/PrivacyInfo.xcprivacy" ]; then
        cp "$root/desktop/macos/PrivacyInfo.xcprivacy" "$app/Contents/Resources/PrivacyInfo.xcprivacy"
    fi
    icon_partial=""
    if xcrun --find actool >/dev/null 2>&1 && [ -d "$root/desktop/macos/Assets.xcassets" ]; then
        icon_partial="$stage/icon-partial.plist"
        xcrun actool "$root/desktop/macos/Assets.xcassets" \
            --compile "$app/Contents/Resources" \
            --platform macosx \
            --minimum-deployment-target "$MACOSX_DEPLOYMENT_TARGET" \
            --app-icon AppIcon \
            --output-partial-info-plist "$icon_partial" >/dev/null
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
    <key>CFBundleIdentifier</key><string>$bundle_id</string>
    <key>CFBundleExecutable</key><string>holo-desktop</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundleIconName</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$short_ver</string>
    <key>CFBundleVersion</key><string>$build_ver</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>ITSAppUsesNonExemptEncryption</key><false/>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.entertainment</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSHumanReadableCopyright</key><string>Copyright © 2026 Holo Collab. All rights reserved.</string>
    <key>NSLocalNetworkUsageDescription</key><string>Transfer your library with another device on your local Wi-Fi network.</string>
    <key>NSBluetoothAlwaysUsageDescription</key><string>Discover and transfer your library securely to a nearby Holo Manga device over Bluetooth.</string>
    <key>CFBundleURLTypes</key>
    <array>
        <dict>
            <key>CFBundleURLName</key><string>Tracker sign-in</string>
            <key>CFBundleURLSchemes</key><array><string>holomanga</string></array>
        </dict>
    </array>
</dict>
</plist>
EOF
    python3 - "$app/Contents/Info.plist" "$icon_partial" "$appstore" <<'PY'
import plistlib, subprocess, sys

info_path, partial_path, appstore = sys.argv[1:4]
with open(info_path, "rb") as f:
    info = plistlib.load(f)

if partial_path:
    try:
        with open(partial_path, "rb") as f:
            partial = plistlib.load(f)
        for k, v in partial.items():
            info[k] = v
    except Exception:
        pass

if appstore == "1":
    def run_out(cmd):
        try:
            return subprocess.check_output(cmd, stderr=subprocess.DEVNULL).decode().strip()
        except Exception:
            return ""
    sdk_ver = run_out(["xcrun", "--sdk", "macosx", "--show-sdk-version"])
    sdk_build = run_out(["xcrun", "--sdk", "macosx", "--show-sdk-build-version"])
    xcode_out = run_out(["xcodebuild", "-version"]).splitlines()
    xcode_ver = xcode_out[0].split()[-1] if xcode_out else ""
    xcode_build = xcode_out[1].split()[-1] if len(xcode_out) > 1 else ""
    info["DTCompiler"] = "com.apple.compilers.llvm.clang.1_0"
    info["DTPlatformName"] = "macosx"
    if sdk_ver:
        info["DTPlatformVersion"] = sdk_ver
        info["DTSDKName"] = f"macosx{sdk_ver}"
    if sdk_build:
        info["DTPlatformBuild"] = sdk_build
        info["DTSDKBuild"] = sdk_build
    if xcode_ver:
        parts = (xcode_ver.split(".") + ["0", "0"])[:2]
        info["DTXcode"] = f"{int(parts[0]):02d}{int(parts[1]):02d}"
    if xcode_build:
        info["DTXcodeBuild"] = xcode_build

with open(info_path, "wb") as f:
    plistlib.dump(info, f, fmt=plistlib.FMT_XML)
PY
    [ -n "$icon_partial" ] && rm -f "$icon_partial"
    if command -v plutil >/dev/null 2>&1; then
        plutil -lint "$app/Contents/Info.plist" >/dev/null
        [ -f "$app/Contents/Resources/PrivacyInfo.xcprivacy" ] && plutil -lint "$app/Contents/Resources/PrivacyInfo.xcprivacy" >/dev/null
    fi
    if [ "$appstore" = "1" ]; then
        echo "== Mac App Store binary compliance scan ($app/Contents/MacOS/holo-desktop)"
        for forbidden in PrivateFrameworks JSContextGroupSetExecutionTimeLimit CGSSetWindowBackgroundBlurRadius CGSMainConnectionID rquickjs holo-torrentio allporncomic index-adult.json; do
            if strings "$app/Contents/MacOS/holo-desktop" | grep -qF "$forbidden"; then
                echo "ERROR: Mac App Store binary contains forbidden string: $forbidden" >&2
                exit 1
            fi
        done
        for bin in "$app/Contents/MacOS/holo-desktop" "$app/Contents/Helpers/holo-browser"; do
            if nm -u "$bin" 2>/dev/null | grep -qE "CGSSetWindowBackgroundBlurRadius|CGSMainConnectionID"; then
                echo "ERROR: Mac App Store binary links private CoreGraphics API: $bin" >&2
                exit 1
            fi
        done
        echo "Mac App Store static scan: CLEAN"
        main_ent="$root/desktop/macos/HoloManga.entitlements"
        if [ -n "${MACOS_PROVISION_PROFILE:-}" ] && [ -f "$MACOS_PROVISION_PROFILE" ]; then
            cp "$MACOS_PROVISION_PROFILE" "$app/Contents/embedded.provisionprofile"
            main_ent="$stage/HoloManga.signed.entitlements"
            python3 - "$root/desktop/macos/HoloManga.entitlements" "$MACOS_PROVISION_PROFILE" "$main_ent" <<'PY'
import plistlib, subprocess, sys

base_path, prof_path, out_path = sys.argv[1:4]
with open(base_path, "rb") as f:
    ent = plistlib.load(f)
cms = subprocess.check_output(["security", "cms", "-D", "-i", prof_path], stderr=subprocess.DEVNULL)
prof = plistlib.loads(cms)
pent = prof.get("Entitlements", {})
for k in ("com.apple.application-identifier", "com.apple.developer.team-identifier"):
    if k in pent:
        ent[k] = pent[k]
with open(out_path, "wb") as f:
    plistlib.dump(ent, f, fmt=plistlib.FMT_XML)
PY
            plutil -lint "$main_ent" >/dev/null
        fi
        sign_id=${APPLE_SIGN_IDENTITY:--}
        sign_opts=()
        if [ "$sign_id" != "-" ]; then
            # Omit --options runtime on Mac App Store App Sandbox builds so Apple JavaScriptCore
            # does not hit Hardened Runtime MAP_JIT restrictions.
            sign_opts=(--timestamp)
        fi
        # Strip extended attributes (e.g. com.apple.quarantine on downloaded provisioning profiles)
        # before signing; Apple rejects macOS packages containing quarantine xattrs (ITMS-91109).
        xattr -cr "$app" 2>/dev/null || true
        # Sign inside-out: Frameworks -> Helpers (sandbox inherit) -> Main app (App Sandbox).
        codesign --force --sign "$sign_id" ${sign_opts[@]+"${sign_opts[@]}"} "$app/Contents/Frameworks/libholo_ffmpeg.dylib"
        codesign --force --sign "$sign_id" ${sign_opts[@]+"${sign_opts[@]}"} \
            --entitlements "$root/desktop/macos/HoloBrowser.entitlements" \
            "$app/Contents/Helpers/holo-browser"
        codesign --force --sign "$sign_id" ${sign_opts[@]+"${sign_opts[@]}"} \
            --entitlements "$main_ent" \
            "$app"
        codesign --verify --deep --strict "$app"
        pkg="$root/dist/appstore/HoloManga-MacAppStore.pkg"
        rm -f "$pkg"
        if [ -n "${MACOS_INSTALLER_IDENTITY:-}" ]; then
            productbuild --component "$app" /Applications --sign "$MACOS_INSTALLER_IDENTITY" "$pkg"
        else
            productbuild --component "$app" /Applications "$pkg"
        fi
        du -h "$pkg" | cut -f1 | sed "s#^#$pkg: #"
    else
        # An ad-hoc signature over the app (no Apple developer account): without one, a Mac
        # with Apple silicon calls a downloaded app "damaged". The libraries inside keep the
        # signatures their makers gave them.
        codesign --force --sign - "$app/Contents/Helpers/holo-browser"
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
fi
