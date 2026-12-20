#!/usr/bin/env bash
# Builds static LGPL libholo_ffmpeg.a + FFmpeg 7.1.1 + dav1d + libass (CoreText)
# for iOS arm64 (device or simulator) — NO libmpv, NO libplacebo, NO OpenGL ES.
#
# Usage (on macOS with Xcode):
#   bash tools/build-ios-ffmpeg.sh [device|sim] [out_dir]
#   Default: device -> $HOME/.cache/holo-bundle/ios-ffmpeg/ios-arm64
#            sim    -> $HOME/.cache/holo-bundle/ios-ffmpeg/ios-arm64-sim
#
# Fast path: if $HOME/holo-mpv/slim-build/prefix already has compiled iOS arm64
# FFmpeg + dav1d + libass static libraries (from tools/build-ios-mpv.sh), this
# script reuses them directly and only compiles holo_ff.c (~2 seconds).
set -euo pipefail

KIND="${1:-device}"
OUT_ROOT="${2:-${HOLO_FFMPEG_IOS_DIR:-$HOME/.cache/holo-bundle/ios-ffmpeg}}"
REPO="$(cd "$(dirname "$0")/.." && pwd)"
IOS_MIN="${IOS_MIN:-16.0}"
JOBS="$(sysctl -n hw.ncpu 2>/dev/null || echo 8)"
# Clear iOS target env vars (e.g. IPHONEOS_DEPLOYMENT_TARGET inherited from tools/bundle-ios.sh)
# so Meson's native macOS host compiler checks and build tools (pkgconf, fribidi gen.tab) target macOS.
unset IPHONEOS_DEPLOYMENT_TARGET SDKROOT CFLAGS CXXFLAGS OBJCFLAGS LDFLAGS CC CXX AR RANLIB STRIP

case "$KIND" in
  device)
    SDK_NAME="iphoneos"
    SLICE="ios-arm64"
    MIN_FLAG="-miphoneos-version-min=$IOS_MIN"
    ;;
  sim)
    SDK_NAME="iphonesimulator"
    SLICE="ios-arm64-sim"
    MIN_FLAG="-mios-simulator-version-min=${IOS_MIN:-15.0}"
    ;;
  *)
    echo "Usage: $0 [device|sim] [out_dir]" >&2
    exit 2
    ;;
esac

OUT_DIR="$OUT_ROOT/$SLICE"
WORK="${HOLO_IOS_FF_WORK:-$HOME/holo-mpv/ios-ff-$SLICE}"
mkdir -p "$OUT_DIR" "$WORK"

SDK="$(xcrun --sdk "$SDK_NAME" --show-sdk-path)"
CC="$(xcrun --sdk "$SDK_NAME" -f clang)"
CXX="$(xcrun --sdk "$SDK_NAME" -f clang++)"
AR="$(xcrun --sdk "$SDK_NAME" -f ar)"
RANLIB="$(xcrun --sdk "$SDK_NAME" -f ranlib)"
STRIP="$(xcrun --sdk "$SDK_NAME" -f strip)"

# Reuse existing slim device prefix ONLY if explicitly opted in AND verified LGPL (no GPL).
PREFIX=""
if [ "${HOLO_ALLOW_SLIM_REUSE:-0}" = "1" ] \
   && [ "$KIND" = "device" ] \
   && [ -f "$HOME/holo-mpv/slim-build/prefix/lib/libavcodec.a" ] \
   && [ -f "$HOME/holo-mpv/slim-build/prefix/lib/libass.a" ] \
   && [ -f "$HOME/holo-mpv/slim-build/prefix/include/libavformat/avformat.h" ] \
   && [ -f "$HOME/holo-mpv/slim-build/prefix/.lgpl-verified" ]; then
    PREFIX="$HOME/holo-mpv/slim-build/prefix"
    echo "== Reusing LGPL-verified prebuilt iOS arm64 FFmpeg + dav1d + libass from $PREFIX"
