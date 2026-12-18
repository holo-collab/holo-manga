#!/bin/bash
# Builds a slim, standalone, decoder-only LGPL libholo_ffmpeg.so for Linux x86_64
# with NVIDIA NVDEC (header-only ffnvcodec, runtime dlopen), VAAPI (libva.so.2 + libva-drm.so.2),
# static zlib, and static slim libxml2 (MPEG-DASH).
#
#   tools/build-linux-ffmpeg.sh [out-so]
#
# Default output: ${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}/libholo_ffmpeg.so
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

NV_HEADERS_VER=12.2.72.0
NV_HEADERS_URL="https://github.com/FFmpeg/nv-codec-headers/releases/download/n${NV_HEADERS_VER}/nv-codec-headers-${NV_HEADERS_VER}.tar.gz"

LIBVA_VER=2.22.0
LIBVA_URL="https://github.com/intel/libva/releases/download/${LIBVA_VER}/libva-${LIBVA_VER}.tar.bz2"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}"
SRC_CACHE="$CACHE/src"
WORK="${HOLO_LINUX_FFMPEG_WORK:-$HOME/.cache/holo-linux-ffmpeg-build}"
OUT="${1:-$CACHE/libholo_ffmpeg.so}"

mkdir -p "$SRC_CACHE" "$WORK" "$(dirname "$OUT")"

command -v gcc >/dev/null || { echo "missing gcc" >&2; exit 1; }
command -v nasm >/dev/null || { echo "missing nasm" >&2; exit 1; }
command -v cmake >/dev/null || { echo "missing cmake" >&2; exit 1; }
command -v ninja >/dev/null || { echo "missing ninja" >&2; exit 1; }

fetch() {
    local url=$1 sha=$2 dest=$3
    if [ ! -f "$dest" ]; then
        echo "== downloading $(basename "$dest")"
        curl -fsSL --max-time 600 -o "$dest.tmp" "$url"
        mv -f "$dest.tmp" "$dest"
    fi
    if [ -n "$sha" ]; then
        echo "$sha  $dest" | sha256sum -c --quiet
    fi
}

ZLIB_TGZ="$SRC_CACHE/zlib-${ZLIB_VER}.tar.gz"
LIBXML2_TXZ="$SRC_CACHE/libxml2-${LIBXML2_VER}.tar.xz"
FFMPEG_TXZ="$SRC_CACHE/ffmpeg-${FFMPEG_VER}.tar.xz"
NV_TGZ="$SRC_CACHE/nv-codec-headers-${NV_HEADERS_VER}.tar.gz"
LIBVA_TBZ="$SRC_CACHE/libva-${LIBVA_VER}.tar.bz2"

fetch "$ZLIB_URL" "$ZLIB_SHA256" "$ZLIB_TGZ"
fetch "$LIBXML2_URL" "$LIBXML2_SHA256" "$LIBXML2_TXZ"
fetch "$FFMPEG_URL" "$FFMPEG_SHA256" "$FFMPEG_TXZ"
fetch "$NV_HEADERS_URL" "" "$NV_TGZ"
fetch "$LIBVA_URL" "" "$LIBVA_TBZ"

ZLIB_PREFIX="$WORK/zlib-prefix"
XML2_PREFIX="$WORK/libxml2-prefix"
NV_PREFIX="$WORK/nv-prefix"
VA_PREFIX="$WORK/va-prefix"
FF_PREFIX="$WORK/ffmpeg-prefix"

if [ ! -f "$ZLIB_PREFIX/lib/libz.a" ]; then
    echo "== building static PIC zlib ${ZLIB_VER} for linux"
    rm -rf "$WORK/zlib-${ZLIB_VER}" "$ZLIB_PREFIX"
    tar -xzf "$ZLIB_TGZ" -C "$WORK"
    (
        cd "$WORK/zlib-${ZLIB_VER}"
        CFLAGS="-O2 -fPIC -ffunction-sections -fdata-sections" ./configure --prefix="$ZLIB_PREFIX" --static
        make -j"$(nproc)" install
    )
fi

if [ ! -f "$XML2_PREFIX/lib/libxml2.a" ]; then
    echo "== building static PIC slim libxml2 ${LIBXML2_VER} for linux (MPEG-DASH)"
    rm -rf "$WORK/libxml2-${LIBXML2_VER}" "$WORK/libxml2-build" "$XML2_PREFIX"
    tar -xf "$LIBXML2_TXZ" -C "$WORK"
    cmake -S "$WORK/libxml2-${LIBXML2_VER}" -B "$WORK/libxml2-build" -G Ninja \
        -DCMAKE_INSTALL_PREFIX="$XML2_PREFIX" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_C_FLAGS="-O2 -fPIC -ffunction-sections -fdata-sections" \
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
Description: libXML library (static slim linux)
Libs: -L\${libdir} -lxml2 -lm
Cflags: -I\${includedir} -I\${includedir}/libxml2
EOF
fi

