#!/bin/bash
# Cross-compiles a slim, standalone, decoder-only LGPL holo-ffmpeg.dll for Windows x64
# using MinGW-w64 (win32 threads, static zlib, Windows Schannel TLS, no mingw runtime DLLs).
#
#   tools/build-windows-ffmpeg.sh [out-dll]
#
# Default output: ${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}/holo-ffmpeg.dll
set -euo pipefail

ZLIB_VER=1.3.1
ZLIB_URL="https://github.com/madler/zlib/releases/download/v${ZLIB_VER}/zlib-${ZLIB_VER}.tar.gz"
ZLIB_SHA256=9a93b2b7dfdac77ceba5a558a580e74667dd6fede4585b91eefb60f03b72df23

LIBXML2_VER=2.13.5
LIBXML2_URL="https://download.gnome.org/sources/libxml2/2.13/libxml2-${LIBXML2_VER}.tar.xz"
LIBXML2_SHA256=74fc163217a3964257d3be39af943e08861263c4231f9ef5b496b6f6d4c7b2b6

FFMPEG_VER=7.1.1
FFMPEG_URL="https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VER}.tar.xz"
FFMPEG_SHA256=733984395e0dbbe5c046abda2dc49a5544e7e0e1e2366bba849222ae9e3a03b1

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}"
SRC_CACHE="$CACHE/src"
WORK="${HOLO_WIN_FFMPEG_WORK:-$HOME/.cache/holo-win-ffmpeg-build}"
OUT="${1:-$CACHE/holo-ffmpeg.dll}"

mkdir -p "$SRC_CACHE" "$WORK" "$(dirname "$OUT")"

command -v x86_64-w64-mingw32-gcc-win32 >/dev/null || { echo "missing x86_64-w64-mingw32-gcc-win32" >&2; exit 1; }
command -v nasm >/dev/null || { echo "missing nasm" >&2; exit 1; }

fetch() {
    local url=$1 sha=$2 dest=$3
    if [ ! -f "$dest" ]; then
        echo "== downloading $(basename "$dest")"
        curl -fsSL --max-time 600 -o "$dest.tmp" "$url"
        mv -f "$dest.tmp" "$dest"
    fi
    echo "$sha  $dest" | sha256sum -c --quiet
}

ZLIB_TGZ="$SRC_CACHE/zlib-${ZLIB_VER}.tar.gz"
LIBXML2_TXZ="$SRC_CACHE/libxml2-${LIBXML2_VER}.tar.xz"
FFMPEG_TXZ="$SRC_CACHE/ffmpeg-${FFMPEG_VER}.tar.xz"
fetch "$ZLIB_URL" "$ZLIB_SHA256" "$ZLIB_TGZ"
fetch "$LIBXML2_URL" "$LIBXML2_SHA256" "$LIBXML2_TXZ"
fetch "$FFMPEG_URL" "$FFMPEG_SHA256" "$FFMPEG_TXZ"

ZLIB_PREFIX="$WORK/zlib-prefix"
XML2_PREFIX="$WORK/libxml2-prefix"
FF_PREFIX="$WORK/ffmpeg-prefix"

if [ ! -f "$ZLIB_PREFIX/lib/libz.a" ]; then
    echo "== building static zlib ${ZLIB_VER} for win64"
    rm -rf "$WORK/zlib-${ZLIB_VER}" "$ZLIB_PREFIX"
    tar -xzf "$ZLIB_TGZ" -C "$WORK"
    (
        cd "$WORK/zlib-${ZLIB_VER}"
        make -f win32/Makefile.gcc \
            PREFIX=x86_64-w64-mingw32- \
            CC=x86_64-w64-mingw32-gcc-win32 \
            AR=x86_64-w64-mingw32-ar \
            RANLIB=x86_64-w64-mingw32-ranlib \
            RC=x86_64-w64-mingw32-windres \
            -j"$(nproc)" libz.a
        mkdir -p "$ZLIB_PREFIX/lib" "$ZLIB_PREFIX/include"
        cp libz.a "$ZLIB_PREFIX/lib/"
        cp zlib.h zconf.h "$ZLIB_PREFIX/include/"
    )
