#!/bin/bash
# Builds a slim, standalone, decoder-only LGPL libholo_ffmpeg.dylib for macOS arm64
# using Apple VideoToolbox HW decode, libdav1d (ARM64 NEON SW AV1 for M1/M2),
# SecureTransport TLS, and macOS SDK libxml2 + zlib.
#
#   tools/build-macos-ffmpeg.sh [out-dylib]
#
# Default output: ${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}/libholo_ffmpeg.dylib
set -euo pipefail

FFMPEG_VER=7.1.1
FFMPEG_URL="https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VER}.tar.xz"
FFMPEG_SHA256=733984395e0dbbe5c046abda2dc49a5544e7e0e1e2366bba849222ae9e3a03b1

DAV1D_VER=1.5.1
DAV1D_URL="https://code.videolan.org/videolan/dav1d/-/archive/${DAV1D_VER}/dav1d-${DAV1D_VER}.tar.bz2"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}"
SRC_CACHE="$CACHE/src"
WORK="${HOLO_MACOS_FFMPEG_WORK:-$HOME/.cache/holo-macos-ffmpeg-build}"
OUT="${1:-$CACHE/libholo_ffmpeg.dylib}"

mkdir -p "$SRC_CACHE" "$WORK" "$(dirname "$OUT")"

SDK="$(xcrun --show-sdk-path)"
NCPU="$(sysctl -n hw.ncpu 2>/dev/null || echo 4)"
MIN_MACOS="${MACOSX_DEPLOYMENT_TARGET:-12.0}"

FFMPEG_TXZ="$SRC_CACHE/ffmpeg-${FFMPEG_VER}.tar.xz"
if [ ! -f "$FFMPEG_TXZ" ]; then
    echo "== downloading ffmpeg-${FFMPEG_VER}.tar.xz"
    curl -fsSL --max-time 600 -o "$FFMPEG_TXZ.tmp" "$FFMPEG_URL"
    mv -f "$FFMPEG_TXZ.tmp" "$FFMPEG_TXZ"
fi
echo "$FFMPEG_SHA256  $FFMPEG_TXZ" | shasum -a 256 -c --quiet

# Build static libdav1d (BSD-2-Clause, ARM64 NEON/dotprod assembly) for fast SW AV1 on M1/M2.
DAV1D_PREFIX="$WORK/dav1d-prefix"
if [ ! -f "$DAV1D_PREFIX/lib/libdav1d.a" ]; then
    echo "== building static libdav1d ${DAV1D_VER} for macOS arm64"
    export PATH="$WORK/venv/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
    if ! command -v meson >/dev/null 2>&1 || ! command -v ninja >/dev/null 2>&1; then
        python3 -m venv "$WORK/venv"
        "$WORK/venv/bin/pip" install --quiet --upgrade pip
        "$WORK/venv/bin/pip" install --quiet meson ninja
    fi
    DAV1D_SRC=""
    if [ -d "$HOME/holo-mpv/slim-build/src/dav1d-${DAV1D_VER}" ]; then
        DAV1D_SRC="$HOME/holo-mpv/slim-build/src/dav1d-${DAV1D_VER}"
    else
        DAV1D_TBZ="$SRC_CACHE/dav1d-${DAV1D_VER}.tar.bz2"
        if [ ! -f "$DAV1D_TBZ" ]; then
            echo "== downloading dav1d-${DAV1D_VER}.tar.bz2"
            curl -fsSL --retry 5 --retry-delay 2 -o "$DAV1D_TBZ.tmp" "$DAV1D_URL"
            mv -f "$DAV1D_TBZ.tmp" "$DAV1D_TBZ"
        fi
        rm -rf "$WORK/dav1d-${DAV1D_VER}"
        tar -xf "$DAV1D_TBZ" -C "$WORK"
        DAV1D_SRC="$WORK/dav1d-${DAV1D_VER}"
    fi
    rm -rf "$WORK/build-dav1d" "$DAV1D_PREFIX"
    CFLAGS="-O2 -arch arm64 -mmacosx-version-min=${MIN_MACOS} -isysroot ${SDK}" \
    LDFLAGS="-arch arm64 -mmacosx-version-min=${MIN_MACOS} -isysroot ${SDK}" \
    meson setup "$WORK/build-dav1d" "$DAV1D_SRC" \
        --prefix="$DAV1D_PREFIX" \
        --default-library=static \
        --buildtype=release \
        -Denable_tools=false -Denable_tests=false -Denable_examples=false -Denable_docs=false
    ninja -C "$WORK/build-dav1d" -j"$NCPU" install