if [ ! -f "$NV_PREFIX/lib/pkgconfig/ffnvcodec.pc" ]; then
    echo "== installing header-only nv-codec-headers ${NV_HEADERS_VER}"
    rm -rf "$WORK/nv-codec-headers-${NV_HEADERS_VER}" "$NV_PREFIX"
    tar -xzf "$NV_TGZ" -C "$WORK"
    make -C "$WORK/nv-codec-headers-${NV_HEADERS_VER}" PREFIX="$NV_PREFIX" install
fi

VA_FLAGS=()
VA_LINK=()
LIBVA_SO=$(ldconfig -p | awk '/libva\.so\.2 .*x86-64/ {print $NF; exit}')
LIBVA_DRM_SO=$(ldconfig -p | awk '/libva-drm\.so\.2 .*x86-64/ {print $NF; exit}')
if [ -n "${LIBVA_SO:-}" ] && [ -n "${LIBVA_DRM_SO:-}" ]; then
    if [ ! -f "$VA_PREFIX/lib/pkgconfig/libva-drm.pc" ]; then
        echo "== staging libva ${LIBVA_VER} headers + runtime SONAME links"
        rm -rf "$WORK/libva-${LIBVA_VER}" "$VA_PREFIX"
        tar -xjf "$LIBVA_TBZ" -C "$WORK"
        mkdir -p "$VA_PREFIX/include/va" "$VA_PREFIX/lib/pkgconfig"
        cp "$WORK/libva-${LIBVA_VER}/va/"*.h "$VA_PREFIX/include/va/"
        cp "$WORK/libva-${LIBVA_VER}/va/drm/va_drm.h" "$VA_PREFIX/include/va/"
        sed \
            -e 's/@VA_API_MAJOR_VERSION@/1/g' \
            -e 's/@VA_API_MINOR_VERSION@/22/g' \
            -e 's/@VA_API_MICRO_VERSION@/0/g' \
            -e 's/@VA_API_VERSION@/1.22.0/g' \
            "$WORK/libva-${LIBVA_VER}/va/va_version.h.in" > "$VA_PREFIX/include/va/va_version.h"
        ln -sf "$LIBVA_SO" "$VA_PREFIX/lib/libva.so"
        ln -sf "$LIBVA_DRM_SO" "$VA_PREFIX/lib/libva-drm.so"
        cat > "$VA_PREFIX/lib/pkgconfig/libva.pc" <<EOF
prefix=$VA_PREFIX
exec_prefix=\${prefix}
libdir=\${exec_prefix}/lib
includedir=\${prefix}/include

Name: libva
Description: Userspace Video Acceleration (VA) interface
Version: 1.22.0
Libs: -L\${libdir} -lva
Cflags: -I\${includedir}
EOF
        cat > "$VA_PREFIX/lib/pkgconfig/libva-drm.pc" <<EOF
prefix=$VA_PREFIX
exec_prefix=\${prefix}
libdir=\${exec_prefix}/lib
includedir=\${prefix}/include

Name: libva-drm
Description: Userspace Video Acceleration (VA) drm interface
Requires: libva
Version: 1.22.0
Libs: -L\${libdir} -lva-drm
Cflags: -I\${includedir}
EOF
    fi
    VA_FLAGS=(
        --enable-vaapi
        --enable-hwaccel=h264_vaapi,hevc_vaapi,vp9_vaapi,av1_vaapi,mpeg2_vaapi,vc1_vaapi,wmv3_vaapi
    )
    VA_LINK=(-L"$VA_PREFIX/lib" -lva -lva-drm)
fi

