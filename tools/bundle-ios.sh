#!/bin/bash
# Builds Holo Manga for iPhone as a hand-made app bundle (a Mac with Xcode and the Rust iOS targets).
#
#   tools/bundle-ios.sh sim [samples]     -> target/ios/sim/HoloManga.app  (for the Simulator)
#   tools/bundle-ios.sh device [samples]  -> target/ios/device/HoloManga.app (links only; not signed for a phone)
#
# IOS_MIN        the lowest iOS version the app says it runs on (default 15.0); also the target
#                the Rust code and the linker are built for.
# IOS_FONTS      a folder with Roboto-{Light,Regular,Medium,Bold}.ttf (and any wide-coverage font,
#                for Japanese) to pack beside the program: an app can't read the system's font files.
# IOS_BUNDLE_ID  the app's identifier (default dev.holomanga.ios.probe).
set -euo pipefail
kind=${1:-sim}
features=()
[ "${2:-}" = samples ] && features=(--features samples)
min=${IOS_MIN:-15.0}
id=${IOS_BUNDLE_ID:-dev.holomanga.ios.probe}
root=$(cd "$(dirname "$0")/.." && pwd)
case $kind in
sim) triple=aarch64-apple-ios-sim; platform=iPhoneSimulator ;;
device) triple=aarch64-apple-ios; platform=iPhoneOS ;;
*) echo "sim or device" >&2; exit 2 ;;
esac
export IPHONEOS_DEPLOYMENT_TARGET=$min
(cd "$root" && cargo build --release -p holo-ios --target $triple ${features[@]+"${features[@]}"})
app=$root/target/ios/$kind/HoloManga.app
rm -rf "$app" && mkdir -p "$app"
cp "$root/target/$triple/release/holo-ios" "$app/holo-ios"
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
<key>UISupportedInterfaceOrientations</key><array><string>UIInterfaceOrientationPortrait</string></array>
<key>UIStatusBarStyle</key><string>UIStatusBarStyleDefault</string>
</dict></plist>
PLIST
# iOS 27 stops an app that was linked against the iOS 27 SDK and has no UIScene lifecycle
# (winit 0.30 has none): UIKit hits a runtime-issue trap right after launch. Until the iOS
# entry adopts scenes, the program says it was linked against an older SDK (IOS_SDK_STAMP).
stamp=${IOS_SDK_STAMP:-26.0}
if [ "$stamp" != none ]; then
    vt=$([ "$kind" = sim ] && echo iossim || echo ios)
    xcrun vtool -set-build-version $vt "$min" "$stamp" -replace -output "$app/holo-ios" "$app/holo-ios" >/dev/null 2>&1
fi
# No signing identity: an ad-hoc signature is all the Simulator needs.
codesign --force --sign - "$app" >/dev/null 2>&1 || true
echo "$app"