fi

# Synthesize a tiny pkg-config shim for macOS SDK's built-in libxml2 + our static libdav1d
# so FFmpeg configure finds both even without Homebrew pkg-config.
PC_BIN="$WORK/pc-bin"
mkdir -p "$PC_BIN"
cat > "$PC_BIN/pkg-config" <<EOF
#!/bin/sh
case "\$*" in
  *--version*) echo "0.29.2"; exit 0 ;;
  *--exists*libxml-2.0*) exit 0 ;;
  *--cflags*libxml-2.0*) echo "-I${SDK}/usr/include/libxml2"; exit 0 ;;
  *--libs*libxml-2.0*) echo "-lxml2"; exit 0 ;;
  *--exists*dav1d*) exit 0 ;;
  *--cflags*dav1d*) echo "-I${DAV1D_PREFIX}/include"; exit 0 ;;
  *--libs*dav1d*) echo "-L${DAV1D_PREFIX}/lib -ldav1d -lpthread"; exit 0 ;;
  *) exit 1 ;;
esac
EOF
chmod +x "$PC_BIN/pkg-config"

FF_PREFIX="$WORK/ffmpeg-prefix"
if [ ! -f "$FF_PREFIX/lib/libavcodec.a" ] || [ ! -f "$WORK/.ffmpeg-${FFMPEG_VER}-macos-v3-muxer-ok" ]; then
    echo "== building static LGPL FFmpeg ${FFMPEG_VER} (VideoToolbox + libdav1d + SecureTransport + DASH + HLS fMP4 seek + MP4/MKV muxers) for macOS arm64"
    rm -rf "$WORK/ffmpeg-${FFMPEG_VER}" "$FF_PREFIX" "$WORK/.ffmpeg-${FFMPEG_VER}-macos-v1-ok" "$WORK/.ffmpeg-${FFMPEG_VER}-macos-v2-dav1d-ok" "$WORK/.ffmpeg-${FFMPEG_VER}-macos-v3-muxer-ok"
    tar -xf "$FFMPEG_TXZ" -C "$WORK"
    (
        cd "$WORK/ffmpeg-${FFMPEG_VER}"
        patch -p0 < "$ROOT/tools/windows-ffmpeg/ffmpeg-hls-fmp4-seek.patch"
        ./configure \
            --prefix="$FF_PREFIX" \
            --arch=arm64 \
            --cc=clang \
            --cxx=clang++ \
            --pkg-config="$PC_BIN/pkg-config" \
            --enable-pic \
            --enable-static \
            --disable-shared \
            --enable-pthreads \
            --disable-gpl \
            --disable-nonfree \
            --disable-doc \
            --disable-programs \
            --disable-debug \
            --disable-everything \
            --disable-avdevice \
            --disable-avfilter \
            --disable-postproc \
            --enable-avutil \
            --enable-avcodec \
            --enable-avformat \
            --enable-swresample \
            --enable-swscale \
            --enable-zlib \
            --disable-bzlib \
            --disable-lzma \
            --enable-libxml2 \
            --enable-libdav1d \
            --enable-network \
            --enable-securetransport \
            --enable-videotoolbox \
            --enable-hwaccel=h264_videotoolbox,hevc_videotoolbox,vp9_videotoolbox,av1_videotoolbox,mpeg2_videotoolbox \
            --enable-protocol=file,http,https,tls,tcp,udp,crypto,hls,data,pipe,subfile,async \
            --enable-demuxer=matroska,mov,mpegts,mpegps,hls,dash,webm_dash_manifest,asf,ogg,flac,mp3,wav,ass,srt,webvtt,concat,avi,flv,ivf,m4v,h264,hevc,aac,ac3,eac3,dts \
            --enable-muxer=mp4,matroska \
            --enable-parser=h264,hevc,vp8,vp9,av1,aac,aac_latm,ac3,dca,flac,mpegaudio,opus,vorbis,mlp,mpeg4video,mpegvideo \
            --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,av1_frame_split,av1_metadata,vp9_superframe,null \
            --enable-decoder=h264,hevc,vp8,vp9,av1,libdav1d,mpeg4,mpeg2video,mpeg1video,vc1,wmv3,mjpeg,png,webp,aac,aac_latm,opus,vorbis,mp3,mp3float,mp2,flac,ac3,eac3,dca,truehd,mlp,alac,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_f32le,pcm_f64le,pcm_u8,pcm_alaw,pcm_mulaw,ass,ssa,subrip,srt,text,webvtt,movtext,pgssub,dvdsub,dvbsub \
            --extra-cflags="-O2 -arch arm64 -mmacosx-version-min=${MIN_MACOS} -isysroot ${SDK} -I${SDK}/usr/include/libxml2 -I${DAV1D_PREFIX}/include" \
            --extra-ldflags="-arch arm64 -mmacosx-version-min=${MIN_MACOS} -isysroot ${SDK} -L${DAV1D_PREFIX}/lib" \
            | tee "$WORK/configure.log"
        grep -q "^License: LGPL" "$WORK/configure.log" || { echo "FFmpeg not LGPL!" >&2; exit 1; }
        grep -q "libxml2" "$WORK/configure.log" || { echo "libxml2 not enabled!" >&2; exit 1; }
        grep -q "libdav1d" "$WORK/configure.log" || { echo "libdav1d not enabled!" >&2; exit 1; }
        grep -q "securetransport" "$WORK/configure.log" || { echo "securetransport not enabled!" >&2; exit 1; }
        grep -q "h264_videotoolbox" "$WORK/configure.log" || { echo "h264_videotoolbox not enabled!" >&2; exit 1; }
        grep -q "hevc_videotoolbox" "$WORK/configure.log" || { echo "hevc_videotoolbox not enabled!" >&2; exit 1; }
        make -j"$NCPU"
        make install
        touch "$WORK/.ffmpeg-${FFMPEG_VER}-macos-v3-muxer-ok"
    )
