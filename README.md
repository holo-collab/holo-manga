# Holo Manga (`manga-reader-rs`)

Pure Rust OpenGL ES 3.0 manga reader for Android with a Mihon/Tachiyomi extension compatibility host, offline CBZ/downloaded chapter support, and on-device Qualcomm Snapdragon NPU 4x AI super-resolution.

## Features
- **Pure Rust Dark Holo UI & GPU Renderer**: Single-call instanced OpenGL ES 3.0 batch renderer (`manga-draw` + `manga-platform`) with 120Hz ViewPager-style page drags, spline fling physics, and dual-page auto-spread on foldable / tablet displays (`>= 580dp`).
- **Dual-Page & Paged Reader**: RTL, LTR, Vertical Webtoon, and Dual-Page modes with focal-point pinch zoom, double-tap zoom, seamless previous/next chapter transitions, and quick HUD toggles.
- **On-Device AI Upscaler (`manga-app/src/upscale.rs`)**:
  - Executes quantized `Real-ESRGAN-General-x4v3` and `XLSR` (`w8a8`, `128x128 -> 512x512` overlapping tiles) directly in Rust via `LiteRT 1.4.2` C API (`libtensorflowlite_jni.so`) and `Qualcomm QNN Delegate 2.51.0` (`libQnnTFLiteDelegate.so`).
  - Uses Hexagon HTP NPU on supported Snapdragon chips (`V68`–`V81`) with automatic LiteRT XNNPACK CPU fallback and on-demand chip-matched runtime installer (`NpuRuntime.kt`).
- **Mihon/Tachiyomi Compatibility**: Loads installed Mihon 1.x extension APKs (`ExtensionHost.kt`), supports `.tachibk` backup export/import, repo management, chapter deduplication (`DEDUP`), and offline chapter downloads.

## Building

### Prerequisites
- Rust toolchain with `aarch64-linux-android` target (`rustup target add aarch64-linux-android`)
- Android SDK & NDK `28.2.13676358`
- JDK 17+

### 1. Build Native Rust Library (`arm64-v8a`)
```powershell
$ndk = "$env:ANDROID_HOME\ndk\28.2.13676358\toolchains\llvm\prebuilt\windows-x86_64\bin"
$env:CC_aarch64_linux_android = "$ndk\aarch64-linux-android28-clang.cmd"
$env:AR_aarch64_linux_android = "$ndk\llvm-ar.exe"
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$ndk\aarch64-linux-android28-clang.cmd"

cargo test -p manga-core
cargo build -p manga-app --target aarch64-linux-android --release
New-Item -ItemType Directory -Force -Path android\app\src\main\jniLibs\arm64-v8a | Out-Null
Copy-Item -Force target\aarch64-linux-android\release\libmangareader.so android\app\src\main\jniLibs\arm64-v8a\libmangareader.so
```

### 2. Build Android APK
```powershell
cd android
.\gradlew.bat assembleRelease
```

The release APK is written to `android/app/build/outputs/apk/release/app-release.apk`.
