#!/bin/bash
# Stops a build that would quietly leave tracker sites out. The app hides a tracker whose
# client id (and, for most, secret) was not given at build time; crates/track/build.rs builds
# with empty values when HOLO_TRACKER_SECRETS is unset or its file is unreadable, and the
# Tracking page then lists only AniList and MyAnimeList.
#
#   tools/check-tracker-secrets.sh          reads the file HOLO_TRACKER_SECRETS names
#
# Exit 0: every site has what it needs. Exit 1: names the sites that would be missing.
# HOLO_ALLOW_MISSING_TRACKERS=1 turns the failure into a warning (a build for development); a
# comma list (shikimori,comick) accepts just those sites. tools/check-tracker-table.sh then checks the
# finished program itself.
# Only names are printed, never values.
set -uo pipefail
file=${HOLO_TRACKER_SECRETS:-}
missing=()
if [ -z "$file" ]; then
    reason="HOLO_TRACKER_SECRETS is not set"
elif [ ! -r "$file" ]; then
    reason="the file HOLO_TRACKER_SECRETS names can't be read"
else
    reason=""
fi
have() { # name: given with a non-empty value in the file
    [ -n "$file" ] && [ -r "$file" ] || return 1
    awk -F= -v n="$1" '
        /^[[:space:]]*#/ { next }
        { k = $1; gsub(/^[[:space:]]+|[[:space:]]+$/, "", k)
          if (k == n) { v = substr($0, index($0, "=") + 1); gsub(/^[[:space:]"\x27]+|[[:space:]"\x27]+$/, "", v); if (v != "") found = 1 } }
        END { exit found ? 0 : 1 }' "$file"
}
# A site with an id and secret pair for the phone or for the computer counts (build.rs lets one
# platform's pair serve both).
for site in bangumi shikimori hikka; do
    if { have "${site}_phone_id" && have "${site}_phone_secret"; } || { have "${site}_desktop_id" && have "${site}_desktop_secret"; }; then :; else
        missing+=("$site")
    fi
done
have kitsu_secret || missing+=(kitsu)
have mangabaka_id || missing+=(mangabaka)
have comick_id || missing+=(comick)
if [ ${#missing[@]} -eq 0 ]; then
    echo "tracker secrets: every tracker site is covered"
    exit 0
fi
allow=${HOLO_ALLOW_MISSING_TRACKERS:-}
unaccepted=()
for m in "${missing[@]}"; do
    case ",$allow," in *,1,* | *,"$m",*) ;; *) unaccepted+=("$m") ;; esac
done
msg="the build would hide these trackers from the Tracking page: ${missing[*]} (only AniList and MyAnimeList stay when none are given)"
[ -n "$reason" ] && msg="$reason; $msg"
if [ ${#unaccepted[@]} -eq 0 ]; then
    echo "WARNING: $msg (accepted by HOLO_ALLOW_MISSING_TRACKERS)" >&2
    exit 0
fi
echo "ERROR: $msg. Point HOLO_TRACKER_SECRETS at the private secrets file, or accept the gap with HOLO_ALLOW_MISSING_TRACKERS=${unaccepted[*]// /,}." >&2
exit 1