fi

if [ ! -f "$XML2_PREFIX/lib/libxml2.a" ]; then
    echo "== building static slim libxml2 ${LIBXML2_VER} for win64 (MPEG-DASH)"
    rm -rf "$WORK/libxml2-${LIBXML2_VER}" "$WORK/libxml2-build" "$XML2_PREFIX"
    tar -xf "$LIBXML2_TXZ" -C "$WORK"
    cmake -S "$WORK/libxml2-${LIBXML2_VER}" -B "$WORK/libxml2-build" -G Ninja \
        -DCMAKE_SYSTEM_NAME=Windows \
        -DCMAKE_SYSTEM_PROCESSOR=x86_64 \
        -DCMAKE_C_COMPILER=x86_64-w64-mingw32-gcc-win32 \
        -DCMAKE_AR=/usr/bin/x86_64-w64-mingw32-ar \
        -DCMAKE_RANLIB=/usr/bin/x86_64-w64-mingw32-ranlib \
        -DCMAKE_INSTALL_PREFIX="$XML2_PREFIX" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_C_FLAGS="-O2 -ffunction-sections -fdata-sections -DLIBXML_STATIC" \
        -DBUILD_SHARED_LIBS=OFF \
        -DLIBXML2_WITH_TREE=ON \
        -DLIBXML2_WITH_THREADS=ON \
        -DLIBXML2_WITH_THREAD_ALLOC=OFF \
        -DLIBXML2_WITH_C14N=OFF \
        -DLIBXML2_WITH_CATALOG=OFF \
        -DLIBXML2_WITH_DEBUG=OFF \
        -DLIBXML2_WITH_FTP=OFF \
        -DLIBXML2_WITH_HTML=OFF \
        -DLIBXML2_WITH_HTTP=OFF \
        -DLIBXML2_WITH_ICONV=OFF \
        -DLIBXML2_WITH_ICU=OFF \
        -DLIBXML2_WITH_ISO8859X=ON \
        -DLIBXML2_WITH_LEGACY=OFF \
        -DLIBXML2_WITH_LZMA=OFF \
        -DLIBXML2_WITH_MODULES=OFF \
        -DLIBXML2_WITH_OUTPUT=OFF \
        -DLIBXML2_WITH_PATTERN=OFF \
        -DLIBXML2_WITH_PROGRAMS=OFF \
        -DLIBXML2_WITH_PUSH=OFF \
        -DLIBXML2_WITH_PYTHON=OFF \
        -DLIBXML2_WITH_READER=OFF \
        -DLIBXML2_WITH_REGEXPS=OFF \
        -DLIBXML2_WITH_SAX1=OFF \
        -DLIBXML2_WITH_SCHEMAS=OFF \
        -DLIBXML2_WITH_SCHEMATRON=OFF \
        -DLIBXML2_WITH_TESTS=OFF \
        -DLIBXML2_WITH_VALID=OFF \
        -DLIBXML2_WITH_WRITER=OFF \
        -DLIBXML2_WITH_XINCLUDE=OFF \
        -DLIBXML2_WITH_XPATH=OFF \
        -DLIBXML2_WITH_XPTR=OFF \
        -DLIBXML2_WITH_ZLIB=OFF
    ninja -C "$WORK/libxml2-build" -j"$(nproc)" install
    mkdir -p "$XML2_PREFIX/lib/pkgconfig"
    cat > "$XML2_PREFIX/lib/pkgconfig/libxml-2.0.pc" <<EOF
prefix=$XML2_PREFIX
exec_prefix=\${prefix}
libdir=\${exec_prefix}/lib
includedir=\${prefix}/include

Name: libXML
Version: ${LIBXML2_VER}
Description: libXML library (static slim win64)
Libs: -L\${libdir} -lxml2 -lbcrypt
Cflags: -I\${includedir} -I\${includedir}/libxml2 -DLIBXML_STATIC
EOF
fi

