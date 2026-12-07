#!/bin/bash
# Fails when an app build holds torrent code. The torrent engine belongs to the add-on a person
# downloads; the app (phone APK or bundle, or a desktop program) must carry none of it.
#
#   tools/check-no-torrent-code.sh app-release.apk app-release.aab dist/holo-manga-linux-x64 ...
#
# Each argument is an .apk/.aab/.aar/.zip/.jar (opened) or any other file or folder (looked at as it is).
# It looks for torrent library file names and for text only a torrent library carries.
set -uo pipefail
[ $# -gt 0 ] || { echo "usage: $0 FILE-OR-FOLDER..." >&2; exit 2; }
bad=0
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
n=0
for f in "$@"; do
  n=$((n + 1))
  dest=$work/$n
  mkdir -p "$dest"
  if [ -d "$f" ]; then
    cp -r "$f"/. "$dest" 2>/dev/null
  elif [ -f "$f" ]; then
    case "$f" in
      *.apk | *.aab | *.aar | *.zip | *.jar) unzip -q -o "$f" -d "$dest" || { echo "could not open $f" >&2; bad=1; continue; } ;;
      *) cp "$f" "$dest/" ;;
    esac
  else
    echo "no such file: $f" >&2
    bad=1
    continue
  fi
  # File names: a torrent library in the build.
  names=$(find "$dest" \( -iname '*rqbit*' -o -iname '*libtorrent*' -o -iname '*jlibtorrent*' -o -iname '*torrent-stream*' -o -iname 'libholo_torrentio*' -o -iname 'holo-torrentio*' \) | sed "s|^$dest/||")
  if [ -n "$names" ]; then
    echo "$f: torrent files: $names"
    bad=1
  fi
  # Contents: names and words only a torrent engine has (the app's own loader mentions the add-on's entry points, which is fine).
  hits=$(grep -rlaE 'librqbit|rqbit_|BitTorrent protocol|jlibtorrent|libtorrent' "$dest" 2>/dev/null | sed "s|^$dest/||")
  if [ -n "$hits" ]; then
    echo "$f: torrent code inside: $hits"
    bad=1
  fi
done
if [ $bad -eq 0 ]; then
  echo "no torrent code in: $*"
fi
exit $bad
