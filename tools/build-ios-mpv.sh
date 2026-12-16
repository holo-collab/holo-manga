#!/usr/bin/env bash
# Builds a slim, Apple-native LGPL static libmpv + FFmpeg bundle for iOS arm64.
#
# Why this exists instead of stock MPVKit (~45 MB binary):
#   - Uses Apple's native SecureTransport for HTTPS (drops GnuTLS + Nettle + Hogweed + GMP + OpenSSL + cacert.pem).
#   - Uses Apple's native VideoToolbox + AudioUnit + CoreText (drops Fontconfig).
#   - Disables Vulkan/shaderc/glslang/libdovi/lcms2 in libplacebo (iOS mpvplay.m uses OpenGL ES 3 only; drops ~19 MB).
#   - Disables libbluray, libuavs3d, Lua, encoders, muxers, and unused FFmpeg codecs/filters.
#   - Keeps full anime/manga fallback playback: MKV, WebM, MP4, HLS, DASH, H.264/HEVC (VideoToolbox HW + SW),
#     VP8/VP9, AV1 (libdav1d NEON), AAC/Opus/Vorbis/FLAC/MP3/AC3/EAC3/DTS/TrueHD, ASS/SRT/WebVTT/PGS.
#
# Usage (on a Mac with Xcode + cmake + ninja + python3):
#   bash tools/build-ios-mpv.sh [output_dir] [work_dir]
#   Default output_dir: $HOME/holo-mpv/slim
#   Then build iOS with: HOLO_MPV_DIR="$HOME/holo-mpv/slim" bash tools/bundle-ios.sh device
set -euo pipefail

OUT_DIR="${1:-$HOME/holo-mpv/slim}"
WORK="${2:-$HOME/holo-mpv/slim-build}"
IOS_MIN="${IOS_MIN:-16.0}"
JOBS="$(sysctl -n hw.ncpu 2>/dev/null || echo 8)"

SDK="$(xcrun --sdk iphoneos --show-sdk-path)"
CC="$(xcrun --sdk iphoneos -f clang)"
CXX="$(xcrun --sdk iphoneos -f clang++)"
AR="$(xcrun --sdk iphoneos -f ar)"
RANLIB="$(xcrun --sdk iphoneos -f ranlib)"
STRIP="$(xcrun --sdk iphoneos -f strip)"

PREFIX="$WORK/prefix"
SRC="$WORK/src"
TOOLS="$WORK/tools"
mkdir -p "$PREFIX/lib/pkgconfig" "$SRC" "$TOOLS/bin" "$OUT_DIR"

export PATH="$TOOLS/bin:$WORK/venv/bin:/usr/local/bin:/opt/homebrew/bin:$PATH"

# 1. Bootstrap Meson + Jinja2 (for libplacebo) + pkgconf (no Homebrew/sudo needed)
if [ ! -x "$WORK/venv/bin/meson" ]; then
    echo "== Bootstrapping Meson + Jinja2 in $WORK/venv"
    python3 -m venv "$WORK/venv"
    "$WORK/venv/bin/pip" install --quiet --upgrade pip
    "$WORK/venv/bin/pip" install --quiet meson jinja2
fi

if [ ! -x "$TOOLS/bin/pkg-config" ]; then
    echo "== Building host pkgconf"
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

# Provide SDK pkg-config files for Apple system libraries (zlib, bzip2, iconv, libxml2)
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

# Shared iOS arm64 flags (optimize for size + enable dead-stripping)
COMMON_FLAGS="-arch arm64 -isysroot $SDK -miphoneos-version-min=$IOS_MIN -Os -ffunction-sections -fdata-sections -fPIC"
CROSS_FILE="$WORK/ios-arm64.cross"
cat > "$CROSS_FILE" <<EOF
[binaries]
c = '$CC'
cpp = '$CXX'
objc = '$CC'
ar = '$AR'
strip = '$STRIP'
pkg-config = '$TOOLS/bin/pkg-config'

