#!/bin/bash
# Builds a slim, standalone, decoder-only LGPL libholo_ffmpeg.dylib for macOS arm64
# using Apple VideoToolbox HW decode, SecureTransport TLS, and macOS SDK libxml2 + zlib.
# Zero third-party build tools required (only Apple clang + make + Xcode SDK).
#
#   tools/build-macos-ffmpeg.sh [out-dylib]
#
# Default output: ${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}/libholo_ffmpeg.dylib
set -euo pipefail

FFMPEG_VER=7.1.1
FFMPEG_URL="https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VER}.tar.xz"
FFMPEG_SHA256=733984395e0dbbe5c046abda2dc49a5544e7e0e1e2366bba849222ae9e3a03b1

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}"
SRC_CACHE="$CACHE/src"
WORK="${HOLO_MACOS_FFMPEG_WORK:-$HOME/.cache/holo-macos-ffmpeg-build}"
OUT="${1:-$CACHE/libholo_ffmpeg.dylib}"

mkdir -p "$SRC_CACHE" "$WORK" "$(dirname "$OUT")"

SDK="$(xcrun --show-sdk-path)"
NCPU="$(sysctl -n hw.ncpu 2>/dev/null || echo 4)"
MIN_MACOS="11.0"

FFMPEG_TXZ="$SRC_CACHE/ffmpeg-${FFMPEG_VER}.tar.xz"
if [ ! -f "$FFMPEG_TXZ" ]; then
    echo "== downloading ffmpeg-${FFMPEG_VER}.tar.xz"
    curl -fsSL --max-time 600 -o "$FFMPEG_TXZ.tmp" "$FFMPEG_URL"
    mv -f "$FFMPEG_TXZ.tmp" "$FFMPEG_TXZ"
fi
echo "$FFMPEG_SHA256  $FFMPEG_TXZ" | shasum -a 256 -c --quiet

# Synthesize a tiny pkg-config shim for macOS SDK's built-in libxml2 so FFmpeg configure
# finds it even when Homebrew / pkg-config are not installed.
PC_BIN="$WORK/pc-bin"
mkdir -p "$PC_BIN"
cat > "$PC_BIN/pkg-config" <<EOF
#!/bin/sh
case "\$*" in
  *--version*) echo "0.29.2"; exit 0 ;;
  *--exists*libxml-2.0*) exit 0 ;;
  *--cflags*libxml-2.0*) echo "-I${SDK}/usr/include/libxml2"; exit 0 ;;
  *--libs*libxml-2.0*) echo "-lxml2"; exit 0 ;;
  *) exit 1 ;;
esac
EOF
chmod +x "$PC_BIN/pkg-config"

FF_PREFIX="$WORK/ffmpeg-prefix"
if [ ! -f "$FF_PREFIX/lib/libavcodec.a" ] || [ ! -f "$WORK/.ffmpeg-${FFMPEG_VER}-macos-v1-ok" ]; then
    echo "== building static LGPL FFmpeg ${FFMPEG_VER} (VideoToolbox + SecureTransport + DASH + HLS fMP4 seek) for macOS arm64"
    rm -rf "$WORK/ffmpeg-${FFMPEG_VER}" "$FF_PREFIX" "$WORK/.ffmpeg-${FFMPEG_VER}-macos-v1-ok"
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
            --enable-libxml2 \
            --enable-network \
            --enable-securetransport \
            --enable-videotoolbox \
            --enable-hwaccel=h264_videotoolbox,hevc_videotoolbox,vp9_videotoolbox,av1_videotoolbox,mpeg2_videotoolbox \
            --enable-protocol=file,http,https,tls,tcp,udp,crypto,hls,data,pipe,subfile,async \
            --enable-demuxer=matroska,mov,mpegts,mpegps,hls,dash,webm_dash_manifest,asf,ogg,flac,mp3,wav,ass,srt,webvtt,concat,avi,flv,ivf,m4v,h264,hevc,aac,ac3,eac3,dts \
            --enable-parser=h264,hevc,vp8,vp9,av1,aac,aac_latm,ac3,dca,flac,mpegaudio,opus,vorbis,mlp,mpeg4video,mpegvideo \
            --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,av1_frame_split,av1_metadata,vp9_superframe,null \
            --enable-decoder=h264,hevc,vp8,vp9,av1,mpeg4,mpeg2video,mpeg1video,vc1,wmv3,mjpeg,png,webp,aac,aac_latm,opus,vorbis,mp3,mp3float,mp2,flac,ac3,eac3,dca,truehd,mlp,alac,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_f32le,pcm_f64le,pcm_u8,pcm_alaw,pcm_mulaw,ass,ssa,subrip,srt,text,webvtt,movtext,pgssub,dvdsub,dvbsub \
            --extra-cflags="-O2 -arch arm64 -mmacosx-version-min=${MIN_MACOS} -isysroot ${SDK} -I${SDK}/usr/include/libxml2" \
            --extra-ldflags="-arch arm64 -mmacosx-version-min=${MIN_MACOS} -isysroot ${SDK}" \
            | tee "$WORK/configure.log"
        grep -q "^License: LGPL" "$WORK/configure.log" || { echo "FFmpeg not LGPL!" >&2; exit 1; }
        grep -q "libxml2" "$WORK/configure.log" || { echo "libxml2 not enabled!" >&2; exit 1; }
        grep -q "securetransport" "$WORK/configure.log" || { echo "securetransport not enabled!" >&2; exit 1; }
        grep -q "h264_videotoolbox" "$WORK/configure.log" || { echo "h264_videotoolbox not enabled!" >&2; exit 1; }
        grep -q "hevc_videotoolbox" "$WORK/configure.log" || { echo "hevc_videotoolbox not enabled!" >&2; exit 1; }
        make -j"$NCPU"
        make install
        touch "$WORK/.ffmpeg-${FFMPEG_VER}-macos-v1-ok"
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
