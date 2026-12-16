#!/usr/bin/env bash
# Cross-compiles real libass 0.17.3 (DirectWrite + FreeType + HarfBuzz + FriBidi + x86_64 NASM SIMD)
# as static MSVC (/MD) libraries for x86_64-pc-windows-msvc using clang-cl + cargo-xwin SDK.
#
#   tools/build-libass-windows.sh [out-prefix]
#
# Default output: ${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}/libass-win64
set -euo pipefail

CACHE="${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}"
SRC_CACHE="$CACHE/src"
OUT="${1:-$CACHE/libass-win64}"
WORK="${HOLO_WIN_LIBASS_WORK:-$HOME/.cache/holo-win-libass-build}"
XWIN="${XWIN_CACHE_DIR:-$HOME/.cache/cargo-xwin/xwin}"
JOBS="$(nproc)"

FREETYPE_VER=2.13.3
FRIBIDI_VER=1.0.16
HARFBUZZ_VER=10.1.0
LIBASS_VER=0.17.3

[ -d "$XWIN/crt/include" ] || { echo "xwin SDK not found at $XWIN (run cargo xwin check first)" >&2; exit 1; }
for tool in clang-cl llvm-lib lld-link cmake ninja nasm; do
    command -v "$tool" >/dev/null || { echo "missing $tool" >&2; exit 1; }
done

if [ -f "$OUT/lib/ass.lib" ] && [ -f "$OUT/lib/harfbuzz.lib" ] && [ -f "$OUT/lib/fribidi.lib" ] && [ -f "$OUT/lib/freetype.lib" ]; then
    echo "==> Windows libass already built in $OUT"
    ls -lh "$OUT/lib/"*.lib
    exit 0
fi

mkdir -p "$SRC_CACHE" "$WORK/src" "$OUT/lib" "$OUT/include/ass" "$OUT/include/fribidi"

fetch() {
    local name="$1" url="$2"
    local dst="$SRC_CACHE/$name"
    if [ ! -f "$dst" ] && [ -f "$HOME/build-libass-android/tar/$name" ]; then
        cp "$HOME/build-libass-android/tar/$name" "$dst"
    fi
    if [ ! -f "$dst" ]; then
        echo "==> Downloading $name"
        curl -fsSL --retry 5 -L -o "$dst.tmp" "$url"
        mv -f "$dst.tmp" "$dst"
    fi
}

fetch "freetype-$FREETYPE_VER.tar.xz" "https://github.com/freetype/freetype/archive/refs/tags/VER-${FREETYPE_VER//./-}.tar.gz"
fetch "fribidi-$FRIBIDI_VER.tar.xz" "https://github.com/fribidi/fribidi/releases/download/v$FRIBIDI_VER/fribidi-$FRIBIDI_VER.tar.xz"
fetch "harfbuzz-$HARFBUZZ_VER.tar.xz" "https://github.com/harfbuzz/harfbuzz/releases/download/$HARFBUZZ_VER/harfbuzz-$HARFBUZZ_VER.tar.xz"
fetch "libass-$LIBASS_VER.tar.xz" "https://github.com/libass/libass/releases/download/$LIBASS_VER/libass-$LIBASS_VER.tar.xz"

unpack() {
    local name="$1" dir="$2"
    if [ ! -d "$WORK/src/$dir" ]; then
        tar -C "$WORK/src" -xf "$SRC_CACHE/$name"
    fi
}

unpack "freetype-$FREETYPE_VER.tar.xz" "freetype-$FREETYPE_VER"
unpack "fribidi-$FRIBIDI_VER.tar.xz" "fribidi-$FRIBIDI_VER"
unpack "harfbuzz-$HARFBUZZ_VER.tar.xz" "harfbuzz-$HARFBUZZ_VER"
unpack "libass-$LIBASS_VER.tar.xz" "libass-$LIBASS_VER"

CRT_INC="$XWIN/crt/include"
UCRT_INC="$XWIN/sdk/include/ucrt"
UM_INC="$XWIN/sdk/include/um"
SHARED_INC="$XWIN/sdk/include/shared"
CRT_LIB="$XWIN/crt/lib/x86_64"
UCRT_LIB="$XWIN/sdk/lib/ucrt/x86_64"
UM_LIB="$XWIN/sdk/lib/um/x86_64"

SYS_INC_FLAGS="-imsvc $CRT_INC -imsvc $UCRT_INC -imsvc $UM_INC -imsvc $SHARED_INC"
SYS_LIB_FLAGS="/libpath:$CRT_LIB /libpath:$UCRT_LIB /libpath:$UM_LIB"

