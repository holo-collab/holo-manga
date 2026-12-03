#!/bin/bash
# Turns the single-file Linux build into packages people install with a double-click
# (the Software app opens them), so no one has to mark a download as a program:
#
#   tools/package-linux.sh   -> dist/holo-manga_<version>_amd64.deb   (Debian, Ubuntu)
#                               dist/holo-manga-<version>.x86_64.rpm  (Fedora, Nobara)
#
# Run tools/bundle-desktop.sh linux first. Needs dpkg-deb and cargo-generate-rpm
# (cargo install cargo-generate-rpm). Both packages put the program at /usr/bin/holo-manga
# with a menu entry and icons, and bring in mpv's library for the video player.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=$root/dist/holo-manga-linux-x64
[ -x "$bin" ] || { echo "build it first: tools/bundle-desktop.sh linux" >&2; exit 1; }
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
work=$root/target/package
rm -rf "$work" && mkdir -p "$work/root/usr/bin"
install -m 755 "$bin" "$work/root/usr/bin/holo-manga"
"$bin" --package-files="$work/root"
chmod -R u=rwX,go=rX "$work/root" && chmod 755 "$work/root/usr/bin/holo-manga"
summary="Read manga and watch anime from Mihon and Aniyomi extensions"

echo "== .deb"
mkdir -p "$work/root/DEBIAN"
cat > "$work/root/DEBIAN/control" <<EOF
Package: holo-manga
Version: $version
Architecture: amd64
Maintainer: Holo Manga <noreply@github.com>
Depends: libc6 (>= 2.39), libmpv2, libvulkan1
Section: graphics
Priority: optional
Homepage: https://github.com/adiirfan/manga-reader-rs
Description: $summary
 Holo Manga for the desktop: library, reader, translation and the video player.
EOF
deb=$root/dist/holo-manga_${version}_amd64.deb
dpkg-deb --root-owner-group -Zxz --build "$work/root" "$deb" >/dev/null
rm -rf "$work/root/DEBIAN"

echo "== .rpm"
# cargo-generate-rpm reads its settings from a Cargo.toml; this one exists only for it.
mkdir -p "$work/rpm"
{
cat <<EOF
[package]
name = "holo-manga"
version = "$version"
edition = "2021"
license = "LicenseRef-not-specified"
description = "$summary"
homepage = "https://github.com/adiirfan/manga-reader-rs"

[workspace]

[package.metadata.generate-rpm]
assets = [
  { source = "$work/root/usr/bin/holo-manga", dest = "/usr/bin/holo-manga", mode = "755" },
  { source = "$work/root/usr/share/applications/holo-manga.desktop", dest = "/usr/share/applications/holo-manga.desktop", mode = "644" },
EOF
for s in 64 128 256 512; do
  echo "  { source = \"$work/root/usr/share/icons/hicolor/${s}x${s}/apps/holo-manga.png\", dest = \"/usr/share/icons/hicolor/${s}x${s}/apps/holo-manga.png\", mode = \"644\" },"
done
cat <<EOF
]
auto-req = "no"

[package.metadata.generate-rpm.requires]
glibc = ">= 2.39"
mpv-libs = "*"
vulkan-loader = "*"
EOF
} > "$work/rpm/Cargo.toml"
mkdir -p "$work/rpm/src" && echo 'fn main() {}' > "$work/rpm/src/main.rs"
rpm=$root/dist/holo-manga-${version}.x86_64.rpm
(cd "$work/rpm" && cargo generate-rpm -o "$rpm")
ls -la "$deb" "$rpm"
