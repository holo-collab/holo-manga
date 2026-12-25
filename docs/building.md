[← Back to README](../README.md)

# Building from Source

## Prerequisites

- Rust toolchain (`edition = 2024`)
- **Desktop**: native C/C++ toolchain (`cargo-xwin` + `makensis` when cross-compiling Windows & NSIS setup installer)
- **Android**: `cargo-ndk`, Android SDK & NDK `28.2.13676358` (r28+ for 16 KB page-size alignment), JDK 17+, `aarch64-linux-android` (and `armv7-linux-androideabi` for 32-bit lite builds)
- **iOS / macOS**: macOS with Xcode command line tools and `aarch64-apple-ios` / `aarch64-apple-ios-sim` targets

## Desktop (Linux / Windows / macOS)

```sh
cargo test -p manga-core
cargo build -p holo-desktop --release

# Produce a self-contained platform bundle under dist/:
bash tools/bundle-desktop.sh linux    # linux | windows | macos
```

- **Windows Setup Installer**: `tools/windows-installer.nsi` builds the NSIS setup installer (`-setup.exe`), registering `holomanga://` URL handling and the self-update target.
- **Mac App Store**: Build with `--features appstore` (enables App Sandbox compliance, removes self-updater and bundled catalog shortcuts). Strip extended attributes (`xattr -cr`) before signing to avoid `ITMS-91109`.

## Android (`full` / `lite` / `play`)

```sh
# Full sideload APK (arm64-v8a, hybrid Mihon/Aniyomi APKs + JS extensions + AI):
cargo ndk -t arm64-v8a -P 26 -o android/app/src/main/jniLibs build --release -p manga-app
bash ./android/gradlew -p android assembleFullRelease

# Lite sideload APKs (arm64-v8a + armeabi-v7a, Android 6+, AI omitted):
cargo ndk -t arm64-v8a -P 24 -o android/app/src/lite/jniLibs build --release -p manga-app --features lite
cargo ndk -t armeabi-v7a -P 24 -o android/app/src/lite/jniLibs build --release -p manga-app --features lite
bash ./android/gradlew -p android assembleLiteArm64Release assembleLiteArmv7Release

# Google Play AAB (app.holocollab.manga, 16 KB aligned, R8 optimized shrinking, pure JS extensions):
bash tools/bundle-play.sh
```

Direct APKs are written under `android/app/build/outputs/apk/<flavor>/release/`; Play Store bundles (`app-play-release.aab`) are built and audited by `tools/bundle-play.sh` (and can be uploaded via `tools/upload-play.py`).

## iOS (Simulator / Physical Device / App Store)

```sh
# Simulator -> target/ios/sim/HoloManga.app
bash tools/bundle-ios.sh sim

# Physical iPhone/iPad (sideload) -> target/ios/device/HoloManga.app (links only; sign before installing)
HOLO_MPV_DIR="$HOME/holo-mpv/x" IOS_FONTS="$HOME/ios-holo-fonts" bash tools/bundle-ios.sh device

# App Store / TestFlight build: build with --features appstore and strip xattrs before codesign.
```

## Open-source Licenses Page

The in-app licenses page (**Settings → About → Open-source licenses**) is `android/app/src/main/assets/licenses.html`. Regenerate it after changing Rust or Android dependencies:

```sh
python3 tools/gen-licenses.py
```

It lists every Rust crate linked into the app, every Android/iOS library bundled, code adapted from Mihon and Aniyomi, and the bundled models, with their license texts.

## Related Developer Docs

- [Model Conversion Tools](../tools/convert-models/README.md)
- [Translation Model Conversion](../tools/convert-translate/README.md)
- [UI Translation Guide](../translations/README.md)
- [iOS Automation Scripts](../crates/ios/scripts/README.md)
