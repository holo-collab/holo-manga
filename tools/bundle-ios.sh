#!/bin/bash
# Builds Holo Manga for iPhone as a hand-made app bundle (a Mac with Xcode and the Rust iOS targets).
#
#   tools/bundle-ios.sh sim [samples]     -> target/ios/sim/HoloManga.app  (for the Simulator)
#   tools/bundle-ios.sh device [samples]  -> target/ios/device/HoloManga.app (links only; not signed for a phone)
#   HOLO_APPSTORE=1 tools/bundle-ios.sh device -> App Store compliant bundle + .ipa (app.holocollab.manga)
#
# IOS_MIN        the lowest iOS version the app says it runs on (default 15.0, 16.0 for the phone build); also the target
#                the Rust code and the linker are built for.
# IOS_FONTS      a folder with Roboto-{Light,Regular,Medium,Bold}.ttf (and any wide-coverage font,
#                for Japanese) to pack beside the program: an app can't read the system's font files.
# IOS_BUNDLE_ID  the app's identifier (default dev.holomanga.ios.probe, or app.holocollab.manga when HOLO_APPSTORE=1).
# HOLO_APPSTORE  set to 1 for Apple App Store Connect submission (enables --features appstore, numeric versions,
#                PrivacyInfo.xcprivacy, DT* keys, binary static scan, and .ipa packaging).
# HOLO_VERSION   numeric CFBundleShortVersionString override (default: numeric prefix of Cargo.toml version).
# HOLO_BUILD_NUMBER  numeric CFBundleVersion (default: 1).
# APPLE_SIGN_IDENTITY  codesign identity for device/App Store signing (default: ad-hoc "-").
# IOS_PROVISION_PROFILE  path to .mobileprovision to embed as embedded.mobileprovision.
# HOLO_TRACKER_SECRETS  a file of tracker keys, read by the build as for the other platforms (see
#                crates/track/build.rs); without it the sites that need a key are not offered.
set -euo pipefail
kind=${1:-sim}
appstore=${HOLO_APPSTORE:-0}
feat_list=()
[ "${2:-}" = samples ] && feat_list+=(samples)
[ "$appstore" = "1" ] && feat_list+=(appstore)
features=()
if [ ${#feat_list[@]} -gt 0 ]; then
    IFS=, eval 'features=(--features "${feat_list[*]}")'
fi
# The phone build uses MetalFX (iOS 16 and later); the Simulator build stays at 15 (or 16 for App Store).
case $kind in device) min=${IOS_MIN:-16.0} ;; *) min=${IOS_MIN:-15.0} ;; esac
if [ "$appstore" = "1" ]; then
    id=${IOS_BUNDLE_ID:-app.holocollab.manga}
else
    id=${IOS_BUNDLE_ID:-dev.holomanga.ios.probe}
fi
root=$(cd "$(dirname "$0")/.." && pwd)
raw_ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
num_ver=$(printf '%s' "$raw_ver" | sed -E 's/^([0-9]+(\.[0-9]+){0,2}).*/\1/')
short_ver=${HOLO_VERSION:-$num_ver}
build_ver=${HOLO_BUILD_NUMBER:-1}
case $kind in
sim) triple=aarch64-apple-ios-sim; platform=iPhoneSimulator; sdk_platform=iphonesimulator ;;
device) triple=aarch64-apple-ios; platform=iPhoneOS; sdk_platform=iphoneos ;;
*) echo "sim or device" >&2; exit 2 ;;
esac
export IPHONEOS_DEPLOYMENT_TARGET=$min
# Ensure static LGPL holo-ffmpeg (+ libass CoreText) is built and fresh for primary holo-player Metal zero-copy.
# Unless HOLO_USE_LEGACY_MPV=1 is set, unset HOLO_MPV_DIR when static holo-ffmpeg is present so ld doesn't
# hit duplicate FFmpeg/libass symbols between legacy MPVKit xcframeworks and holo-ffmpeg.
ff_ios_root="${HOLO_FFMPEG_IOS_DIR:-$HOME/.cache/holo-bundle/ios-ffmpeg}"
case $kind in device) ff_slice=ios-arm64 ;; *) ff_slice=ios-arm64-sim ;; esac
ff_ios_dir="$ff_ios_root/$ff_slice"
if [ "${HOLO_USE_LEGACY_MPV:-0}" != "1" ] && [ "${HOLO_SKIP_IOS_FFMPEG:-0}" != "1" ]; then
    ff_stale=0
    if [ ! -f "$ff_ios_dir/libholo_ffmpeg.a" ] || [ "$root/tools/build-ios-ffmpeg.sh" -nt "$ff_ios_dir/libholo_ffmpeg.a" ]; then
        ff_stale=1
    else
        for f in "$root/tools/windows-ffmpeg/holo_ff.c" "$root/tools/windows-ffmpeg/holo_ff.h"; do
            if [ -f "$f" ] && [ "$f" -nt "$ff_ios_dir/libholo_ffmpeg.a" ]; then
                ff_stale=1
                break
            fi
        done
    fi
    if [ "$ff_stale" -eq 1 ]; then
        echo "== updating static iOS holo-ffmpeg ($kind)"
        bash "$root/tools/build-ios-ffmpeg.sh" "$kind" "$ff_ios_root"
    fi
    if [ -f "$ff_ios_dir/libholo_ffmpeg.a" ]; then
        export HOLO_FFMPEG_IOS_DIR="$ff_ios_root"
        unset HOLO_MPV_DIR
    fi