else
    PREFIX="$WORK/prefix"
    SRC="$WORK/src"
    TOOLS="$WORK/tools"
    mkdir -p "$PREFIX/lib/pkgconfig" "$SRC" "$TOOLS/bin"
    export PATH="$TOOLS/bin:$WORK/venv/bin:/usr/local/bin:/opt/homebrew/bin:$PATH"

    if [ ! -x "$WORK/venv/bin/meson" ] || [ ! -x "$WORK/venv/bin/ninja" ]; then
        [ -d "$WORK/venv" ] || python3 -m venv "$WORK/venv"
        "$WORK/venv/bin/pip" install --quiet --upgrade pip
        "$WORK/venv/bin/pip" install --quiet meson ninja
    fi
    if [ ! -x "$TOOLS/bin/pkg-config" ]; then
        if [ -x "$HOME/holo-mpv/slim-build/tools/bin/pkg-config" ]; then
            ln -sf "$HOME/holo-mpv/slim-build/tools/bin/pkg-config" "$TOOLS/bin/pkg-config"
        else
            PKGCONF_VER="2.3.0"
            if [ ! -d "$SRC/pkgconf-$PKGCONF_VER" ]; then
                curl -fL "https://distfiles.ariadne.space/pkgconf/pkgconf-$PKGCONF_VER.tar.xz" -o "$SRC/pkgconf.tar.xz"
                tar -xf "$SRC/pkgconf.tar.xz" -C "$SRC"
            fi
            rm -rf "$WORK/build-pkgconf"
            meson setup "$WORK/build-pkgconf" "$SRC/pkgconf-$PKGCONF_VER" \
                --prefix="$TOOLS" --buildtype=release -Dtests=disabled
            ninja -C "$WORK/build-pkgconf" -j"$JOBS" install
            ln -sf "$TOOLS/bin/pkgconf" "$TOOLS/bin/pkg-config"
        fi
    fi

    cat > "$PREFIX/lib/pkgconfig/zlib.pc" <<EOF
prefix=$SDK/usr
includedir=\${prefix}/include
libdir=\${prefix}/lib
Name: zlib
Description: Apple SDK zlib
Version: 1.2.12
Libs: -lz
Cflags:
EOF
    cat > "$PREFIX/lib/pkgconfig/libxml-2.0.pc" <<EOF
prefix=$SDK/usr
includedir=\${prefix}/include/libxml2
libdir=\${prefix}/lib
Name: libXML
Description: Apple SDK libxml2
Version: 2.9.13
Libs: -lxml2
Cflags: -I\${includedir}
EOF

    COMMON_FLAGS="-arch arm64 -isysroot $SDK $MIN_FLAG -Os -ffunction-sections -fdata-sections -fPIC"
    CROSS_FILE="$WORK/$SLICE.cross"
    cat > "$CROSS_FILE" <<EOF
[binaries]
c = '$CC'
cpp = '$CXX'
objc = '$CC'
ar = '$AR'
strip = '$STRIP'
pkg-config = '$TOOLS/bin/pkg-config'

[built-in options]
c_args = ['-arch', 'arm64', '-isysroot', '$SDK', '$MIN_FLAG', '-Os', '-ffunction-sections', '-fdata-sections', '-fPIC']
cpp_args = ['-arch', 'arm64', '-isysroot', '$SDK', '$MIN_FLAG', '-Os', '-ffunction-sections', '-fdata-sections', '-fPIC']
objc_args = ['-arch', 'arm64', '-isysroot', '$SDK', '$MIN_FLAG', '-Os', '-ffunction-sections', '-fdata-sections', '-fPIC']
c_link_args = ['-arch', 'arm64', '-isysroot', '$SDK', '$MIN_FLAG']
cpp_link_args = ['-arch', 'arm64', '-isysroot', '$SDK', '$MIN_FLAG']
objc_link_args = ['-arch', 'arm64', '-isysroot', '$SDK', '$MIN_FLAG']

[properties]
pkg_config_libdir = '$PREFIX/lib/pkgconfig'

