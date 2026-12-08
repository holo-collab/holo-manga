#!/bin/bash
# Reads the tracker table out of a BUILT program and refuses one that hides tracker sites.
#
#   tools/check-tracker-table.sh [--platform desktop|phone] FILE...
#
# Each FILE is a desktop program or a phone .apk/.zip (opened). The program holds one line,
# `HOLO-TRACKERS;phone:name=yes,...;desktop:...;END`, written by crates/track/build.rs from the
# secrets file the build was given: it names each site and whether the build has what the site
# needs (never a value). Unlike a search for secret values (which can't tell "scrambled and
# present" from "absent"), this says which sites the finished file really offers.
#
# Exit 0: every site is there. Exit 1: names the missing ones, or says no table was found.
# HOLO_ALLOW_MISSING_TRACKERS=1 accepts any missing site (a build for development); a
# comma list (shikimori,comick) accepts just those. The line is printed either way.
set -uo pipefail
platform=desktop
if [ "${1:-}" = --platform ]; then platform=${2:?desktop or phone}; shift 2; fi
[ $# -gt 0 ] || { echo "usage: $0 [--platform desktop|phone] FILE..." >&2; exit 2; }
allow=${HOLO_ALLOW_MISSING_TRACKERS:-}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
bad=0
n=0
for f in "$@"; do
    n=$((n + 1))
    dest=$work/$n
    mkdir -p "$dest"
    case "$f" in
    *.apk | *.zip) unzip -q -o "$f" -d "$dest" 2>/dev/null || { echo "ERROR: could not open $f" >&2; bad=1; continue; } ;;
    *) [ -f "$f" ] || { echo "ERROR: no such file: $f" >&2; bad=1; continue; }; dest=$f ;;
    esac
    lines=$(grep -rhao 'HOLO-TRACKERS;[a-z0-9=,:;-]*;END' "$dest" 2>/dev/null | sort -u)
    name=$(basename "$f")
    if [ -z "$lines" ]; then
        echo "ERROR: $name holds no tracker table (not a build of this program, or an older one)" >&2
        bad=1
        continue
    fi
    if [ "$(printf '%s\n' "$lines" | wc -l)" -gt 1 ]; then
        echo "ERROR: $name holds more than one different tracker table" >&2
        bad=1
        continue
    fi
    part=$(printf '%s' "$lines" | tr ';' '\n' | grep "^$platform:" | head -1 | sed "s/^$platform://")
    if [ -z "$part" ]; then echo "ERROR: $name has no $platform part in its tracker table" >&2; bad=1; continue; fi
    missing=$(printf '%s' "$part" | tr ',' '\n' | sed -n 's/=no$//p' | tr '\n' ' ' | sed 's/ $//')
    echo "$name ($platform): $part"
    [ -z "$missing" ] && continue
    unaccepted=""
    for m in $missing; do
        case ",$allow," in
        *,1,* | *,"$m",*) ;;
        *) unaccepted="$unaccepted $m" ;;
        esac
    done
    if [ -n "$unaccepted" ]; then
        echo "ERROR: $name would hide these trackers:${unaccepted}. Build with HOLO_TRACKER_SECRETS pointing at the private secrets file (see tools/check-tracker-secrets.sh), or accept them with HOLO_ALLOW_MISSING_TRACKERS=name,name." >&2
        bad=1
    else
        echo "WARNING: $name hides: $missing (accepted by HOLO_ALLOW_MISSING_TRACKERS)" >&2
    fi
done
exit $bad
