#!/bin/bash
# Builds Holo Manga for iPhone as a hand-made app bundle (a Mac with Xcode and the Rust iOS targets).
#
#   tools/bundle-ios.sh sim [samples]     -> target/ios/sim/HoloManga.app  (for the Simulator)
#   tools/bundle-ios.sh device [samples]  -> target/ios/device/HoloManga.app (links only; not signed for a phone)
#
# IOS_MIN        the lowest iOS version the app says it runs on (default 15.0, 16.0 for the phone build); also the target
#                the Rust code and the linker are built for.
# IOS_FONTS      a folder with Roboto-{Light,Regular,Medium,Bold}.ttf (and any wide-coverage font,
#                for Japanese) to pack beside the program: an app can't read the system's font files.
# IOS_BUNDLE_ID  the app's identifier (default dev.holomanga.ios.probe).
# HOLO_TRACKER_SECRETS  a file of tracker keys, read by the build as for the other platforms (see
#                crates/track/build.rs); without it the sites that need a key are not offered.
set -euo pipefail
kind=${1:-sim}
features=()
[ "${2:-}" = samples ] && features=(--features samples)
# The phone build uses MetalFX (iOS 16 and later); the Simulator build stays at 15.
case $kind in device) min=${IOS_MIN:-16.0} ;; *) min=${IOS_MIN:-15.0} ;; esac
id=${IOS_BUNDLE_ID:-dev.holomanga.ios.probe}
root=$(cd "$(dirname "$0")/.." && pwd)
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
app=$root/target/ios/$kind/HoloManga.app
rm -rf "$app" && mkdir -p "$app"
cp "$root/target/$triple/release/holo-ios" "$app/holo-ios"
# The open-source licences page, shown in the app's web view.
cp "$root/android/app/src/main/assets/licenses.html" "$app/licenses.html"
# Only pack cacert.pem when libmpv uses GnuTLS (stock MPVKit); slim builds use Apple SecureTransport.
if [ -n "${HOLO_MPV_DIR:-}" ] && [ ! -f "$HOLO_MPV_DIR/SLIM_APPLE_TLS" ] && [ -f "$HOLO_MPV_DIR/../cacert.pem" ]; then
    cp "$HOLO_MPV_DIR/../cacert.pem" "$app/cacert.pem"
fi
if [ -n "${IOS_FONTS:-}" ]; then
    mkdir -p "$app/fonts"
    cp "$IOS_FONTS"/*.ttf "$IOS_FONTS"/*.otf "$app/fonts/" 2>/dev/null || true
fi
if xcrun --find actool >/dev/null 2>&1 && [ -d "$root/ios/Assets.xcassets" ]; then
    xcrun actool "$root/ios/Assets.xcassets" \
        --compile "$app" \
        --platform "$sdk_platform" \
        --minimum-deployment-target "$min" \
        --app-icon AppIcon \
        --output-partial-info-plist "$app/.icon-partial.plist" >/dev/null
    rm -f "$app/.icon-partial.plist"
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
<key>CFBundleShortVersionString</key><string>0.0.2-beta</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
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
<key>UIBackgroundModes</key><array><string>processing</string></array>
<key>BGTaskSchedulerPermittedIdentifiers</key><array><string>$id.update</string><string>$id.backup</string></array>
<key>NSFaceIDUsageDescription</key><string>Unlock your private library with Face ID.</string>
<key>NSCameraUsageDescription</key><string>Scan a QR code to transfer your library to another device on your local network.</string>
<key>NSLocalNetworkUsageDescription</key><string>Transfer your library with another device on your local Wi-Fi network.</string>
<key>NSBluetoothAlwaysUsageDescription</key><string>Discover and transfer your library securely to a nearby Holo Manga device over Bluetooth.</string>
<key>NSPhotoLibraryAddUsageDescription</key><string>Save manga pages to your photo library.</string>
<key>LSSupportsOpeningDocumentsInPlace</key><true/>
<key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoads</key><true/><key>NSAllowsArbitraryLoadsForMedia</key><true/></dict>
<key>CFBundleURLTypes</key><array>
<dict><key>CFBundleURLName</key><string>Tracker sign-in</string><key>CFBundleURLSchemes</key><array><string>holomanga</string></array></dict>
<dict><key>CFBundleURLName</key><string>Comick sign-in</string><key>CFBundleURLSchemes</key><array><string>dev.mangareader.app</string></array></dict>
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
# iOS reads permission prompts in the device language, independently of the app picker.
python3 "$root/tools/ios-permissions.py" "$app" "$root/translations"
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
# No signing identity: an ad-hoc signature is all the Simulator needs.
codesign --force --sign - "$app" >/dev/null 2>&1 || true
echo "$app"