TOOLCHAIN="$WORK/xwin-toolchain.cmake"
cat > "$TOOLCHAIN" <<EOF
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR AMD64)
set(CMAKE_C_COMPILER clang-cl)
set(CMAKE_CXX_COMPILER clang-cl)
set(CMAKE_AR llvm-lib)
set(CMAKE_LINKER lld-link)
set(CMAKE_C_COMPILER_TARGET x86_64-pc-windows-msvc)
set(CMAKE_CXX_COMPILER_TARGET x86_64-pc-windows-msvc)
set(CMAKE_TRY_COMPILE_TARGET_TYPE STATIC_LIBRARY)
set(CMAKE_C_FLAGS_INIT "--target=x86_64-pc-windows-msvc /MT /O2 /DNDEBUG -Wno-unused-command-line-argument $SYS_INC_FLAGS")
set(CMAKE_CXX_FLAGS_INIT "--target=x86_64-pc-windows-msvc /MT /O2 /DNDEBUG /EHsc -Wno-unused-command-line-argument $SYS_INC_FLAGS")
set(CMAKE_RC_FLAGS_INIT "-I$UM_INC -I$SHARED_INC -I$UCRT_INC -I$CRT_INC")
set(CMAKE_EXE_LINKER_FLAGS_INIT "$SYS_LIB_FLAGS")
set(CMAKE_SHARED_LINKER_FLAGS_INIT "$SYS_LIB_FLAGS")
set(CMAKE_RC_COMPILER_WORKS 1)
EOF

# 1. FreeType 2.13.3 (CMake, static, built-in internal zlib, no harfbuzz/png/bzip2/brotli)
if [ ! -f "$OUT/lib/freetype.lib" ]; then
echo "==> [win64] freetype $FREETYPE_VER"
rm -rf "$WORK/build-freetype"
cmake -G Ninja -S "$WORK/src/freetype-$FREETYPE_VER" -B "$WORK/build-freetype" \
    -DCMAKE_TOOLCHAIN_FILE="$TOOLCHAIN" \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="$OUT" \
    -DBUILD_SHARED_LIBS=OFF \
    -DFT_DISABLE_HARFBUZZ=ON \
    -DFT_DISABLE_BZIP2=ON \
    -DFT_DISABLE_PNG=ON \
    -DFT_DISABLE_BROTLI=ON \
    -DFT_DISABLE_ZLIB=ON
cmake --build "$WORK/build-freetype" -j"$JOBS"
cmake --install "$WORK/build-freetype"
fi

# 2. FriBidi 1.0.16 (direct clang-cl static build using pre-generated .tab.i tables)
if [ ! -f "$OUT/lib/fribidi.lib" ]; then
echo "==> [win64] fribidi $FRIBIDI_VER"
FB_SRC="$WORK/src/fribidi-$FRIBIDI_VER/lib"
FB_BUILD="$WORK/build-fribidi"
rm -rf "$FB_BUILD"
mkdir -p "$FB_BUILD"
cat > "$FB_BUILD/config.h" <<EOF
#define HAVE_STRING_H 1
#define HAVE_STRINGIZE 1
#define HAVE_STDLIB_H 1
#define HAVE_MEMORY_H 1
#define HAVE_INTTYPES_H 1
#define HAVE_STDINT_H 1
#define HAVE_MEMMOVE 1
#define HAVE_MEMSET 1
#define HAVE_STRDUP 1
#define STDC_HEADERS 1
#define FRIBIDI_USE_GLIB 0
#define SIZEOF_INT 4
EOF
cat > "$FB_BUILD/fribidi-config.h" <<EOF
#ifndef FRIBIDI_CONFIG_H
#define FRIBIDI_CONFIG_H
#define FRIBIDI "fribidi"
#define FRIBIDI_NAME "GNU FriBidi"
#define FRIBIDI_BUGREPORT "https://github.com/fribidi/fribidi/issues/new"
#define FRIBIDI_VERSION "$FRIBIDI_VER"
#define FRIBIDI_MAJOR_VERSION 1
#define FRIBIDI_MINOR_VERSION 0
#define FRIBIDI_MICRO_VERSION 16
#define FRIBIDI_INTERFACE_VERSION 4
#define FRIBIDI_INTERFACE_VERSION_STRING "4"
#define FRIBIDI_SIZEOF_INT 4
#define FRIBIDI_BUILT_WITH_MSVC
#endif
EOF
cp "$FB_BUILD/fribidi-config.h" "$OUT/include/fribidi/"
cp "$FB_SRC/"fribidi*.h "$OUT/include/fribidi/"

