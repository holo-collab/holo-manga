#!/bin/bash
# Builds Holo Manga for the desktop as one file: the app with a trimmed Java runtime, the
# extension helper and the bot-check window packed inside. The first start unpacks them
# into the data folder.
#
#   tools/bundle-desktop.sh linux      -> dist/holo-manga-linux-x64
#   tools/bundle-desktop.sh windows    -> dist/holo-manga-windows-x64.exe  (needs cargo-xwin)
#   tools/bundle-desktop.sh macos      -> dist/Holo Manga.app and dist/holo-manga-macos-arm64.dmg
#                                         (on a Mac with Apple silicon and Xcode's command
#                                         line tools)
#
# Java comes from Eclipse Temurin 25, downloaded once into ~/.cache/holo-bundle.
set -euo pipefail
os=${1:-linux}
root=$(cd "$(dirname "$0")/.." && pwd)
cache=${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}
stage=$root/target/bundle/$os
# A build without the tracker secrets quietly lacks most tracker sites: stop unless told to.
bash "$root/tools/check-tracker-secrets.sh" || exit 1
mkdir -p "$cache" "$root/dist"
rm -rf "$stage" && mkdir -p "$stage"

# The Java modules the helper and extensions use; the languages sites' dates come in.
modules=java.base,java.logging,java.xml,java.desktop,jdk.unsupported,java.sql,java.naming,java.net.http,jdk.charsets,jdk.localedata,java.management,jdk.crypto.cryptoki,jdk.zipfs
locales=en,id,ja,ko,zh,es,pt,fr,de,ru,vi,th,tr,it,ar,pl,ms,uk,fil

fetch() { # what (jdk|jre), os, file, [processor, x64 unless named]
    [ -f "$cache/$3" ] && return
    curl -fsSL --max-time 900 -o "$cache/$3.tmp" \
        "https://api.adoptium.net/v3/binary/latest/25/ga/$2/${4:-x64}/$1/hotspot/normal/eclipse" \
        || { echo "couldn't download Java ($1 for $2)" >&2; exit 1; }
    mv -f "$cache/$3.tmp" "$cache/$3"
}

echo "== extension helper"
# HOLO_HELPER_DIST: a helper already built elsewhere (it is the same on every computer).
if [ -n "${HOLO_HELPER_DIST:-}" ]; then
    cp -r "$HOLO_HELPER_DIST" "$stage/helper"
else
    (cd "$root/desktop/ext-helper" && ./gradlew -q dist)
    cp -r "$root/desktop/ext-helper/build/dist" "$stage/helper"
fi