[built-in options]
c_args = ['-arch', 'arm64', '-isysroot', '$SDK', '-miphoneos-version-min=$IOS_MIN', '-Os', '-ffunction-sections', '-fdata-sections', '-fPIC']
cpp_args = ['-arch', 'arm64', '-isysroot', '$SDK', '-miphoneos-version-min=$IOS_MIN', '-Os', '-ffunction-sections', '-fdata-sections', '-fPIC']
objc_args = ['-arch', 'arm64', '-isysroot', '$SDK', '-miphoneos-version-min=$IOS_MIN', '-Os', '-ffunction-sections', '-fdata-sections', '-fPIC']
c_link_args = ['-arch', 'arm64', '-isysroot', '$SDK', '-miphoneos-version-min=$IOS_MIN']
cpp_link_args = ['-arch', 'arm64', '-isysroot', '$SDK', '-miphoneos-version-min=$IOS_MIN']
objc_link_args = ['-arch', 'arm64', '-isysroot', '$SDK', '-miphoneos-version-min=$IOS_MIN']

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
    if [ ! -d "$SRC/$dir" ]; then
        echo "== Fetching $dir"
        curl -fL --retry 5 --retry-delay 2 "$url" -o "$SRC/$archive.part"
        mv "$SRC/$archive.part" "$SRC/$archive"
        tar -xf "$SRC/$archive" -C "$SRC"
    fi
}

# 2. dav1d (fast ARM64 NEON AV1 software decoder for A15/A16 iPhones)
if [ ! -f "$PREFIX/lib/libdav1d.a" ]; then
    echo "== Building dav1d 1.5.1"
    fetch_tar "https://code.videolan.org/videolan/dav1d/-/archive/1.5.1/dav1d-1.5.1.tar.bz2" "dav1d-1.5.1" "dav1d.tar.bz2"
    rm -rf "$WORK/build-dav1d"
    meson setup "$WORK/build-dav1d" "$SRC/dav1d-1.5.1" \
        --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
        --default-library=static --buildtype=minsize \
        -Denable_tools=false -Denable_tests=false -Denable_examples=false -Denable_docs=false
    ninja -C "$WORK/build-dav1d" -j"$JOBS" install
fi

# 3. FFmpeg 7.1.1 (Apple SecureTransport HTTPS + VideoToolbox HW + dav1d + targeted anime/video codecs)
if [ ! -f "$PREFIX/lib/libavcodec.a" ]; then
    echo "== Building slim FFmpeg 7.1.1"
    fetch_tar "https://github.com/FFmpeg/FFmpeg/archive/refs/tags/n7.1.1.tar.gz" "FFmpeg-n7.1.1" "ffmpeg-n7.1.1.tar.gz"
    rm -rf "$WORK/build-ffmpeg" && mkdir -p "$WORK/build-ffmpeg"
    (
        cd "$WORK/build-ffmpeg"
        "$SRC/FFmpeg-n7.1.1/configure" \
            --prefix="$PREFIX" \
            --enable-cross-compile \
            --target-os=darwin \
            --arch=arm64 \
            --cc="$CC" \
            --cxx="$CXX" \
            --ar="$AR" \
            --ranlib="$RANLIB" \
            --strip="$STRIP" \
            --pkg-config="$TOOLS/bin/pkg-config" \
            --extra-cflags="$COMMON_FLAGS -I$PREFIX/include -I$SDK/usr/include/libxml2" \
            --extra-ldflags="-arch arm64 -isysroot $SDK -miphoneos-version-min=$IOS_MIN -L$PREFIX/lib" \
            --enable-static --disable-shared \
            --enable-pic --enable-small \
            --disable-programs --disable-doc --disable-debug --disable-symver \
            --disable-avdevice --disable-postproc --disable-everything \
            --enable-network --enable-zlib --enable-bzlib --enable-iconv \
            --enable-securetransport --enable-videotoolbox --enable-libdav1d --enable-libxml2 \
            --enable-protocol=http,https,tls,tcp,udp,file,crypto,data,hls,pipe,httpproxy,async,cache,subfile \
            --enable-demuxer=matroska,mov,mpegts,hls,dash,flv,ogg,webm_dash_manifest,mp3,flac,wav,srt,ass,webvtt,concat,image2,avi,asf,m4v,hevc,h264,aac,ac3,eac3,dts,mpegvideo,mpegps \
            --enable-decoder=h264,hevc,vp8,vp9,av1,libdav1d,mpeg4,mpeg2video,mjpeg,png,webp,aac,aac_latm,opus,vorbis,flac,mp3,mp3float,mp2,ac3,eac3,dca,truehd,mlp,alac,wmav2,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_f32le,pcm_u8,ass,ssa,subrip,srt,webvtt,movtext,pgssub,dvdsub,dvbsub,text \
            --enable-hwaccel=h264_videotoolbox,hevc_videotoolbox,vp9_videotoolbox,mpeg4_videotoolbox,mpeg2_videotoolbox,av1_videotoolbox \
            --enable-parser=h264,hevc,vp8,vp9,av1,aac,aac_latm,opus,vorbis,flac,mpegaudio,ac3,dca,mlp,mpeg4video,mpegvideo,mjpeg \
            --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata,null,vp9_superframe,av1_frame_split,av1_metadata \
            --enable-filter=scale,format,aformat,aresample,null,anull,copy,acopy,fifo,afifo,setpts,asetpts,trim,atrim,volume,atempo,yadif,fps,hflip,vflip,transpose,crop,pad,buffersrc,buffersink,abuffersrc,abuffersink
        make -j"$JOBS"
        make install
    )
