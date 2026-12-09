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
sim) triple=aarch64-apple-ios-sim; platform=iPhoneSimulator ;;
device) triple=aarch64-apple-ios; platform=iPhoneOS ;;
*) echo "sim or device" >&2; exit 2 ;;
esac
export IPHONEOS_DEPLOYMENT_TARGET=$min
if [ -n "${HOLO_TRACKER_SECRETS:-}" ] && [ -f "$HOLO_TRACKER_SECRETS" ]; then echo "tracker keys: given"; else echo "tracker keys: none (only the sites that need no key are offered)"; fi
(cd "$root" && cargo build --release -p holo-ios --target $triple ${features[@]+"${features[@]}"})
app=$root/target/ios/$kind/HoloManga.app
rm -rf "$app" && mkdir -p "$app"
cp "$root/target/$triple/release/holo-ios" "$app/holo-ios"
# The open-source licences page, shown in the app's web view.
cp "$root/android/app/src/main/assets/licenses.html" "$app/licenses.html"
# The fallback player (libmpv) has no system certificate list on iOS: it reads the Mozilla bundle kept beside it.
if [ -n "${HOLO_MPV_DIR:-}" ] && [ -f "$HOLO_MPV_DIR/../cacert.pem" ]; then
    cp "$HOLO_MPV_DIR/../cacert.pem" "$app/cacert.pem"
fi
if [ -n "${IOS_FONTS:-}" ]; then
    mkdir -p "$app/fonts"
    cp "$IOS_FONTS"/*.ttf "$IOS_FONTS"/*.otf "$app/fonts/" 2>/dev/null || true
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
<key>CFBundleShortVersionString</key><string>0.6.1</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundleSupportedPlatforms</key><array><string>$platform</string></array>
<key>MinimumOSVersion</key><string>$min</string>
<key>UIDeviceFamily</key><array><integer>1</integer></array>
<key>UIRequiredDeviceCapabilities</key><array><string>arm64</string></array>
<key>UILaunchScreen</key><dict/>
<key>UISupportedInterfaceOrientations</key><array><string>UIInterfaceOrientationPortrait</string><string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string></array>
<key>UIStatusBarStyle</key><string>UIStatusBarStyleDefault</string>
<key>UIApplicationSupportsIndirectInputEvents</key><true/>
<key>CADisableMinimumFrameDurationOnPhone</key><true/>
<key>UIFileSharingEnabled</key><true/>
<key>UIBackgroundModes</key><array><string>processing</string></array>
<key>BGTaskSchedulerPermittedIdentifiers</key><array><string>$id.update</string><string>$id.backup</string></array>
<key>NSFaceIDUsageDescription</key><string>Unlock your private library with Face ID.</string>
<key>LSSupportsOpeningDocumentsInPlace</key><true/>
<key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoadsForMedia</key><true/></dict>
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
# No signing identity: an ad-hoc signature is all the Simulator needs.
codesign --force --sign - "$app" >/dev/null 2>&1 || true
echo "$app"