fi
if [ -n "${HOLO_TRACKER_SECRETS:-}" ] && [ -f "$HOLO_TRACKER_SECRETS" ]; then echo "tracker keys: given"; else echo "tracker keys: none (only the sites that need no key are offered)"; fi
(cd "$root" && cargo build --release -p holo-ios --target $triple ${features[@]+"${features[@]}"})
if [ "$appstore" = "1" ]; then
    app=$root/target/ios/$kind-appstore/HoloManga.app
else
    app=$root/target/ios/$kind/HoloManga.app
fi
rm -rf "$app" && mkdir -p "$app"
cp "$root/target/$triple/release/holo-ios" "$app/holo-ios"
# The open-source licences page, shown in the app's web view (use desktop/Apple-clean licenses, never Android's).
cp "$root/crates/desktop/assets/licenses.html" "$app/licenses.html"
# Apple Privacy Manifest (ITMS-91053).
if [ -f "$root/ios/PrivacyInfo.xcprivacy" ]; then
    cp "$root/ios/PrivacyInfo.xcprivacy" "$app/PrivacyInfo.xcprivacy"
fi
# Only pack cacert.pem when libmpv uses GnuTLS (stock MPVKit); slim builds use Apple SecureTransport.
if [ -n "${HOLO_MPV_DIR:-}" ] && [ ! -f "$HOLO_MPV_DIR/SLIM_APPLE_TLS" ] && [ -f "$HOLO_MPV_DIR/../cacert.pem" ]; then
    cp "$HOLO_MPV_DIR/../cacert.pem" "$app/cacert.pem"