if [ ! -f "$FF_PREFIX/lib/libavcodec.a" ] || [ ! -f "$WORK/.ffmpeg-${FFMPEG_VER}-linux-v4-ok" ]; then
    echo "== building static PIC LGPL FFmpeg ${FFMPEG_VER} (NVDEC + VAAPI-DRM + DASH + HLS fMP4 seek) for linux"
    rm -rf "$WORK/ffmpeg-${FFMPEG_VER}" "$FF_PREFIX" "$WORK/.ffmpeg-${FFMPEG_VER}-linux-v1-ok" "$WORK/.ffmpeg-${FFMPEG_VER}-linux-v3-ok"
    tar -xf "$FFMPEG_TXZ" -C "$WORK"
    (
        cd "$WORK/ffmpeg-${FFMPEG_VER}"
        patch -p0 < "$ROOT/tools/windows-ffmpeg/ffmpeg-hls-fmp4-seek.patch"
        PKG_CONFIG_LIBDIR="$XML2_PREFIX/lib/pkgconfig:$NV_PREFIX/lib/pkgconfig:$VA_PREFIX/lib/pkgconfig" \
        PKG_CONFIG_PATH="$XML2_PREFIX/lib/pkgconfig:$NV_PREFIX/lib/pkgconfig:$VA_PREFIX/lib/pkgconfig" \
        ./configure \
            --prefix="$FF_PREFIX" \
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
            --enable-network \
            --enable-ffnvcodec \
            --enable-nvdec \
            --enable-cuvid \
            --enable-hwaccel=h264_nvdec,hevc_nvdec,vp9_nvdec,av1_nvdec,mpeg2_nvdec,vc1_nvdec,wmv3_nvdec \
            "${VA_FLAGS[@]}" \
            --enable-protocol=file,http,tcp,udp,crypto,hls,data,pipe,subfile,async \
            --enable-demuxer=matroska,mov,mpegts,mpegps,hls,dash,webm_dash_manifest,asf,ogg,flac,mp3,wav,ass,srt,webvtt,concat,avi,flv,ivf,m4v,h264,hevc,aac,ac3,eac3,dts \
            --enable-muxer=mp4,matroska \
            --enable-parser=h264,hevc,vp8,vp9,av1,aac,aac_latm,ac3,dca,flac,mpegaudio,opus,vorbis,mlp,mpeg4video,mpegvideo \
            --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,av1_frame_split,av1_metadata,vp9_superframe,null \
            --enable-decoder=h264,hevc,vp8,vp9,av1,mpeg4,mpeg2video,mpeg1video,vc1,wmv3,mjpeg,png,webp,aac,aac_latm,opus,vorbis,mp3,mp3float,mp2,flac,ac3,eac3,dca,truehd,mlp,alac,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_f32le,pcm_f64le,pcm_u8,pcm_alaw,pcm_mulaw,ass,ssa,subrip,srt,text,webvtt,movtext,pgssub,dvdsub,dvbsub \
            --extra-cflags="-O2 -fPIC -ffunction-sections -fdata-sections -I$ZLIB_PREFIX/include -I$XML2_PREFIX/include -I$XML2_PREFIX/include/libxml2 -I$NV_PREFIX/include -I$VA_PREFIX/include" \
            --extra-ldflags="-L$ZLIB_PREFIX/lib -L$XML2_PREFIX/lib -L$VA_PREFIX/lib" \
            | tee "$WORK/configure.log"
        grep -q "^License: LGPL" "$WORK/configure.log" || { echo "FFmpeg not LGPL!" >&2; exit 1; }
        grep -q "libxml2" "$WORK/configure.log" || { echo "libxml2 not enabled!" >&2; exit 1; }
        grep -q "h264_nvdec" "$WORK/configure.log" || { echo "h264_nvdec not enabled!" >&2; exit 1; }
        grep -q "hevc_nvdec" "$WORK/configure.log" || { echo "hevc_nvdec not enabled!" >&2; exit 1; }
        make -j"$(nproc)"
        make install
        touch "$WORK/.ffmpeg-${FFMPEG_VER}-linux-v4-ok"
    )
fi

echo "== linking $(basename "$OUT")"
gcc -shared -fPIC -O2 -fvisibility=hidden -ffunction-sections -fdata-sections \
    -I"$FF_PREFIX/include" -I"$ZLIB_PREFIX/include" -I"$XML2_PREFIX/include/libxml2" -I"$VA_PREFIX/include" -I"$NV_PREFIX/include" \
    "$ROOT/tools/windows-ffmpeg/holo_ff.c" \
    "$FF_PREFIX/lib/libavformat.a" \
    "$FF_PREFIX/lib/libavcodec.a" \
    "$FF_PREFIX/lib/libswresample.a" \
    "$FF_PREFIX/lib/libswscale.a" \
    "$FF_PREFIX/lib/libavutil.a" \
    "$XML2_PREFIX/lib/libxml2.a" \
    "$ZLIB_PREFIX/lib/libz.a" \
    -Wl,--gc-sections -Wl,--exclude-libs,ALL -s \
    "${VA_LINK[@]}" -lpthread -ldl -lm \
    -o "$OUT"

echo "== verifying ELF dependencies and markers"
readelf -d "$OUT" | grep NEEDED || true
grep -a -q "HOLO-FFMPEG-LGPL" "$OUT"
grep -a -q -- "-Dgpl=false" "$OUT"
ls -lh "$OUT"
