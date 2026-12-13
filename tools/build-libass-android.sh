#!/usr/bin/env bash
# Cross-compiles real libass (with freetype + fribidi + harfbuzz, no fontconfig)
# as static libraries for Android arm64-v8a and armeabi-v7a (API 21).
# Output: third_party/libass-android/{arm64-v8a,armeabi-v7a}/{include,lib}
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${1:-$HOME/build-libass-android}"
SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
NDK="${ANDROID_NDK_HOME:-$SDK/ndk/28.2.13676358}"
OUT="$REPO/third_party/libass-android"
API=21
JOBS="$(nproc)"

[ -d "$NDK" ] || { echo "NDK not found at $NDK" >&2; exit 1; }
TC="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"

FREETYPE_VER=2.13.3
FRIBIDI_VER=1.0.16
HARFBUZZ_VER=10.1.0
LIBASS_VER=0.17.3

mkdir -p "$WORK/src" "$WORK/tar"

fetch() {
    local name="$1" url="$2"
    local dst="$WORK/tar/$name"
    if [ ! -f "$dst" ]; then
        echo "==> Downloading $name"
        curl -fsSL -L -o "$dst.tmp" "$url"
        mv "$dst.tmp" "$dst"
    fi
}

fetch "freetype-$FREETYPE_VER.tar.xz" "https://download.savannah.gnu.org/releases/freetype/freetype-$FREETYPE_VER.tar.xz"
fetch "fribidi-$FRIBIDI_VER.tar.xz" "https://github.com/fribidi/fribidi/releases/download/v$FRIBIDI_VER/fribidi-$FRIBIDI_VER.tar.xz"
fetch "harfbuzz-$HARFBUZZ_VER.tar.xz" "https://github.com/harfbuzz/harfbuzz/releases/download/$HARFBUZZ_VER/harfbuzz-$HARFBUZZ_VER.tar.xz"
fetch "libass-$LIBASS_VER.tar.xz" "https://github.com/libass/libass/releases/download/$LIBASS_VER/libass-$LIBASS_VER.tar.xz"

unpack() {
    local name="$1" dir="$2"
    if [ ! -d "$WORK/src/$dir" ]; then
        tar -C "$WORK/src" -xf "$WORK/tar/$name"
    fi
}

unpack "freetype-$FREETYPE_VER.tar.xz" "freetype-$FREETYPE_VER"
unpack "fribidi-$FRIBIDI_VER.tar.xz" "fribidi-$FRIBIDI_VER"
unpack "harfbuzz-$HARFBUZZ_VER.tar.xz" "harfbuzz-$HARFBUZZ_VER"
unpack "libass-$LIBASS_VER.tar.xz" "libass-$LIBASS_VER"