echo "== bot-check window and Java runtime"
case $os in
linux)
    (cd "$root" && cargo build -q --release -p holo-browser)
    cp "$root/target/release/holo-browser" "$stage/"
    fetch jdk linux jdk25-linux.tar.gz
    jdk=$(ls -d "$cache"/linux/jdk-25* 2>/dev/null | head -1 || true)
    if [ -z "$jdk" ]; then
        mkdir -p "$cache/linux" && tar -xzf "$cache/jdk25-linux.tar.gz" -C "$cache/linux"
        jdk=$(ls -d "$cache"/linux/jdk-25* | head -1)
    fi
    "$jdk/bin/jlink" --add-modules "$modules" --include-locales="$locales" --strip-debug \
        --no-man-pages --no-header-files --compress=zip-9 --output "$stage/jre"
    # Extensions are unpacked through Java's zip file system; without it no extension installs.
    "$stage/jre/bin/java" --list-modules | grep -q '^jdk.zipfs@' || { echo "the Java built for Linux has no jdk.zipfs" >&2; exit 1; }
    strip --strip-unneeded "$stage"/jre/lib/server/libjvm.so "$stage"/jre/lib/*.so
    target_dir=$root/target/release
    build=(cargo build -q --release -p holo-desktop)
    out=$root/dist/holo-manga-linux-x64
    exe=holo-desktop
    ;;
windows)
    triple=x86_64-pc-windows-msvc
    (cd "$root" && cargo xwin build -q --release --target $triple -p holo-browser)
    cp "$root/target/$triple/release/holo-browser.exe" "$stage/"
    # A Windows runtime can't be trimmed from Linux; the standard one is used as it is.
    fetch jre windows jre25-windows.zip
    python3 - "$cache/jre25-windows.zip" "$stage/jre" <<'EOF'
import sys, zipfile, os
z = zipfile.ZipFile(sys.argv[1])
top = z.namelist()[0].split('/')[0] + '/'
for info in z.infolist():
    name = info.filename[len(top):]
    if not name or info.is_dir():
        continue
    dest = os.path.join(sys.argv[2], name)
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    with z.open(info) as src, open(dest, 'wb') as dst:
        dst.write(src.read())
EOF
    # mpv's engine for the app's own video player: the LGPL build (never the usual GPL
    # one), kept as its own file so it can be swapped. Source: github.com/mpv-player/mpv
    # at 6a98198312, built by github.com/zhongfly/mpv-winbuild with its LGPL patch.
    mpv_7z=mpv-dev-lgpl-x86_64-20261202-git-6a98198312.7z
    mpv_sha=b975591edd1e6053f525cbe02b48e7b7c2f5f76f68e72ace2b53dc1806e1dd3c
    if [ ! -f "$cache/$mpv_7z" ]; then
        curl -fsSL --max-time 900 -o "$cache/$mpv_7z.tmp" \
            "https://github.com/zhongfly/mpv-winbuild/releases/download/2026-12-02-6a98198312/$mpv_7z" \
            || { echo "couldn't download mpv's engine" >&2; exit 1; }
        mv -f "$cache/$mpv_7z.tmp" "$cache/$mpv_7z"
    fi
    echo "$mpv_sha  $cache/$mpv_7z" | sha256sum -c --quiet || { echo "mpv's engine isn't the tested file" >&2; exit 1; }
    7z e -y -o"$stage" "$cache/$mpv_7z" libmpv-2.dll >/dev/null
    grep -a -q -- "-Dgpl=false" "$stage/libmpv-2.dll" || { echo "mpv's engine isn't the LGPL build" >&2; exit 1; }
    target_dir=$root/target/$triple/release
    build=(cargo xwin build -q --release --target $triple -p holo-desktop)
    out=$root/dist/holo-manga-windows-x64.exe
    exe=holo-desktop.exe
    ;;
macos)
    (cd "$root" && cargo build -q --release -p holo-browser)
    cp "$root/target/release/holo-browser" "$stage/"
    fetch jdk mac jdk25-mac-aarch64.tar.gz aarch64
    jdk=$(ls -d "$cache"/mac/jdk-25*/Contents/Home 2>/dev/null | head -1 || true)
    if [ -z "$jdk" ]; then
        mkdir -p "$cache/mac" && tar -xzf "$cache/jdk25-mac-aarch64.tar.gz" -C "$cache/mac"
        jdk=$(ls -d "$cache"/mac/jdk-25*/Contents/Home | head -1)
    fi
    "$jdk/bin/jlink" --add-modules "$modules" --include-locales="$locales" --strip-debug \
        --no-man-pages --no-header-files --compress=zip-9 --output "$stage/jre"
    "$stage/jre/bin/java" --list-modules | grep -q '^jdk.zipfs@' || { echo "the Java built for the Mac has no jdk.zipfs" >&2; exit 1; }
    # mpv's engine for the video player: the LGPL build (never a GPL one), with its
    # libraries, from github.com/media-kit/libmpv-darwin-build (mpv 0.36, FFmpeg 6.0).
    # They go in the app's Frameworks folder, where the program looks for them.
    mpv_tgz=libmpv-libs_v0.7.3_macos-arm64-video-full.tar.gz
    mpv_sha=9bb168ec908b4801f4231f411e3278a0aea644a2b03ce375c880d2813ab7f949
    if [ ! -f "$cache/$mpv_tgz" ]; then
        curl -fsSL --max-time 900 -o "$cache/$mpv_tgz.tmp" \
            "https://github.com/media-kit/libmpv-darwin-build/releases/download/v0.7.3/$mpv_tgz" \
            || { echo "couldn't download mpv's engine" >&2; exit 1; }
        mv -f "$cache/$mpv_tgz.tmp" "$cache/$mpv_tgz"
    fi
    echo "$mpv_sha  $cache/$mpv_tgz" | shasum -a 256 -c --quiet || { echo "mpv's engine isn't the tested file" >&2; exit 1; }
    mpv_dir=$root/target/bundle/mpv-macos
    rm -rf "$mpv_dir" && mkdir -p "$mpv_dir" && tar -xzf "$cache/$mpv_tgz" -C "$mpv_dir" --strip-components=1
    grep -a -q -- "-Dgpl=false" "$mpv_dir/libmpv.dylib" || { echo "mpv's engine isn't the LGPL build" >&2; exit 1; }
    target_dir=$root/target/release
    build=(cargo build -q --release -p holo-desktop)
    out=$root/dist/holo-manga-macos-arm64
    exe=holo-desktop
    ;;
