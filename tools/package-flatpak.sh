#!/bin/bash
# Packages the single-file Linux build as a standalone Flatpak bundle for Steam Deck
# (SteamOS) and rootless Linux desktops:
#
#   tools/package-flatpak.sh -> dist/holo-manga-x86_64.flatpak
#
# Run tools/bundle-desktop.sh linux first. Requires flatpak, flatpak-builder, and
# org.gnome.Platform//50 + org.gnome.Sdk//50 installed from Flathub (--user).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=$root/dist/holo-manga-linux-x64
[ -x "$bin" ] || { echo "build it first: tools/bundle-desktop.sh linux" >&2; exit 1; }
command -v flatpak >/dev/null || { echo "missing flatpak" >&2; exit 1; }
command -v flatpak-builder >/dev/null || { echo "missing flatpak-builder" >&2; exit 1; }

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
appid=io.github.holo_collab.HoloManga
work=$root/target/flatpak
cache=${HOLO_FLATPAK_CACHE:-$HOME/.cache/holo-flatpak-builder}
mkdir -p "$cache"
rm -rf "$work/stage" "$work/files" "$work/build" "$work/repo"
mkdir -p "$work/stage" "$work/files/icons"

cp "$bin" "$work/files/holo-manga"
chmod 755 "$work/files/holo-manga"
"$bin" --package-files="$work/stage"

for s in 64 128 256 512; do
    mkdir -p "$work/files/icons/${s}x${s}"
    cp "$work/stage/usr/share/icons/hicolor/${s}x${s}/apps/holo-manga.png" \
       "$work/files/icons/${s}x${s}/$appid.png"
done

python3 - "$work/stage" "$work/files" "$appid" "$version" "$(date -u +%Y-%m-%d)" <<'PY'
import pathlib, sys

stage = pathlib.Path(sys.argv[1])
out = pathlib.Path(sys.argv[2])
appid, version, today = sys.argv[3], sys.argv[4], sys.argv[5]

desktop = (stage / "usr/share/applications/holo-manga.desktop").read_text()
desktop = (
    desktop.replace("Icon=holo-manga", f"Icon={appid}")
           .replace("StartupWMClass=holo-manga", f"StartupWMClass={appid}")
)
(out / f"{appid}.desktop").write_text(desktop)

meta = (stage / f"usr/share/metainfo/{appid}.metainfo.xml").read_text()
meta = (
    meta.replace("<launchable type=\"desktop-id\">holo-manga.desktop</launchable>",
                 f"<launchable type=\"desktop-id\">{appid}.desktop</launchable>")
        .replace("<icon type=\"stock\">holo-manga</icon>",
                 f"<icon type=\"stock\">{appid}</icon>")
        .replace(f"<release version=\"{version}\"/>",
                 f"<release version=\"{version}\" date=\"{today}\"/>")
)
(out / f"{appid}.metainfo.xml").write_text(meta)
PY

cat > "$work/$appid.json" <<EOF
{
  "app-id": "$appid",
  "runtime": "org.gnome.Platform",
  "runtime-version": "50",
  "sdk": "org.gnome.Sdk",
  "command": "holo-manga",
  "finish-args": [
    "--share=ipc",
    "--share=network",
    "--socket=fallback-x11",
    "--socket=wayland",
    "--socket=pulseaudio",
    "--device=dri",
    "--device=input"
  ],
  "cleanup": [
    "/include",
    "/lib/pkgconfig",
    "/share/doc",
    "/share/man"
  ],
  "modules": [
    {
      "name": "libass",
      "buildsystem": "autotools",
      "sources": [
        {
          "type": "archive",
          "url": "https://github.com/libass/libass/releases/download/0.17.3/libass-0.17.3.tar.xz",
          "sha256": "eae425da50f0015c21f7b3a9c7262a910f0218af469e22e2931462fed3c50959"
        }
      ]
    },
    {
      "name": "libplacebo",
      "buildsystem": "meson",
      "config-opts": [
        "-Dvulkan=enabled",
        "-Dshaderc=enabled",
        "-Dlcms=enabled",
        "-Dopengl=enabled",
        "-Dd3d11=disabled",
        "-Ddemos=false",
        "-Dtests=false",
        "-Dbench=false",
        "-Dfuzz=false"
      ],
      "sources": [
        {
          "type": "archive",
          "url": "https://github.com/haasn/libplacebo/archive/refs/tags/v7.349.0.tar.gz",
          "sha256": "627e32439a0b3d2b90368ead7e919f470ee7446c87cc0f7841bbe319b23aa8b1"
        },
        {
          "type": "archive",
          "url": "https://github.com/fastfloat/fast_float/archive/refs/tags/v6.1.6.tar.gz",
          "sha256": "4458aae4b0eb55717968edda42987cabf5f7fc737aee8fede87a70035dba9ab0",
          "dest": "3rdparty/fast_float"
        },
        {
          "type": "archive",
          "url": "https://github.com/Dav1dde/glad/archive/refs/tags/v2.0.8.tar.gz",
          "sha256": "44f06f9195427c7017f5028d0894f57eb216b0a8f7c4eda7ce883732aeb2d0fc",
          "dest": "3rdparty/glad"
        },
        {
          "type": "shell",
          "commands": [
            "sed -i 's/VkXML(ET.parse(xmlfile))/VkXML(ET.parse(xmlfile).getroot())/' src/vulkan/utils_gen.py",
            "grep -q 'ET.parse(xmlfile).getroot()' src/vulkan/utils_gen.py"
          ]
        }
      ]
    },
    {
      "name": "mpv",
      "buildsystem": "meson",
      "config-opts": [
        "-Dlibmpv=true",
        "-Dcplayer=false",
        "-Dgpl=false",
        "-Dmanpage-build=disabled",
        "-Dhtml-build=disabled",
        "-Dpdf-build=disabled",
        "-Dlua=disabled",
        "-Djavascript=disabled"
      ],
      "post-install": [
        "grep -a -q -- '-Dgpl=false' /app/lib/libmpv.so.2"
      ],
      "sources": [
        {
          "type": "archive",
          "url": "https://github.com/mpv-player/mpv/archive/refs/tags/v0.40.0.tar.gz",
          "sha256": "10a0f4654f62140a6dd4d380dcf0bbdbdcf6e697556863dc499c296182f081a3"
        }
      ]
    },
    {
      "name": "holo-manga",
      "buildsystem": "simple",
      "build-commands": [
        "install -Dm755 holo-manga /app/bin/holo-manga",
        "install -Dm644 $appid.desktop /app/share/applications/$appid.desktop",
        "install -Dm644 $appid.metainfo.xml /app/share/metainfo/$appid.metainfo.xml",
        "for s in 64 128 256 512; do install -Dm644 icons/\${s}x\${s}/$appid.png /app/share/icons/hicolor/\${s}x\${s}/apps/$appid.png; done"
      ],
      "sources": [
        { "type": "file", "path": "files/holo-manga" },
        { "type": "file", "path": "files/$appid.desktop" },
        { "type": "file", "path": "files/$appid.metainfo.xml" },
        { "type": "dir", "path": "files/icons", "dest": "icons" }
      ]
    }
  ]
}
EOF

echo "== flatpak-builder"
flatpak-builder --user --force-clean --state-dir="$cache" --repo="$work/repo" "$work/build" "$work/$appid.json"

out=$root/dist/holo-manga-x86_64.flatpak
rm -f "$out"
echo "== flatpak build-bundle"
flatpak build-bundle --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo \
    "$work/repo" "$out" "$appid"
ls -lh "$out"
