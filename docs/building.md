[← Back to README](../README.md)

# Building from Source

## Prerequisites

- Rust toolchain (`edition = 2024`)
- **Desktop**: native C/C++ toolchain (`cargo-xwin` when cross-compiling Windows)
- **Android**: `cargo-ndk`, Android SDK & NDK `28.2.13676358`, JDK 17+, `aarch64-linux-android` (and `armv7-linux-androideabi` for 32-bit lite builds)
- **iOS**: macOS with Xcode command line tools and `aarch64-apple-ios` / `aarch64-apple-ios-sim` targets

## Desktop (Linux / Windows / macOS)

```sh
cargo test -p manga-core
cargo build -p holo-desktop --release
# Or produce a self-contained platform bundle under dist/:
bash tools/bundle-desktop.sh linux    # linux | windows | macos
```

## Android (`full` / `lite`)

```sh
# Full (arm64-v8a):
cargo ndk -t arm64-v8a -P 26 -o android/app/src/main/jniLibs build --release -p manga-app
bash ./android/gradlew -p android assembleFullRelease

# Lite (arm64-v8a + armeabi-v7a):
cargo ndk -t arm64-v8a -P 24 -o android/app/src/lite/jniLibs build --release -p manga-app --features lite
cargo ndk -t armeabi-v7a -P 24 -o android/app/src/lite/jniLibs build --release -p manga-app --features lite
bash ./android/gradlew -p android assembleLiteArm64Release assembleLiteArmv7Release
```

APKs are written under `android/app/build/outputs/apk/<flavor>/release/`.

## iOS (Simulator / Physical Device)

```sh
# Simulator -> target/ios/sim/HoloManga.app
bash tools/bundle-ios.sh sim

# Physical iPhone -> target/ios/device/HoloManga.app (links only; sign before installing)
HOLO_MPV_DIR="$HOME/holo-mpv/x" IOS_FONTS="$HOME/ios-holo-fonts" bash tools/bundle-ios.sh device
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