[host_machine]
system = 'darwin'
subsystem = 'ios'
cpu_family = 'aarch64'
cpu = 'arm64'
endian = 'little'
EOF
    export PKG_CONFIG_LIBDIR="$PREFIX/lib/pkgconfig"
    export PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig"

    fetch_tar() {
        local url="$1" dir="$2" archive="$3"
        if [ -d "$HOME/holo-mpv/slim-build/src/$dir" ]; then
            ln -sfn "$HOME/holo-mpv/slim-build/src/$dir" "$SRC/$dir"
            return
        fi
        if [ ! -d "$SRC/$dir" ]; then
            curl -fL --retry 5 --retry-delay 2 "$url" -o "$SRC/$archive.part"
            mv "$SRC/$archive.part" "$SRC/$archive"
            tar -xf "$SRC/$archive" -C "$SRC"
        fi
    }

    if [ ! -f "$PREFIX/lib/libdav1d.a" ]; then
        fetch_tar "https://code.videolan.org/videolan/dav1d/-/archive/1.5.1/dav1d-1.5.1.tar.bz2" "dav1d-1.5.1" "dav1d.tar.bz2"
        rm -rf "$WORK/build-dav1d"
        meson setup "$WORK/build-dav1d" "$SRC/dav1d-1.5.1" --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
            --default-library=static --buildtype=minsize -Denable_tools=false -Denable_tests=false -Denable_examples=false -Denable_docs=false
        ninja -C "$WORK/build-dav1d" -j"$JOBS" install
    fi

    if [ ! -f "$PREFIX/lib/libavcodec.a" ]; then
        fetch_tar "https://github.com/FFmpeg/FFmpeg/archive/refs/tags/n7.1.1.tar.gz" "FFmpeg-n7.1.1" "ffmpeg-n7.1.1.tar.gz"
        rm -rf "$WORK/build-ffmpeg" && mkdir -p "$WORK/build-ffmpeg"
        (
            cd "$WORK/build-ffmpeg"
            "$SRC/FFmpeg-n7.1.1/configure" \
                --prefix="$PREFIX" --enable-cross-compile --target-os=darwin --arch=arm64 \
                --cc="$CC" --cxx="$CXX" --ar="$AR" --ranlib="$RANLIB" --strip="$STRIP" \
                --pkg-config="$TOOLS/bin/pkg-config" \
                --extra-cflags="$COMMON_FLAGS -I$PREFIX/include -I$SDK/usr/include/libxml2" \
                --extra-ldflags="-arch arm64 -isysroot $SDK $MIN_FLAG -L$PREFIX/lib" \
                --enable-static --disable-shared --enable-pic --enable-small \
                --disable-gpl --disable-nonfree \
                --disable-programs --disable-doc --disable-debug --disable-symver \
                --disable-avdevice --disable-postproc --disable-everything \
                --enable-network --enable-zlib --enable-bzlib --enable-iconv \
                --enable-securetransport --enable-videotoolbox --enable-libdav1d --enable-libxml2 \
                --enable-protocol=http,https,tls,tcp,udp,file,crypto,data,hls,pipe,httpproxy,async,cache,subfile \
                --enable-demuxer=matroska,mov,mpegts,hls,dash,flv,ogg,webm_dash_manifest,mp3,flac,wav,srt,ass,webvtt,concat,image2,avi,asf,m4v,hevc,h264,aac,ac3,eac3,dts,mpegvideo,mpegps \
                --enable-muxer=mp4,matroska \
                --enable-decoder=h264,hevc,vp8,vp9,av1,libdav1d,mpeg4,mpeg2video,mjpeg,png,webp,aac,aac_latm,opus,vorbis,flac,mp3,mp3float,mp2,ac3,eac3,dca,truehd,mlp,alac,wmav2,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_f32le,pcm_u8,ass,ssa,subrip,srt,webvtt,movtext,pgssub,dvdsub,dvbsub,text \
                --enable-hwaccel=h264_videotoolbox,hevc_videotoolbox,vp9_videotoolbox,mpeg4_videotoolbox,mpeg2_videotoolbox,av1_videotoolbox \
                --enable-parser=h264,hevc,vp8,vp9,av1,aac,aac_latm,opus,vorbis,flac,mpegaudio,ac3,dca,mlp,mpeg4video,mpegvideo,mjpeg \
                --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,null,vp9_superframe,av1_frame_split,av1_metadata
            # Hard-fail if GPL or nonfree components ever crept in.
            grep -q "^#define CONFIG_GPL 0$" config.h || { echo "ERROR: FFmpeg configured with GPL!" >&2; exit 1; }
            grep -q "^#define CONFIG_NONFREE 0$" config.h || { echo "ERROR: FFmpeg configured with nonfree!" >&2; exit 1; }
            make -j"$JOBS" && make install
            touch "$PREFIX/.lgpl-verified"
        )
    fi

    if [ ! -f "$PREFIX/lib/libfreetype.a" ]; then
        fetch_tar "https://github.com/freetype/freetype/archive/refs/tags/VER-2-13-3.tar.gz" "freetype-VER-2-13-3" "freetype-2.13.3.tar.gz"
        rm -rf "$WORK/build-freetype"
        meson setup "$WORK/build-freetype" "$SRC/freetype-VER-2-13-3" --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
            --default-library=static --buildtype=minsize -Dzlib=system -Dbzip2=disabled -Dpng=disabled -Dharfbuzz=disabled -Dbrotli=disabled -Dtests=disabled
        ninja -C "$WORK/build-freetype" -j"$JOBS" install
    fi
    if [ ! -f "$PREFIX/lib/libfribidi.a" ]; then
        fetch_tar "https://github.com/fribidi/fribidi/releases/download/v1.0.16/fribidi-1.0.16.tar.xz" "fribidi-1.0.16" "fribidi.tar.xz"
        rm -rf "$WORK/build-fribidi"
        meson setup "$WORK/build-fribidi" "$SRC/fribidi-1.0.16" --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
            --default-library=static --buildtype=minsize -Ddocs=false -Dbin=false -Dtests=false
        ninja -C "$WORK/build-fribidi" -j"$JOBS" install
    fi
    if [ ! -f "$PREFIX/lib/libharfbuzz.a" ]; then
        fetch_tar "https://github.com/harfbuzz/harfbuzz/releases/download/10.1.0/harfbuzz-10.1.0.tar.xz" "harfbuzz-10.1.0" "harfbuzz.tar.xz"
        rm -rf "$WORK/build-harfbuzz"
        meson setup "$WORK/build-harfbuzz" "$SRC/harfbuzz-10.1.0" --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
            --default-library=static --buildtype=minsize -Dtests=disabled -Ddocs=disabled -Dutilities=disabled \
            -Dglib=disabled -Dgobject=disabled -Dcairo=disabled -Dicu=disabled -Dgraphite2=disabled -Dcoretext=enabled -Dfreetype=enabled
        ninja -C "$WORK/build-harfbuzz" -j"$JOBS" install
    fi
    if [ ! -f "$PREFIX/lib/libass.a" ]; then
        fetch_tar "https://github.com/libass/libass/releases/download/0.17.3/libass-0.17.3.tar.xz" "libass-0.17.3" "libass.tar.xz"
        rm -rf "$WORK/build-libass"
        meson setup "$WORK/build-libass" "$SRC/libass-0.17.3" --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
            --default-library=static --buildtype=minsize -Dfontconfig=disabled -Dcoretext=enabled -Ddirectwrite=disabled \
            -Dlibunibreak=disabled -Dasm=disabled -Dtest=false -Dprofile=false
        ninja -C "$WORK/build-libass" -j"$JOBS" install
    fi