if [ ! -f "$FF_PREFIX/lib/libavcodec.a" ] || [ ! -f "$WORK/.ffmpeg-${FFMPEG_VER}-d3d11va-winhttp2-dash-v5-muxer-ok" ]; then
    echo "== building static LGPL FFmpeg ${FFMPEG_VER} (D3D11VA + Schannel TLS 1.3 + WinHTTP HTTP/2 + DASH + HLS fMP4 seek + bitmap subs + MP4/MKV muxers) for win64"
    rm -rf "$WORK/ffmpeg-${FFMPEG_VER}" "$FF_PREFIX" "$WORK/.ffmpeg-${FFMPEG_VER}-ok" "$WORK/.ffmpeg-${FFMPEG_VER}-d3d11va-ok" "$WORK/.ffmpeg-${FFMPEG_VER}-d3d11va-tls13-ok" "$WORK/.ffmpeg-${FFMPEG_VER}-d3d11va-winhttp2-hlsseek-ok" "$WORK/.ffmpeg-${FFMPEG_VER}-d3d11va-winhttp2-v2-ok" "$WORK/.ffmpeg-${FFMPEG_VER}-d3d11va-winhttp2-v3-ok" "$WORK/.ffmpeg-${FFMPEG_VER}-d3d11va-winhttp2-dash-v4-ok" "$WORK/.ffmpeg-${FFMPEG_VER}-d3d11va-winhttp2-dash-v5-muxer-ok"
    tar -xf "$FFMPEG_TXZ" -C "$WORK"
    (
        cd "$WORK/ffmpeg-${FFMPEG_VER}"
        cp "$ROOT/tools/windows-ffmpeg/winhttp_https.c" libavformat/winhttp_https.c
        patch -p0 < "$ROOT/tools/windows-ffmpeg/ffmpeg-schannel-tls13.patch"
        patch -p0 < "$ROOT/tools/windows-ffmpeg/ffmpeg-winhttp-https.patch"
        patch -p0 < "$ROOT/tools/windows-ffmpeg/ffmpeg-hls-fmp4-seek.patch"
        PKG_CONFIG_LIBDIR="$XML2_PREFIX/lib/pkgconfig" \
        PKG_CONFIG_PATH="$XML2_PREFIX/lib/pkgconfig" \
        ./configure \
            --prefix="$FF_PREFIX" \
            --arch=x86_64 \
            --target-os=mingw32 \
            --cross-prefix=x86_64-w64-mingw32- \
            --cc=x86_64-w64-mingw32-gcc-win32 \
            --cxx=x86_64-w64-mingw32-g++-win32 \
            --pkg-config=pkg-config \
            --pkg-config-flags="--static" \
            --enable-static \
            --disable-shared \
            --enable-w32threads \
            --disable-pthreads \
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
            --enable-network \
            --enable-schannel \
            --enable-d3d11va \
            --enable-hwaccel=h264_d3d11va,h264_d3d11va2,hevc_d3d11va,hevc_d3d11va2,vp9_d3d11va,vp9_d3d11va2,av1_d3d11va,av1_d3d11va2,mpeg2_d3d11va,mpeg2_d3d11va2,vc1_d3d11va,vc1_d3d11va2,wmv3_d3d11va,wmv3_d3d11va2 \
            --enable-protocol=file,http,https,tls,tcp,udp,crypto,hls,data,pipe,subfile,async \
            --enable-demuxer=matroska,mov,mpegts,mpegps,hls,dash,webm_dash_manifest,asf,ogg,flac,mp3,wav,ass,srt,webvtt,concat,avi,flv,ivf,m4v,h264,hevc,aac,ac3,eac3,dts \
            --enable-muxer=mp4,matroska \
            --enable-parser=h264,hevc,vp8,vp9,av1,aac,aac_latm,ac3,dca,flac,mpegaudio,opus,vorbis,mlp,mpeg4video,mpegvideo \
            --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,av1_frame_split,av1_metadata,vp9_superframe,null \
            --enable-decoder=h264,hevc,vp8,vp9,av1,mpeg4,mpeg2video,mpeg1video,vc1,wmv3,mjpeg,png,webp,aac,aac_latm,opus,vorbis,mp3,mp3float,mp2,flac,ac3,eac3,dca,truehd,mlp,alac,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_f32le,pcm_f64le,pcm_u8,pcm_alaw,pcm_mulaw,ass,ssa,subrip,srt,text,webvtt,movtext,pgssub,dvdsub,dvbsub \
            --extra-cflags="-O2 -ffunction-sections -fdata-sections -DLIBXML_STATIC -I$ZLIB_PREFIX/include -I$XML2_PREFIX/include -I$XML2_PREFIX/include/libxml2" \
            --extra-ldflags="-L$ZLIB_PREFIX/lib -L$XML2_PREFIX/lib" \
            | tee "$WORK/configure.log"
        grep -q "^License: LGPL" "$WORK/configure.log" || { echo "FFmpeg not LGPL!" >&2; exit 1; }
        grep -q "schannel" "$WORK/configure.log" || { echo "Schannel not enabled!" >&2; exit 1; }
        grep -q "libxml2" "$WORK/configure.log" || { echo "libxml2 not enabled!" >&2; exit 1; }
        grep -q "h264_d3d11va2" "$WORK/configure.log" || { echo "h264_d3d11va2 not enabled!" >&2; exit 1; }
        grep -q "hevc_d3d11va2" "$WORK/configure.log" || { echo "hevc_d3d11va2 not enabled!" >&2; exit 1; }
        grep -q "vp9_d3d11va2" "$WORK/configure.log" || { echo "vp9_d3d11va2 not enabled!" >&2; exit 1; }
        grep -q "av1_d3d11va2" "$WORK/configure.log" || { echo "av1_d3d11va2 not enabled!" >&2; exit 1; }
        make -j"$(nproc)"
        make install
        touch "$WORK/.ffmpeg-${FFMPEG_VER}-d3d11va-winhttp2-dash-v5-muxer-ok"
    )