FB_OBJS=()
for c in "$FB_SRC"/*.c; do
    base="$(basename "$c" .c)"
    obj="$FB_BUILD/$base.obj"
    FB_OBJS+=("$obj")
    clang-cl --target=x86_64-pc-windows-msvc /MT /O2 /DNDEBUG /nologo /c \
        -Wno-unused-command-line-argument -Wno-deprecated-declarations \
        -imsvc "$CRT_INC" -imsvc "$UCRT_INC" -imsvc "$UM_INC" -imsvc "$SHARED_INC" \
        -I"$FB_BUILD" -I"$FB_SRC" \
        -DHAVE_CONFIG_H -DFRIBIDI_LIB_STATIC -DFRIBIDI_BUILD \
        "$c" /Fo"$obj"
done
llvm-lib /nologo /out:"$OUT/lib/fribidi.lib" "${FB_OBJS[@]}"
fi

# 3. HarfBuzz 10.1.0 (direct single-TU clang-cl static build with FreeType)
if [ ! -f "$OUT/lib/harfbuzz.lib" ]; then
echo "==> [win64] harfbuzz $HARFBUZZ_VER"
HB_SRC="$WORK/src/harfbuzz-$HARFBUZZ_VER/src"
HB_BUILD="$WORK/build-harfbuzz"
rm -rf "$HB_BUILD"
mkdir -p "$HB_BUILD" "$OUT/include/harfbuzz"
cp "$HB_SRC/"hb*.h "$OUT/include/harfbuzz/"
clang-cl --target=x86_64-pc-windows-msvc /MT /O2 /DNDEBUG /nologo /c /TP /EHsc /bigobj \
    -Wno-unused-command-line-argument -Wno-deprecated-declarations \
    -imsvc "$CRT_INC" -imsvc "$UCRT_INC" -imsvc "$UM_INC" -imsvc "$SHARED_INC" \
    -I"$HB_SRC" -I"$OUT/include/freetype2" \
    -DHAVE_FREETYPE=1 -DHAVE_FT_GET_VAR_BLEND_COORDINATES=1 \
    -DHAVE_FT_SET_VAR_BLEND_COORDINATES=1 -DHAVE_FT_DONE_MM_VAR=1 \
    -DHB_NO_MT=0 -D_CRT_SECURE_NO_WARNINGS \
    "$HB_SRC/harfbuzz.cc" /Fo"$HB_BUILD/harfbuzz.obj"
llvm-lib /nologo /out:"$OUT/lib/harfbuzz.lib" "$HB_BUILD/harfbuzz.obj"
fi

# 4. libass 0.17.3 (direct clang-cl + nasm win64 static build with DirectWrite + SIMD)
echo "==> [win64] libass $LIBASS_VER (DirectWrite + x86_64 SIMD)"
LA_SRC="$WORK/src/libass-$LIBASS_VER/libass"
LA_BUILD="$WORK/build-libass"
rm -rf "$LA_BUILD"
mkdir -p "$LA_BUILD"
cat > "$LA_BUILD/config.h" <<EOF
#define CONFIG_ASM 1
#define CONFIG_DIRECTWRITE 1
#define CONFIG_FREETYPE 1
#define CONFIG_FRIBIDI 1
#define CONFIG_HARFBUZZ 1
#define CONFIG_LARGE_TILES 0
#define CONFIG_SOURCEVERSION "$LIBASS_VER"
#define HAVE_STDINT_H 1
#define HAVE_INTTYPES_H 1
#define HAVE_STRDUP 1
#define HAVE_STAT 1
#define ARCH_X86 1
#define ARCH_X86_64 1
EOF

cp "$LA_SRC/ass.h" "$LA_SRC/ass_types.h" "$OUT/include/ass/"

LA_CS=(
    c/c_be_blur.c c/c_blend_bitmaps.c c/c_blur.c c/c_rasterizer.c
    ass.c ass_bitmap.c ass_bitmap_engine.c ass_blur.c ass_cache.c
    ass_directwrite.c ass_drawing.c ass_filesystem.c ass_font.c
    ass_fontselect.c ass_library.c ass_outline.c ass_parse.c
    ass_rasterizer.c ass_render.c ass_render_api.c ass_shaper.c
    ass_string.c ass_strtod.c ass_utils.c
)
LA_ASMS=(
    x86/be_blur.asm x86/blend_bitmaps.asm x86/blur.asm x86/cpuid.asm x86/rasterizer.asm
)

LA_OBJS=()
for rel in "${LA_CS[@]}"; do
    base="${rel//\//_}"
    obj="$LA_BUILD/${base%.c}.obj"
    LA_OBJS+=("$obj")
    clang-cl --target=x86_64-pc-windows-msvc /MT /O2 /DNDEBUG /nologo /c \
        -Wno-unused-command-line-argument -Wno-deprecated-declarations \
        -imsvc "$CRT_INC" -imsvc "$UCRT_INC" -imsvc "$UM_INC" -imsvc "$SHARED_INC" \
        -I"$LA_BUILD" -I"$LA_SRC" \
        -I"$OUT/include" -I"$OUT/include/freetype2" -I"$OUT/include/fribidi" -I"$OUT/include/harfbuzz" \
        -D_CRT_SECURE_NO_WARNINGS -DFRIBIDI_LIB_STATIC \
        "$LA_SRC/$rel" /Fo"$obj"
done

for rel in "${LA_ASMS[@]}"; do
    base="${rel//\//_}"
    obj="$LA_BUILD/${base%.asm}.obj"
    LA_OBJS+=("$obj")
    nasm -f win64 -DARCH_X86_64=1 -Dprivate_prefix=ass -DPIC=1 -I"$LA_SRC/" "$LA_SRC/$rel" -o "$obj"
done

llvm-lib /nologo /out:"$OUT/lib/ass.lib" "${LA_OBJS[@]}"
echo "==> Done! Windows libass stack in $OUT/lib:"
ls -lh "$OUT/lib/"*.lib
