#!/usr/bin/env bash
# Builds a slim LGPL libholo_ffmpeg.so for Android arm64-v8a / x86_64 (API 26+):
#   - FFmpeg 7.1.1 (LGPL, --enable-jni --enable-mediacodec + SW fallbacks)
#   - mbedTLS 3.6.2 (Apache-2.0 HTTPS/TLS for direct URLs alongside StreamProxy)
#   - holo_ff.c C bridge (SW AV1 is handled by Rust rav1d in holo-av1)
#
# Output: android/app/src/main/jniLibs/<ABI>/libholo_ffmpeg.so
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
NDK="${ANDROID_NDK_HOME:-$SDK/ndk/28.2.13676358}"
API="${ANDROID_API:-24}"
ABI="${ANDROID_ABI:-arm64-v8a}"
WORK="${1:-$HOME/.cache/holo-bundle/android-ff-build-$ABI}"
OUT_SO="${2:-$REPO/android/app/src/main/jniLibs/$ABI/libholo_ffmpeg.so}"
JOBS="$(nproc)"

[ -d "$NDK" ] || { echo "NDK not found at $NDK" >&2; exit 1; }
TC="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
SYSROOT="$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot"
case "$ABI" in
    arm64-v8a)
        TRIPLE="aarch64-linux-android"
        FF_ARCH="aarch64"
        FF_CPU_FLAGS=(--cpu=armv8-a)
        ;;
    armeabi-v7a)
        TRIPLE="armv7a-linux-androideabi"
        FF_ARCH="arm"
        FF_CPU_FLAGS=(--cpu=armv7-a --enable-neon --disable-asm)
        ;;
    x86_64)
        TRIPLE="x86_64-linux-android"
        FF_ARCH="x86_64"
        FF_CPU_FLAGS=(--disable-x86asm)
        ;;
    *)
        echo "Unsupported ANDROID_ABI=$ABI (expected arm64-v8a, armeabi-v7a, or x86_64)" >&2
        exit 1
        ;;
esac
CC="$TC/${TRIPLE}${API}-clang"
CXX="$TC/${TRIPLE}${API}-clang++"
AR="$TC/llvm-ar"
RANLIB="$TC/llvm-ranlib"
STRIP="$TC/llvm-strip"
NM="$TC/llvm-nm"

PREFIX="$WORK/prefix"
SRC="$WORK/src"
mkdir -p "$PREFIX/lib/pkgconfig" "$SRC" "$(dirname "$OUT_SO")"

# Reuse cached tarballs from ~/.cache/holo-bundle/src if available.
CACHE_SRC="$HOME/.cache/holo-bundle/src"
mkdir -p "$CACHE_SRC"

fetch_tar() {
    local url="$1" dir="$2" archive="$3"
    if [ ! -d "$SRC/$dir" ]; then
        if [ -d "$CACHE_SRC/$dir" ]; then
            ln -sfn "$CACHE_SRC/$dir" "$SRC/$dir"
            return
        fi
        local tar_path="$CACHE_SRC/$archive"
        if [ ! -f "$tar_path" ]; then
            echo "== Fetching $archive"
            curl -fL --retry 5 --retry-delay 2 "$url" -o "$tar_path.part"
            mv "$tar_path.part" "$tar_path"
        fi
        tar -xf "$tar_path" -C "$SRC"
    fi
}

# 1. mbedTLS 3.6.2 (Apache-2.0, small static TLS for direct https:// playback)
if [ ! -f "$PREFIX/lib/libmbedtls.a" ]; then
    echo "== Building mbedTLS 3.6.2 for Android $ABI"
    fetch_tar "https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-3.6.2/mbedtls-3.6.2.tar.bz2" "mbedtls-3.6.2" "mbedtls-3.6.2.tar.bz2"
    rm -rf "$WORK/build-mbedtls"
    cmake -G Ninja -S "$SRC/mbedtls-3.6.2" -B "$WORK/build-mbedtls" \
        -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
        -DANDROID_ABI="$ABI" \
        -DANDROID_PLATFORM="android-$API" \
        -DCMAKE_BUILD_TYPE=MinSizeRel \
        -DCMAKE_INSTALL_PREFIX="$PREFIX" \
        -DENABLE_TESTING=OFF \
        -DENABLE_PROGRAMS=OFF \
        -DUSE_SHARED_MBEDTLS_LIBRARY=OFF \
        -DUSE_STATIC_MBEDTLS_LIBRARY=ON
    cmake --build "$WORK/build-mbedtls" -j"$JOBS"
    cmake --install "$WORK/build-mbedtls"