fi

# 4. freetype (minimal, required by libass)
if [ ! -f "$PREFIX/lib/libfreetype.a" ]; then
    echo "== Building freetype 2.13.3"
    fetch_tar "https://github.com/freetype/freetype/archive/refs/tags/VER-2-13-3.tar.gz" "freetype-VER-2-13-3" "freetype-2.13.3.tar.gz"
    rm -rf "$WORK/build-freetype"
    meson setup "$WORK/build-freetype" "$SRC/freetype-VER-2-13-3" \
        --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
        --default-library=static --buildtype=minsize \
        -Dzlib=system -Dbzip2=disabled -Dpng=disabled -Dharfbuzz=disabled -Dbrotli=disabled -Dtests=disabled
    ninja -C "$WORK/build-freetype" -j"$JOBS" install
fi

# 5. fribidi (required by libass)
if [ ! -f "$PREFIX/lib/libfribidi.a" ]; then
    echo "== Building fribidi 1.0.16"
    fetch_tar "https://github.com/fribidi/fribidi/releases/download/v1.0.16/fribidi-1.0.16.tar.xz" "fribidi-1.0.16" "fribidi.tar.xz"
    rm -rf "$WORK/build-fribidi"
    meson setup "$WORK/build-fribidi" "$SRC/fribidi-1.0.16" \
        --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
        --default-library=static --buildtype=minsize \
        -Ddocs=false -Dbin=false -Dtests=false
    ninja -C "$WORK/build-fribidi" -j"$JOBS" install
fi

# 6. harfbuzz (CoreText + freetype, no ICU/glib/cairo)
if [ ! -f "$PREFIX/lib/libharfbuzz.a" ]; then
    echo "== Building harfbuzz 10.1.0"
    fetch_tar "https://github.com/harfbuzz/harfbuzz/releases/download/10.1.0/harfbuzz-10.1.0.tar.xz" "harfbuzz-10.1.0" "harfbuzz.tar.xz"
    rm -rf "$WORK/build-harfbuzz"
    meson setup "$WORK/build-harfbuzz" "$SRC/harfbuzz-10.1.0" \
        --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
        --default-library=static --buildtype=minsize \
        -Dglib=disabled -Dgobject=disabled -Dcairo=disabled -Dicu=disabled -Dgraphite2=disabled \
        -Dfreetype=enabled -Dcoretext=enabled -Dtests=disabled -Ddocs=disabled -Dutilities=disabled
    ninja -C "$WORK/build-harfbuzz" -j"$JOBS" install
fi

# 7. libass 0.17.3 (Apple CoreText font provider, no fontconfig)
if [ ! -f "$PREFIX/lib/libass.a" ]; then
    echo "== Building libass 0.17.3"
    fetch_tar "https://github.com/libass/libass/releases/download/0.17.3/libass-0.17.3.tar.xz" "libass-0.17.3" "libass.tar.xz"
    rm -rf "$WORK/build-libass"
    meson setup "$WORK/build-libass" "$SRC/libass-0.17.3" \
        --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
        --default-library=static --buildtype=minsize \
        -Dfontconfig=disabled -Dcoretext=enabled -Ddirectwrite=disabled -Dlibunibreak=disabled \
        -Dasm=disabled -Dtest=false -Dprofile=false
    ninja -C "$WORK/build-libass" -j"$JOBS" install
fi