fi

echo "== linking $(basename "$OUT")"
x86_64-w64-mingw32-gcc-win32 -shared -O2 -ffunction-sections -fdata-sections \
    -I"$FF_PREFIX/include" -I"$ZLIB_PREFIX/include" -I"$XML2_PREFIX/include/libxml2" \
    "$ROOT/tools/windows-ffmpeg/holo_ff.c" \
    "$FF_PREFIX/lib/libavformat.a" \
    "$FF_PREFIX/lib/libavcodec.a" \
    "$FF_PREFIX/lib/libswresample.a" \
    "$FF_PREFIX/lib/libswscale.a" \
    "$FF_PREFIX/lib/libavutil.a" \
    "$XML2_PREFIX/lib/libxml2.a" \
    "$ZLIB_PREFIX/lib/libz.a" \
    -static-libgcc -Wl,--gc-sections -Wl,--exclude-libs,ALL -s \
    -lws2_32 -lsecur32 -lcrypt32 -lbcrypt -lwinhttp -lole32 -luuid -ld3d11 -ldxgi \
    -o "$OUT"

echo "== verifying DLL imports and markers"
IMPORTS=$(x86_64-w64-mingw32-objdump -p "$OUT" | grep "DLL Name:" || true)
printf '%s\n' "$IMPORTS"
if printf '%s\n' "$IMPORTS" | grep -qiE "winpthread|libgcc|libstdc|msvcp"; then
    echo "ERROR: non-system runtime DLL dependency found!" >&2
    exit 1
fi
grep -a -q "HOLO-FFMPEG-LGPL" "$OUT"
grep -a -q -- "-Dgpl=false" "$OUT"

RAW_BYTES=$(wc -c < "$OUT")
ZIP_TMP=$(mktemp /tmp/holo-ff-zip.XXXXXX.zip)
trap 'rm -f "$ZIP_TMP"' EXIT
python3 - "$OUT" "$ZIP_TMP" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[2], 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    z.write(sys.argv[1], 'holo-ffmpeg.dll')
PY
ZIP_BYTES=$(wc -c < "$ZIP_TMP")
printf 'holo-ffmpeg.dll: raw=%s bytes (%.2f MiB), deflate=%s bytes (%.2f MiB)\n' \
    "$RAW_BYTES" "$(python3 -c "print($RAW_BYTES/1048576)")" \
    "$ZIP_BYTES" "$(python3 -c "print($ZIP_BYTES/1048576)")"