build_abi() {
    local ABI="$1"
    local HOST="$2"
    local CLANG_PREFIX="$3"
    local PREFIX="$OUT/$ABI"
    local BDIR="$WORK/build-$ABI"

    if [ -f "$PREFIX/lib/libass.a" ] && [ -f "$PREFIX/lib/libharfbuzz.a" ] && [ -f "$PREFIX/lib/libfribidi.a" ] && [ -f "$PREFIX/lib/libfreetype.a" ]; then
        echo "==> $ABI already built in $PREFIX"
        return 0
    fi

    echo "========================================"
    echo "==> Building libass stack for $ABI"
    echo "========================================"
    rm -rf "$BDIR" "$PREFIX"
    mkdir -p "$BDIR" "$PREFIX"

    export CC="$TC/${CLANG_PREFIX}${API}-clang"
    export CXX="$TC/${CLANG_PREFIX}${API}-clang++"
    export AR="$TC/llvm-ar"
    export RANLIB="$TC/llvm-ranlib"
    export STRIP="$TC/llvm-strip"
    export NM="$TC/llvm-nm"
    export CFLAGS="-O2 -fPIC"
    export CXXFLAGS="-O2 -fPIC"
    export LDFLAGS=""
    export PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig"
    export PKG_CONFIG_LIBDIR="$PREFIX/lib/pkgconfig"

    # 1. FreeType (CMake, static, no harfbuzz/png/bzip2/brotli)
    echo "==> [$ABI] freetype $FREETYPE_VER"
    cmake -G Ninja -S "$WORK/src/freetype-$FREETYPE_VER" -B "$BDIR/freetype" \
        -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
        -DANDROID_ABI="$ABI" \
        -DANDROID_PLATFORM="android-$API" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX="$PREFIX" \
        -DBUILD_SHARED_LIBS=OFF \
        -DFT_DISABLE_HARFBUZZ=ON \
        -DFT_DISABLE_BZIP2=ON \
        -DFT_DISABLE_PNG=ON \
        -DFT_DISABLE_BROTLI=ON \
        -DFT_DISABLE_ZLIB=OFF
    cmake --build "$BDIR/freetype" -j"$JOBS"
    cmake --install "$BDIR/freetype"

    # 2. FriBidi (autotools, static)
    echo "==> [$ABI] fribidi $FRIBIDI_VER"
    mkdir -p "$BDIR/fribidi"
    (
        cd "$BDIR/fribidi"
        "$WORK/src/fribidi-$FRIBIDI_VER/configure" \
            --host="$HOST" \
            --prefix="$PREFIX" \
            --enable-static --disable-shared \
            --disable-docs --disable-debug
        make -j"$JOBS"
        make install
    )

    # 3. HarfBuzz (CMake, static, with FreeType)
    echo "==> [$ABI] harfbuzz $HARFBUZZ_VER"
    cmake -G Ninja -S "$WORK/src/harfbuzz-$HARFBUZZ_VER" -B "$BDIR/harfbuzz" \
        -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
        -DANDROID_ABI="$ABI" \
        -DANDROID_PLATFORM="android-$API" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX="$PREFIX" \
        -DCMAKE_PREFIX_PATH="$PREFIX" \
        -DBUILD_SHARED_LIBS=OFF \
        -DHB_HAVE_FREETYPE=ON \
        -DHB_HAVE_GLIB=OFF \
        -DHB_HAVE_GOBJECT=OFF \
        -DHB_HAVE_ICU=OFF \
        -DHB_HAVE_GRAPHITE2=OFF \
        -DHB_BUILD_SUBSET=OFF \
        -DHB_BUILD_TESTS=OFF \
        -DFREETYPE_INCLUDE_DIRS="$PREFIX/include/freetype2" \
        -DFREETYPE_LIBRARY="$PREFIX/lib/libfreetype.a"
    cmake --build "$BDIR/harfbuzz" -j"$JOBS"
    cmake --install "$BDIR/harfbuzz"

    if [ ! -f "$PREFIX/lib/pkgconfig/harfbuzz.pc" ]; then
        mkdir -p "$PREFIX/lib/pkgconfig"
        cat > "$PREFIX/lib/pkgconfig/harfbuzz.pc" <<PC
prefix=$PREFIX
exec_prefix=\${prefix}
libdir=\${prefix}/lib
includedir=\${prefix}/include

Name: harfbuzz
Description: HarfBuzz text shaping library
Version: $HARFBUZZ_VER
Libs: -L\${libdir} -lharfbuzz -lm
Cflags: -I\${includedir}/harfbuzz
PC
    fi

    # 4. libass (autotools, static, no fontconfig)
    echo "==> [$ABI] libass $LIBASS_VER"
    mkdir -p "$BDIR/libass"
    (
        cd "$BDIR/libass"
        "$WORK/src/libass-$LIBASS_VER/configure" \
            --host="$HOST" \
            --prefix="$PREFIX" \
            --enable-static --disable-shared \
            --disable-fontconfig \
            --disable-require-system-font-provider \
            --disable-asm \
            --disable-libunibreak \
            FREETYPE_CFLAGS="-I$PREFIX/include/freetype2" \
            FREETYPE_LIBS="-L$PREFIX/lib -lfreetype -lz" \
            FRIBIDI_CFLAGS="-I$PREFIX/include/fribidi" \
            FRIBIDI_LIBS="-L$PREFIX/lib -lfribidi" \
            HARFBUZZ_CFLAGS="-I$PREFIX/include/harfbuzz" \
            HARFBUZZ_LIBS="-L$PREFIX/lib -lharfbuzz"
        make -j"$JOBS"
        make install
    )

    ls -lh "$PREFIX/lib/"*.a
}

build_abi arm64-v8a aarch64-linux-android aarch64-linux-android
build_abi armeabi-v7a arm-linux-androideabi armv7a-linux-androideabi
echo "==> Done! Static libs installed in $OUT"