fi

echo "== linking $(basename "$OUT")"
clang -dynamiclib -O2 -arch arm64 -mmacosx-version-min="${MIN_MACOS}" -isysroot "${SDK}" \
    -fvisibility=hidden \
    -install_name "@rpath/libholo_ffmpeg.dylib" \
    -I"$FF_PREFIX/include" -I"${SDK}/usr/include/libxml2" \
    "$ROOT/tools/windows-ffmpeg/holo_ff.c" \
    "$FF_PREFIX/lib/libavformat.a" \
    "$FF_PREFIX/lib/libavcodec.a" \
    "$FF_PREFIX/lib/libswresample.a" \
    "$FF_PREFIX/lib/libswscale.a" \
    "$FF_PREFIX/lib/libavutil.a" \
    "$DAV1D_PREFIX/lib/libdav1d.a" \
    -Wl,-dead_strip \
    -lxml2 -lz -liconv -lbz2 -lpthread -lm \
    -framework VideoToolbox \
    -framework CoreVideo \
    -framework IOSurface \
    -framework CoreMedia \
    -framework CoreFoundation \
    -framework Security \
    -o "$OUT"

strip -x "$OUT"
codesign --force --sign - "$OUT"

echo "== verifying Mach-O dependencies and markers"
otool -L "$OUT"
grep -a -q "HOLO-FFMPEG-LGPL" "$OUT"
grep -a -q -- "-Dgpl=false" "$OUT"
ls -lh "$OUT"