fi

echo "== Compiling holo_ff.c for $SLICE ($SDK_NAME)"
"$CC" -arch arm64 -isysroot "$SDK" "$MIN_FLAG" -Os -fPIC -ffunction-sections -fdata-sections \
    -DHOLO_FF_STATIC \
    -I"$REPO/tools/windows-ffmpeg" \
    -I"$PREFIX/include" \
    -c "$REPO/tools/windows-ffmpeg/holo_ff.c" \
    -o "$WORK/holo_ff.o"
rm -f "$OUT_DIR/libholo_ffmpeg.a"
"$AR" rcs "$OUT_DIR/libholo_ffmpeg.a" "$WORK/holo_ff.o"
"$RANLIB" "$OUT_DIR/libholo_ffmpeg.a"

echo "== Staging stripped static archives in $OUT_DIR"
for lib in libavformat.a libavcodec.a libavutil.a libswscale.a libswresample.a libdav1d.a libass.a libharfbuzz.a libfribidi.a libfreetype.a; do
    if [ -f "$PREFIX/lib/$lib" ]; then
        cp "$PREFIX/lib/$lib" "$OUT_DIR/$lib"
        "$STRIP" -S -x "$OUT_DIR/$lib" 2>/dev/null || true
    fi
done

ls -lh "$OUT_DIR"
echo "OK: iOS holo_ffmpeg static bundle ready at $OUT_DIR"
