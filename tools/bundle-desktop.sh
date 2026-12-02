#!/bin/bash
# Builds Holo Manga for the desktop as one file: the app with a trimmed Java runtime, the
# extension helper and the bot-check window packed inside. The first start unpacks them
# into the data folder.
#
#   tools/bundle-desktop.sh linux      -> dist/holo-manga-linux-x64
#   tools/bundle-desktop.sh windows    -> dist/holo-manga-windows-x64.exe  (needs cargo-xwin)
#
# Java comes from Eclipse Temurin 25, downloaded once into ~/.cache/holo-bundle.
set -euo pipefail
os=${1:-linux}
root=$(cd "$(dirname "$0")/.." && pwd)
cache=${HOLO_BUNDLE_CACHE:-$HOME/.cache/holo-bundle}
stage=$root/target/bundle/$os
mkdir -p "$cache" "$root/dist"
rm -rf "$stage" && mkdir -p "$stage"

# The Java modules the helper and extensions use; the languages sites' dates come in.
modules=java.base,java.logging,java.xml,java.desktop,jdk.unsupported,java.sql,java.naming,java.net.http,jdk.charsets,jdk.localedata,java.management,jdk.crypto.cryptoki
locales=en,id,ja,ko,zh,es,pt,fr,de,ru,vi,th,tr,it,ar,pl,ms,uk,fil

fetch() { # what (jdk|jre), os, file
    [ -f "$cache/$3" ] && return
    curl -fsSL --max-time 900 -o "$cache/$3.tmp" \
        "https://api.adoptium.net/v3/binary/latest/25/ga/$2/x64/$1/hotspot/normal/eclipse" \
        || { echo "couldn't download Java ($1 for $2)" >&2; exit 1; }
    mv -f "$cache/$3.tmp" "$cache/$3"
}

echo "== extension helper"
(cd "$root/desktop/ext-helper" && ./gradlew -q dist)
cp -r "$root/desktop/ext-helper/build/dist" "$stage/helper"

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
    # ONNX Runtime for translation, with the Microsoft C++ runtime files it opens (shipped
    # beside it, as Microsoft allows), from Microsoft's NuGet and the msvc-runtime package.
    get() { # url, file, sha256
        [ -f "$cache/$2" ] || curl -fsSL --max-time 900 -o "$cache/$2" "$1" || { echo "couldn't download $2" >&2; exit 1; }
        echo "$3  $cache/$2" | sha256sum -c --quiet || { echo "$2 isn't the expected file" >&2; exit 1; }
    }
    get https://www.nuget.org/api/v2/package/Microsoft.ML.OnnxRuntime/1.32.0 ort-1.32.0.nupkg \
        a9150bc2992cbbb6722070da9910e1ffa989a8bfc67bdd5bb8e745ca755641db
    get https://files.pythonhosted.org/packages/98/33/be9ef68901200813fc174a06758b4ae48ca4eb58fa783280dd879d5fd048/msvc_runtime-14.51.36231-cp312-cp312-win_amd64.whl \
        msvc-runtime-14.51.36231.whl 89f70d1a37bb64164cdb09d02dd82d6b1400e1310be2995b4ed5a9f23efe2222
    python3 - "$cache" "$stage/onnxruntime" <<'EOF2'
import sys, zipfile, os
cache, out = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)
ort = zipfile.ZipFile(os.path.join(cache, "ort-1.32.0.nupkg"))
for src, dst in [("runtimes/win-x64/native/onnxruntime.dll", "onnxruntime.dll"), ("LICENSE", "LICENSE-onnxruntime.txt"), ("ThirdPartyNotices.txt", "ThirdPartyNotices-onnxruntime.txt")]:
    open(os.path.join(out, dst), "wb").write(ort.read(src))
crt = zipfile.ZipFile(os.path.join(cache, "msvc-runtime-14.51.36231.whl"))
base = "msvc_runtime-14.51.36231.data/data/Scripts/"
for name in ["msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll"]:
    open(os.path.join(out, name), "wb").write(crt.read(base + name))
open(os.path.join(out, "LICENSE-msvc-runtime.txt"), "wb").write(crt.read("msvc_runtime-14.51.36231.dist-info/licenses/LICENSE"))
EOF2
    target_dir=$root/target/$triple/release
    build=(cargo xwin build -q --release --target $triple -p holo-desktop)
    out=$root/dist/holo-manga-windows-x64.exe
    exe=holo-desktop.exe
    ;;
*) echo "say linux or windows" >&2; exit 1 ;;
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
du -h "$out" | cut -f1 | sed "s#^#$out: #"