fi

# 2. FFmpeg 7.1.1 (LGPL, Android arm64-v8a, MediaCodec HW + mbedTLS; SW AV1 handled by Rust rav1d)
if [ ! -f "$PREFIX/lib/libavcodec.a" ]; then
    echo "== Building slim LGPL FFmpeg 7.1.1 for Android $ABI"
    fetch_tar "https://github.com/FFmpeg/FFmpeg/archive/refs/tags/n7.1.1.tar.gz" "FFmpeg-n7.1.1" "ffmpeg-n7.1.1.tar.gz"
    rm -rf "$WORK/build-ffmpeg" && mkdir -p "$WORK/build-ffmpeg"
    (
        cd "$WORK/build-ffmpeg"
        PKG_CONFIG_LIBDIR="$PREFIX/lib/pkgconfig" \
        PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig" \
        "$SRC/FFmpeg-n7.1.1/configure" \
            --prefix="$PREFIX" \
            --enable-cross-compile \
            --target-os=android \
            --arch="$FF_ARCH" \
            "${FF_CPU_FLAGS[@]}" \
            --cc="$CC" \
            --cxx="$CXX" \
            --ar="$AR" \
            --nm="$NM" \
            --ranlib="$RANLIB" \
            --strip="$STRIP" \
            --sysroot="$SYSROOT" \
            --extra-cflags="-Os -fPIC -I$PREFIX/include" \
            --extra-ldflags="-L$PREFIX/lib -Wl,--build-id=sha1" \
            --extra-libs="-lm -lz" \
            --enable-static --disable-shared \
            --enable-pic --enable-small \
            --disable-programs --disable-doc --disable-debug --disable-symver \
            --disable-avdevice --disable-postproc --disable-avfilter --disable-vulkan --disable-v4l2-m2m \
            --disable-everything \
            --enable-network --enable-zlib \
            --enable-jni --enable-mediacodec --enable-mbedtls --enable-version3 \
            --enable-protocol=http,https,tls,tcp,udp,file,crypto,data,hls,pipe,httpproxy,async,cache,subfile \
            --enable-demuxer=matroska,mov,mpegts,hls,flv,ogg,webm_dash_manifest,mp3,flac,wav,srt,ass,webvtt,concat,image2,avi,asf,m4v,hevc,h264,aac,ac3,eac3,dts,mpegvideo,mpegps \
            --enable-muxer=mp4,matroska \
            --enable-decoder=h264,h264_mediacodec,hevc,hevc_mediacodec,vp8,vp8_mediacodec,vp9,vp9_mediacodec,av1,av1_mediacodec,mpeg4,mpeg4_mediacodec,mpeg2video,mjpeg,png,webp,aac,aac_latm,opus,vorbis,flac,mp3,mp3float,mp2,ac3,eac3,dca,truehd,mlp,alac,wmav2,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_f32le,pcm_u8,ass,ssa,subrip,srt,webvtt,movtext,pgssub,dvdsub,dvbsub,text \
            --enable-parser=h264,hevc,vp8,vp9,av1,aac,aac_latm,opus,vorbis,flac,mpegaudio,ac3,dca,mlp,mpeg4video,mpegvideo,mjpeg \
            --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,null,vp9_superframe,av1_frame_split,av1_metadata
        make -j"$JOBS"
        make install
    )
fi

echo "== Linking libholo_ffmpeg.so for Android $ABI"
"$CC" -shared -Os -fPIC -ffunction-sections -fdata-sections \
    -Wl,-Bsymbolic -Wl,--gc-sections -Wl,-z,max-page-size=16384 -Wl,-soname,libholo_ffmpeg.so \
    -I"$REPO/tools/windows-ffmpeg" \
    -I"$PREFIX/include" \
    "$REPO/tools/windows-ffmpeg/holo_ff.c" \
    -Wl,--start-group \
    "$PREFIX/lib/libavformat.a" \
    "$PREFIX/lib/libavcodec.a" \
    "$PREFIX/lib/libswscale.a" \
    "$PREFIX/lib/libswresample.a" \
    "$PREFIX/lib/libavutil.a" \
    "$PREFIX/lib/libmbedtls.a" \
    "$PREFIX/lib/libmbedx509.a" \
    "$PREFIX/lib/libmbedcrypto.a" \
    -Wl,--end-group \
    -lmediandk -landroid -llog -lz -lm -ldl \
    -o "$OUT_SO"

"$STRIP" --strip-unneeded "$OUT_SO"
ls -lh "$OUT_SO"
echo "OK: Android libholo_ffmpeg.so ready at $OUT_SO"