# 8. libplacebo 7.349.0 (OpenGL ES only — NO Vulkan, NO shaderc, NO glslang, NO dovi, NO lcms2!)
if [ ! -f "$PREFIX/lib/libplacebo.a" ]; then
    echo "== Building slim libplacebo v7.349.0 (no shaderc/vulkan/dovi/lcms)"
    if [ ! -d "$SRC/libplacebo" ]; then
        git clone --depth 1 --branch v7.349.0 --recurse-submodules --shallow-submodules \
            https://code.videolan.org/videolan/libplacebo.git "$SRC/libplacebo"
    fi
    rm -rf "$WORK/build-libplacebo"
    meson setup "$WORK/build-libplacebo" "$SRC/libplacebo" \
        --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
        --default-library=static --buildtype=minsize \
        -Dopengl=enabled -Dgl-proc-addr=enabled \
        -Dvulkan=disabled -Dshaderc=disabled -Dglslang=disabled -Dd3d11=disabled \
        -Dlcms=disabled -Ddovi=disabled -Dlibdovi=disabled -Dxxhash=disabled -Dunwind=disabled \
        -Ddemos=false -Dtests=false -Dbench=false -Dfuzz=false
    ninja -C "$WORK/build-libplacebo" -j"$JOBS" install
fi

# 9. mpv 0.40.0 (libmpv static only, OpenGLES 3 + AudioUnit + VideoToolbox, no Lua/Bluray/Vulkan)
if [ ! -f "$PREFIX/lib/libmpv.a" ]; then
    echo "== Building slim libmpv 0.40.0"
    fetch_tar "https://github.com/mpv-player/mpv/archive/refs/tags/v0.40.0.tar.gz" "mpv-0.40.0" "mpv.tar.gz"
    rm -rf "$WORK/build-mpv"
    meson setup "$WORK/build-mpv" "$SRC/mpv-0.40.0" \
        --cross-file "$CROSS_FILE" --prefix="$PREFIX" \
        --default-library=static --buildtype=minsize \
        -Dlibmpv=true -Dcplayer=false \
        -Dcocoa=disabled -Dmacos-cocoa-cb=disabled -Dmacos-media-player=disabled -Dmacos-touchbar=disabled \
        -Dgl=enabled -Dios-gl=enabled -Dplain-gl=enabled -Degl=disabled \
        -Daudiounit=enabled -Dcoreaudio=disabled -Davfoundation=disabled \
        -Dvideotoolbox-gl=disabled -Dvideotoolbox-pl=disabled \
        -Dlua=disabled -Djavascript=disabled -Dlibbluray=disabled -Ddvdnav=disabled \
        -Duchardet=disabled -Drubberband=disabled -Dzimg=disabled -Dlcms2=disabled \
        -Dvulkan=disabled -Dswift-build=disabled -Dmanpage-build=disabled \
        -Dhtml-build=disabled -Dpdf-build=disabled -Diconv=enabled -Dzlib=enabled \
        -Dtests=false -Dfuzzers=false
    ninja -C "$WORK/build-mpv" -j"$JOBS" install
fi

# 10. Package into the exact layout crates/ios/build.rs expects
echo "== Staging slim iOS mpv bundle into $OUT_DIR"
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR/Libmpv.xcframework/ios-arm64/Libmpv.framework/Headers/mpv"
mkdir -p "$OUT_DIR/SlimLibs/ios-arm64"
cp "$PREFIX/lib/libmpv.a" "$OUT_DIR/Libmpv.xcframework/ios-arm64/Libmpv.framework/Libmpv"
"$STRIP" -S -x "$OUT_DIR/Libmpv.xcframework/ios-arm64/Libmpv.framework/Libmpv" || true
cp "$PREFIX/include/mpv/"*.h "$OUT_DIR/Libmpv.xcframework/ios-arm64/Libmpv.framework/Headers/mpv/"
for lib in "$PREFIX/lib/"lib*.a; do
    base="$(basename "$lib")"
    [ "$base" = "libmpv.a" ] && continue
    [ "$base" = "libharfbuzz-subset.a" ] && continue
    cp "$lib" "$OUT_DIR/SlimLibs/ios-arm64/$base"
    "$STRIP" -S -x "$OUT_DIR/SlimLibs/ios-arm64/$base" || true
done
touch "$OUT_DIR/SLIM_APPLE_TLS"

echo "=== Slim iOS static archive sizes ==="
ls -lhS "$OUT_DIR/Libmpv.xcframework/ios-arm64/Libmpv.framework/Libmpv" "$OUT_DIR/SlimLibs/ios-arm64/"*.a
du -sh "$OUT_DIR"
echo "SLIM_IOS_MPV_OK"
