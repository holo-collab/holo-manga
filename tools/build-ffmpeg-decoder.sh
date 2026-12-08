#!/bin/bash
# Builds Media3's own FFmpeg audio decoder module (Apache-2.0) against an LGPL FFmpeg
# (no --enable-gpl, no --enable-nonfree) and writes android/app/libs/media3-decoder-ffmpeg-lgpl.aar.
# Decoders: ac3 eac3 dca truehd mlp (nothing else). arm64-v8a only (the app's only ABI).
# Run:  bash tools/build-ffmpeg-decoder.sh [work-folder]   (default $HOLO_FFMPEG_WORK, else $HOME/build-ffmpeg-decoder)
set -euo pipefail

MEDIA3_TAG=1.9.2
MEDIA3_COMMIT=630c1af455a16b8eb1ab36f49d82d9db799d7f5e
FFMPEG_VERSION=6.0.1
FFMPEG_URL="https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz"
FFMPEG_SHA256=9b16b8731d78e596b4be0d720428ca42df642bb2d78342881ff7f5bc29fc9623
NDK_VERSION=28.2.13676358
ANDROID_API=26
DECODERS=(ac3 eac3 dca truehd mlp)

REPO="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${1:-${HOLO_FFMPEG_WORK:-$HOME/build-ffmpeg-decoder}}"
SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
NDK="$SDK/ndk/$NDK_VERSION"
OUT="$REPO/android/app/libs/media3-decoder-ffmpeg-lgpl.aar"
[ -d "$NDK" ] || { echo "build-ffmpeg-decoder: NDK $NDK_VERSION not found under $SDK" >&2; exit 1; }
mkdir -p "$WORK"

# 1. Media3 source from the official tag
if [ ! -d "$WORK/media" ]; then
  git clone -q --depth 1 --branch "$MEDIA3_TAG" https://github.com/androidx/media.git "$WORK/media"
fi
[ "$(git -C "$WORK/media" rev-parse HEAD)" = "$MEDIA3_COMMIT" ] || { echo "build-ffmpeg-decoder: Media3 $MEDIA3_TAG is not commit $MEDIA3_COMMIT" >&2; exit 1; }

# 2. FFmpeg release tarball, checksum pinned
TARBALL="$WORK/ffmpeg-$FFMPEG_VERSION.tar.xz"
[ -f "$TARBALL" ] || curl -fsSL -o "$TARBALL" "$FFMPEG_URL"
echo "$FFMPEG_SHA256  $TARBALL" | sha256sum -c - >/dev/null || { echo "build-ffmpeg-decoder: FFmpeg tarball checksum differs" >&2; exit 1; }
JNI="$WORK/media/libraries/decoder_ffmpeg/src/main/jni"
rm -rf "$WORK/ffmpeg-$FFMPEG_VERSION" "$JNI/ffmpeg"
tar -C "$WORK" -xf "$TARBALL"
ln -s "$WORK/ffmpeg-$FFMPEG_VERSION" "$JNI/ffmpeg"

# 3. FFmpeg, LGPL, arm64 only (same options as Media3's build_ffmpeg.sh)
TC="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
OPTS=(--target-os=android --enable-static --disable-shared --disable-doc --disable-programs
  --disable-everything --disable-avdevice --disable-avformat --disable-swscale --disable-postproc
  --disable-avfilter --disable-symver --enable-swresample --extra-ldexeflags=-pie
  --disable-v4l2-m2m --disable-vulkan)
for d in "${DECODERS[@]}"; do OPTS+=("--enable-decoder=$d"); done
cd "$WORK/ffmpeg-$FFMPEG_VERSION"
./configure --libdir=android-libs/arm64-v8a --arch=aarch64 --cpu=armv8-a \
  --cross-prefix="$TC/aarch64-linux-android${ANDROID_API}-" \
  --nm="$TC/llvm-nm" --ar="$TC/llvm-ar" --ranlib="$TC/llvm-ranlib" --strip="$TC/llvm-strip" \
  "${OPTS[@]}" | tee "$WORK/configure.log" | grep -iE "^License|configuration:" || true
grep -q "^License: LGPL" "$WORK/configure.log" || { echo "build-ffmpeg-decoder: FFmpeg is not configured as LGPL" >&2; exit 1; }
make -j"$(nproc)"
make install-libs

# 4. Media3 module -> AAR
cd "$WORK/media"
export ANDROID_HOME="$SDK"
# init script: use the app's NDK and build the arm64 library only
cat > "$WORK/init.gradle" <<GRADLE
allprojects {
  afterEvaluate { p ->
    def a = p.extensions.findByName("android")
    if (a != null) {
      a.ndkVersion = "$NDK_VERSION"
      if (a.defaultConfig.hasProperty("ndk")) { a.defaultConfig.ndk { abiFilters.clear(); abiFilters.add("arm64-v8a") } }
    }
  }
}
GRADLE
./gradlew --no-daemon -I "$WORK/init.gradle" -Dorg.gradle.jvmargs=-Xmx3g :lib-decoder-ffmpeg:assembleRelease 2>&1 | tail -25
AAR="$(ls "$WORK"/media/libraries/decoder_ffmpeg/buildout/outputs/aar/*release.aar 2>/dev/null | head -1 || true)"
[ -n "$AAR" ] || AAR="$(find "$WORK/media/libraries/decoder_ffmpeg" -name '*release.aar' | head -1)"
[ -n "$AAR" ] || { echo "build-ffmpeg-decoder: the module build produced no AAR" >&2; exit 1; }
mkdir -p "$(dirname "$OUT")"
cp "$AAR" "$OUT"
echo "wrote $OUT"