fi
if [ -n "${IOS_FONTS:-}" ]; then
    mkdir -p "$app/fonts"
    cp "$IOS_FONTS"/*.ttf "$IOS_FONTS"/*.otf "$app/fonts/" 2>/dev/null || true
fi
icon_partial=""
if xcrun --find actool >/dev/null 2>&1 && [ -d "$root/ios/Assets.xcassets" ]; then
    icon_partial="$app/.icon-partial.plist"
    xcrun actool "$root/ios/Assets.xcassets" \
        --compile "$app" \
        --platform "$sdk_platform" \
        --minimum-deployment-target "$min" \
        --app-icon AppIcon \
        --output-partial-info-plist "$icon_partial" >/dev/null
fi
comick_url_entry=""
if [ "$appstore" != "1" ]; then
    comick_url_entry='<dict><key>CFBundleURLName</key><string>Comick sign-in</string><key>CFBundleURLSchemes</key><array><string>dev.mangareader.app</string></array></dict>'
fi
cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>holo-ios</string>
<key>CFBundleIdentifier</key><string>$id</string>
<key>CFBundleName</key><string>Holo Manga</string>
<key>CFBundleDisplayName</key><string>Holo Manga</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$short_ver</string>
<key>CFBundleVersion</key><string>$build_ver</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>ITSAppUsesNonExemptEncryption</key><false/>
<key>CFBundleIcons</key><dict><key>CFBundlePrimaryIcon</key><dict><key>CFBundleIconFiles</key><array><string>AppIcon60x60</string></array><key>CFBundleIconName</key><string>AppIcon</string></dict></dict>
<key>CFBundleIcons~ipad</key><dict><key>CFBundlePrimaryIcon</key><dict><key>CFBundleIconFiles</key><array><string>AppIcon60x60</string><string>AppIcon76x76</string></array><key>CFBundleIconName</key><string>AppIcon</string></dict></dict>
<key>CFBundleSupportedPlatforms</key><array><string>$platform</string></array>
<key>MinimumOSVersion</key><string>$min</string>
<key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UIRequiredDeviceCapabilities</key><array><string>arm64</string></array>
<key>UILaunchScreen</key><dict/>
<key>UISupportedInterfaceOrientations</key><array><string>UIInterfaceOrientationPortrait</string><string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string></array>
<key>UISupportedInterfaceOrientations~ipad</key><array><string>UIInterfaceOrientationPortrait</string><string>UIInterfaceOrientationPortraitUpsideDown</string><string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string></array>
<key>UIStatusBarStyle</key><string>UIStatusBarStyleDefault</string>
<key>UIApplicationSupportsIndirectInputEvents</key><true/>
<key>CADisableMinimumFrameDurationOnPhone</key><true/>
<key>UIFileSharingEnabled</key><true/>
<key>UIBackgroundModes</key><array><string>processing</string><string>fetch</string></array>
<key>BGTaskSchedulerPermittedIdentifiers</key><array><string>$id.update</string><string>$id.backup</string><string>$id.refresh</string><string>$id.update.continue.*</string></array>
<key>NSSupportsLiveActivities</key><true/>
<key>NSFaceIDUsageDescription</key><string>Unlock your private library with Face ID.</string>
<key>NSCameraUsageDescription</key><string>Scan a QR code to transfer your library to another device on your local network.</string>
<key>NSLocalNetworkUsageDescription</key><string>Transfer your library with another device on your local Wi-Fi network.</string>
<key>NSBluetoothAlwaysUsageDescription</key><string>Discover and transfer your library securely to a nearby Holo Manga device over Bluetooth.</string>
<key>NSPhotoLibraryAddUsageDescription</key><string>Save manga pages to your photo library.</string>
<key>LSSupportsOpeningDocumentsInPlace</key><true/>
<key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoads</key><true/><key>NSAllowsArbitraryLoadsForMedia</key><true/></dict>
<key>CFBundleURLTypes</key><array>
<dict><key>CFBundleURLName</key><string>Holo Manga</string><key>CFBundleURLSchemes</key><array><string>holomanga</string></array></dict>
$comick_url_entry
</array>
<key>UIApplicationSceneManifest</key><dict>
<key>UIApplicationSupportsMultipleScenes</key><false/>
<key>UISceneConfigurations</key><dict>
<key>UIWindowSceneSessionRoleApplication</key><array><dict>
<key>UISceneConfigurationName</key><string>Default</string>
<key>UISceneDelegateClassName</key><string>HoloSceneDelegate</string>
</dict></array>
</dict>
</dict>
</dict></plist>
PLIST
# Merge actool's generated icon plist keys and Xcode DT* toolchain metadata for App Store validation.
python3 - "$app/Info.plist" "$icon_partial" "$appstore" "$sdk_platform" <<'PY'
import plistlib, subprocess, sys

info_path, partial_path, appstore, sdk_platform = sys.argv[1:5]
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
    sdk_ver = run_out(["xcrun", "--sdk", sdk_platform, "--show-sdk-version"])
    sdk_build = run_out(["xcrun", "--sdk", sdk_platform, "--show-sdk-build-version"])
    xcode_out = run_out(["xcodebuild", "-version"]).splitlines()
    xcode_ver = xcode_out[0].split()[-1] if xcode_out else ""
    xcode_build = xcode_out[1].split()[-1] if len(xcode_out) > 1 else ""
    info["DTCompiler"] = "com.apple.compilers.llvm.clang.1_0"
    info["DTPlatformName"] = sdk_platform
    if sdk_ver:
        info["DTPlatformVersion"] = sdk_ver
        info["DTSDKName"] = f"{sdk_platform}{sdk_ver}"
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
# iOS reads permission prompts in the device language, independently of the app picker.
python3 "$root/tools/ios-permissions.py" "$app" "$root/translations"
# Build & embed the ActivityKit Live Activity WidgetKit extension (PlugIns/HoloLiveActivity.appex).
# For App Store builds, only embed when IOS_WIDGET_PROVISION_PROFILE is supplied so builds without
# a dedicated widget profile continue to succeed.
build_la=0
if [ -d "$root/ios/LiveActivity" ]; then
    if [ "$appstore" != "1" ] || { [ -n "${IOS_WIDGET_PROVISION_PROFILE:-}" ] && [ -f "$IOS_WIDGET_PROVISION_PROFILE" ]; }; then
        build_la=1
    fi
fi
if [ "$build_la" = "1" ]; then
    echo "== building HoloLiveActivity.appex ($sdk_platform)"
    sdk_path=$(xcrun --sdk "$sdk_platform" --show-sdk-path)
    case $kind in
        sim) swift_target="arm64-apple-ios16.1-simulator" ;;
        device) swift_target="arm64-apple-ios16.1" ;;
    esac
    ext_dir="$app/PlugIns/HoloLiveActivity.appex"
    ext_tmp=$(mktemp -d "${TMPDIR:-/tmp}/HoloLiveActivity.XXXXXX")
    mkdir -p "$ext_dir"
    xcrun swiftc -O -target "$swift_target" -sdk "$sdk_path" \
        -application-extension \
        -module-name HoloAiringShared \
        -emit-module -emit-object -parse-as-library \
        -emit-module-path "$ext_tmp/HoloAiringShared.swiftmodule" \
        "$root/ios/LiveActivity/HoloAiringAttributes.swift" \
        -o "$ext_tmp/HoloAiringAttributes.o"
    xcrun swiftc -O -target "$swift_target" -sdk "$sdk_path" \
        -application-extension \
        -module-name HoloLiveActivity \
        -I "$ext_tmp" \
        -parse-as-library \
        "$root/ios/LiveActivity/HoloLiveActivityWidget.swift" \
        "$ext_tmp/HoloAiringAttributes.o" \
        -framework SwiftUI -framework WidgetKit -framework ActivityKit \
        -Xlinker -rpath -Xlinker /usr/lib/swift \
        -Xlinker -rpath -Xlinker @executable_path/Frameworks \
        -Xlinker -rpath -Xlinker @executable_path/../../Frameworks \
        -o "$ext_dir/HoloLiveActivity"
    rm -rf "$ext_tmp"
    cat > "$ext_dir/Info.plist" <<EXTPLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleDevelopmentRegion</key><string>en</string>
<key>CFBundleDisplayName</key><string>Holo Live Activity</string>
<key>CFBundleExecutable</key><string>HoloLiveActivity</string>
<key>CFBundleIdentifier</key><string>$id.liveactivity</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundleName</key><string>HoloLiveActivity</string>
<key>CFBundlePackageType</key><string>XPC!</string>
<key>CFBundleShortVersionString</key><string>$short_ver</string>
<key>CFBundleSupportedPlatforms</key><array><string>$platform</string></array>
<key>CFBundleVersion</key><string>$build_ver</string>
<key>MinimumOSVersion</key><string>16.1</string>
<key>NSExtension</key><dict><key>NSExtensionPointIdentifier</key><string>com.apple.widgetkit-extension</string></dict>
</dict></plist>
EXTPLIST
    command -v plutil >/dev/null 2>&1 && plutil -lint "$ext_dir/Info.plist" >/dev/null
fi
# What an LGPL relink needs, kept beside the build output (never in git): the static libraries this build linked,
# their checksums, the certificate list, and how to build the app again with a changed copy of any of them.
if [ -n "${HOLO_FFMPEG_IOS_DIR:-}" ] && [ -f "$ff_ios_dir/libholo_ffmpeg.a" ]; then
    kit="$(dirname "$app")/relink-kit"
    rm -rf "$kit" && mkdir -p "$kit/libraries/$ff_slice"
    cp "$ff_ios_dir"/*.a "$kit/libraries/$ff_slice/"
    (cd "$kit" && find libraries -type f | sort | xargs shasum -a 256 > checksums.txt)
    cat > "$kit/HOW-TO-RELINK.txt" <<'HOWTO'
Relinking the video engine's LGPL libraries (iOS)
=================================================
The iPhone app links these LGPL/open-source libraries statically (built via tools/build-ios-ffmpeg.sh):
FFmpeg 7.1.1 (with Apple SecureTransport and VideoToolbox), libass 0.17.3 (Apple CoreText),
harfbuzz, freetype, and fribidi.

To build the app with your own changed copy of any of them:
 1. Replace the static library inside ./libraries/ios-arm64/*.a with your own arm64 iOS archive,
    or rebuild from source with `bash tools/build-ios-ffmpeg.sh device`.
 2. Get the app's source (the same tree this build was made from) and, on a Mac with Xcode and
    the Rust iOS targets, run:
        HOLO_FFMPEG_IOS_DIR=/full/path/to/this/relink-kit/libraries HOLO_SKIP_IOS_FFMPEG=1 tools/bundle-ios.sh device
 3. checksums.txt lists the exact files this build used.
HOWTO
    echo "relink kit: $kit"
elif [ -n "${HOLO_MPV_DIR:-}" ] && [ -d "$HOLO_MPV_DIR" ]; then
    kit="$(dirname "$app")/relink-kit"
    rm -rf "$kit" && mkdir -p "$kit"
    cp -R "$HOLO_MPV_DIR" "$kit/libraries"
    [ ! -f "$HOLO_MPV_DIR/SLIM_APPLE_TLS" ] && [ -f "$HOLO_MPV_DIR/../cacert.pem" ] && cp "$HOLO_MPV_DIR/../cacert.pem" "$kit/cacert.pem"
    (cd "$kit" && find libraries -type f | sort | xargs shasum -a 256 > checksums.txt)
    if [ -f "$HOLO_MPV_DIR/SLIM_APPLE_TLS" ]; then
        cat > "$kit/HOW-TO-RELINK.txt" <<'HOWTO'
Relinking the fallback player's libraries (LGPL)
================================================
The iPhone app links these LGPL/open-source libraries statically (built via tools/build-ios-mpv.sh):
mpv 0.40.0, FFmpeg 7.1.1 (with Apple SecureTransport and VideoToolbox), dav1d 1.5.1, libplacebo 7.349.0
(OpenGL ES only), libass 0.17.3 (Apple CoreText), harfbuzz 10.1.0, freetype 2.13.3, and fribidi 1.0.16.

To build the app with your own changed copy of any of them:
 1. Replace the static library inside ./libraries/ (Libmpv.xcframework or SlimLibs/ios-arm64/*.a) with
    your own arm64 iOS archive, or rebuild from source with `bash tools/build-ios-mpv.sh`.
 2. Get the app's source (the same tree this build was made from) and, on a Mac with Xcode and the Rust iOS targets, run
        HOLO_MPV_DIR=/full/path/to/this/relink-kit/libraries tools/bundle-ios.sh device
 3. checksums.txt lists the exact files this build used, so you can see which ones you changed.
HOWTO
    else
        cat > "$kit/HOW-TO-RELINK.txt" <<'HOWTO'
Relinking the fallback player's libraries (LGPL)
================================================
The iPhone app links these libraries statically: mpv 0.41.0, FFmpeg n9.0.2, libplacebo, GnuTLS, Nettle, GMP and the
others listed in the app's licenses page, all from MPVKit 1.1.0-n9.0.2 (the LGPL variant, https://github.com/mpvkit/MPVKit).
Their sources are the upstream projects at the versions on that page; MPVKit's build scripts are in its repository.

To build the app with your own changed copy of one of them:
 1. Replace the static library inside ./libraries/<Name>.xcframework/ios-arm64/<Name>.framework/<Name> (it is an
    `ar` archive) with your own build for arm64 iOS. Keep the folder layout.
 2. Get the app's source (the same tree this build was made from) and, on a Mac with Xcode and the Rust iOS targets, run
        HOLO_MPV_DIR=/full/path/to/this/relink-kit/libraries IOS_FONTS=<fonts folder> tools/bundle-ios.sh device
    The build links the app against that folder.
 3. checksums.txt lists the files this build used, so you can see which ones you changed.
cacert.pem is the certificate list the player trusts for https; replace it with your own and rebuild the same way.
HOWTO
    fi
    echo "relink kit: $kit"
fi
if command -v plutil >/dev/null 2>&1; then
    plutil -lint "$app/Info.plist" >/dev/null
    [ -f "$app/PrivacyInfo.xcprivacy" ] && plutil -lint "$app/PrivacyInfo.xcprivacy" >/dev/null
fi
if [ "$appstore" = "1" ]; then
    echo "== App Store binary compliance scan ($app/holo-ios)"
    for forbidden in PrivateFrameworks JSContextGroupSetExecutionTimeLimit AVURLAssetHTTPHeaderFieldsKey holo-torrentio allporncomic index-adult.json; do
        if strings "$app/holo-ios" | grep -qF "$forbidden"; then
            echo "ERROR: App Store binary contains forbidden string: $forbidden" >&2
            exit 1
        fi
    done
    echo "App Store static scan: CLEAN"
fi
if [ -n "${IOS_PROVISION_PROFILE:-}" ] && [ -f "$IOS_PROVISION_PROFILE" ]; then
    cp "$IOS_PROVISION_PROFILE" "$app/embedded.mobileprovision"
fi
xattr -cr "$app" 2>/dev/null || true
sign_id=${APPLE_SIGN_IDENTITY:--}
if [ "$sign_id" != "-" ] && [ -f "$root/ios/HoloManga.entitlements" ]; then
    ios_ent="$root/ios/HoloManga.entitlements"
    tmp_ent=""
    if [ -n "${IOS_PROVISION_PROFILE:-}" ] && [ -f "$IOS_PROVISION_PROFILE" ]; then
        tmp_ent=$(mktemp "${TMPDIR:-/tmp}/HoloManga.ios.entitlements.XXXXXX")
        python3 - "$root/ios/HoloManga.entitlements" "$IOS_PROVISION_PROFILE" "$tmp_ent" <<'PY'
import plistlib, subprocess, sys

base_path, prof_path, out_path = sys.argv[1:4]
with open(base_path, "rb") as f:
    ent = plistlib.load(f)
cms = subprocess.check_output(["security", "cms", "-D", "-i", prof_path], stderr=subprocess.DEVNULL)
prof = plistlib.loads(cms)
pent = prof.get("Entitlements", {})
# Copy concrete signing entitlements from the provisioning profile. Never copy the
# profile's wildcard `keychain-access-groups` (e.g. `TEAMID.*`, `com.apple.token`):
# Xcode omits it when Keychain Sharing is unused so securityd binds items stably to
# `application-identifier` across TestFlight and App Store updates.
for k in ("application-identifier", "com.apple.developer.team-identifier", "beta-reports-active", "get-task-allow"):
    if k in pent:
        ent[k] = pent[k]
with open(out_path, "wb") as f:
    plistlib.dump(ent, f, fmt=plistlib.FMT_XML)
PY
        command -v plutil >/dev/null 2>&1 && plutil -lint "$tmp_ent" >/dev/null
        ios_ent="$tmp_ent"
    fi
    if [ -d "$app/PlugIns/HoloLiveActivity.appex" ] && [ -n "${IOS_WIDGET_PROVISION_PROFILE:-}" ] && [ -f "$IOS_WIDGET_PROVISION_PROFILE" ]; then
        ext_app="$app/PlugIns/HoloLiveActivity.appex"
        cp "$IOS_WIDGET_PROVISION_PROFILE" "$ext_app/embedded.mobileprovision"
        ext_ent=$(mktemp "${TMPDIR:-/tmp}/HoloLiveActivity.entitlements.XXXXXX")
        python3 - "$IOS_WIDGET_PROVISION_PROFILE" "$ext_ent" <<'PY'
import plistlib, subprocess, sys
cms = subprocess.check_output(["security", "cms", "-D", "-i", sys.argv[1]], stderr=subprocess.DEVNULL)
pent = plistlib.loads(cms).get("Entitlements", {})
out = {k: pent[k] for k in ("application-identifier", "com.apple.developer.team-identifier", "beta-reports-active", "get-task-allow") if k in pent}
with open(sys.argv[2], "wb") as f:
    plistlib.dump(out, f, fmt=plistlib.FMT_XML)
PY
        codesign --force --sign "$sign_id" --entitlements "$ext_ent" --timestamp=none "$ext_app"
        rm -f "$ext_ent"
    fi
    codesign --force --sign "$sign_id" --entitlements "$ios_ent" --timestamp=none "$app"
    [ -n "$tmp_ent" ] && rm -f "$tmp_ent"
else
    # No signing identity: an ad-hoc signature is all the Simulator needs.
    [ -d "$app/PlugIns/HoloLiveActivity.appex" ] && codesign --force --sign - "$app/PlugIns/HoloLiveActivity.appex" >/dev/null 2>&1 || true
    codesign --force --sign - "$app" >/dev/null 2>&1 || true
fi
if [ "$appstore" = "1" ] && [ "$kind" = "device" ]; then
    ipa_dir=$(mktemp -d)
    mkdir -p "$ipa_dir/Payload"
    cp -R "$app" "$ipa_dir/Payload/HoloManga.app"
    ipa="$root/target/ios/$kind-appstore/HoloManga-AppStore.ipa"
    rm -f "$ipa"
    (cd "$ipa_dir" && zip -qr "$ipa" Payload)
    rm -rf "$ipa_dir"
    echo "ipa: $ipa"
fi
echo "$app"