*) echo "say linux, windows or macos" >&2; exit 1 ;;
esac

echo "== packing"
zip=$root/target/bundle/parts-$os.zip
python3 - "$stage" "$zip" <<'EOF'
import sys, os, zipfile
stage, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for dirpath, _, files in os.walk(stage):
        for f in sorted(files):
            path = os.path.join(dirpath, f)
            z.write(path, os.path.relpath(path, stage))  # keeps each file's permissions
EOF
du -h "$zip" | cut -f1 | sed 's/^/parts packed: /'

echo "== the app, with the parts inside"
(cd "$root" && HOLO_BUNDLE="$zip" "${build[@]}")
cp "$target_dir/$exe" "$out"
# The finished program must really hold the tracker table the secrets file promised.
bash "$root/tools/check-tracker-table.sh" --platform desktop "$out" || { rm -f "$out"; exit 1; }
du -h "$out" | cut -f1 | sed "s#^#$out: #"

if [ "$os" = macos ]; then
    echo "== Holo Manga.app and the disk image"
    version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
    app="$root/dist/Holo Manga.app"
    rm -rf "$app" && mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"
    cp "$out" "$app/Contents/MacOS/holo-desktop"
    cp "$mpv_dir"/*.dylib "$app/Contents/Frameworks/"
    if xcrun --find actool >/dev/null 2>&1 && [ -d "$root/desktop/macos/Assets.xcassets" ]; then
        xcrun actool "$root/desktop/macos/Assets.xcassets" \
            --compile "$app/Contents/Resources" \
            --platform macosx \
            --minimum-deployment-target 11.0 \
            --app-icon AppIcon \
            --output-partial-info-plist "$stage/icon-partial.plist" >/dev/null
        rm -f "$stage/icon-partial.plist"
    else
        "$out" --write-icns="$app/Contents/Resources/AppIcon.icns"
    fi
    cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Holo Manga</string>
    <key>CFBundleDisplayName</key><string>Holo Manga</string>
    <key>CFBundleIdentifier</key><string>dev.mangareader.holo</string>
    <key>CFBundleExecutable</key><string>holo-desktop</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundleIconName</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.entertainment</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
    # An ad-hoc signature over the app (no Apple developer account): without one, a Mac
    # with Apple silicon calls a downloaded app "damaged". The libraries inside keep the
    # signatures their makers gave them.
    codesign --force --sign - "$app"
    dmg_dir=$root/target/bundle/dmg
    rm -rf "$dmg_dir" && mkdir -p "$dmg_dir"
    cp -R "$app" "$dmg_dir/"
    ln -s /Applications "$dmg_dir/Applications"
    dmg=$root/dist/holo-manga-macos-arm64.dmg
    rm -f "$dmg"
    hdiutil create -quiet -volname "Holo Manga" -srcfolder "$dmg_dir" -ov -format UDZO "$dmg"
    du -h "$dmg" | cut -f1 | sed "s#^#$dmg: #"
fi
