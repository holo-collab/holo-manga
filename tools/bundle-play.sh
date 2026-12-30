#!/usr/bin/env bash
# Builds and audits the Google Play Store Android App Bundle (.aab) for app.holocollab.manga.
# Usage:
#   HOLO_TRACKER_SECRETS=/path/to/tracker-secrets.env \
#   HOLO_PLAY_SIGNING_PROPS=/path/to/play-signing.properties \
#   bash tools/bundle-play.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

export PATH="$HOME/.cargo/bin:$PATH"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-/home/debian/Android/Sdk/ndk/28.2.13676358}"
export HOLO_TRACKER_SECRETS="${HOLO_TRACKER_SECRETS:-/home/debian/manga-reader-rs-docs/private/tracker-secrets.env}"
export HOLO_PLAY_SIGNING_PROPS="${HOLO_PLAY_SIGNING_PROPS:-/home/debian/manga-reader-rs-docs/private/play-signing.properties}"

[ -f "$HOLO_TRACKER_SECRETS" ] || { echo "ERROR: Missing HOLO_TRACKER_SECRETS ($HOLO_TRACKER_SECRETS)"; exit 1; }
[ -f "$HOLO_PLAY_SIGNING_PROPS" ] || { echo "ERROR: Missing HOLO_PLAY_SIGNING_PROPS ($HOLO_PLAY_SIGNING_PROPS)"; exit 1; }
[ -f "android/app/src/main/jniLibs/arm64-v8a/libholo_ffmpeg.so" ] || { echo "ERROR: Missing libholo_ffmpeg.so (run tools/build-android-ffmpeg.sh)"; exit 1; }

mkdir -p android/app/src/play/jniLibs/arm64-v8a
cp -f android/app/src/main/jniLibs/arm64-v8a/libholo_ffmpeg.so android/app/src/play/jniLibs/arm64-v8a/libholo_ffmpeg.so

echo "==> Building libmangareader.so (arm64-v8a, --release --features appstore)..."
cargo ndk -t arm64-v8a -P 26 -o android/app/src/play/jniLibs \
  build --release --features appstore -p manga-app

echo "==> Building signed Play Store App Bundle (bundlePlayRelease)..."
bash ./android/gradlew -p android bundlePlayRelease

AAB="android/app/build/outputs/bundle/playRelease/app-play-release.aab"
[ -f "$AAB" ] || { echo "ERROR: AAB not produced at $AAB"; exit 1; }

echo "==> Auditing Play Store AAB ($AAB)..."
CERT_OUT="$(jarsigner -verify -verbose -certs "$AAB" 2>&1)"
grep -q "jar verified" <<<"$CERT_OUT" || { echo "ERROR: jarsigner verification failed"; exit 1; }
if grep -q "CN=Android Debug" <<<"$CERT_OUT"; then echo "ERROR: AAB signed with Android Debug key!"; exit 1; fi
grep -m 4 -E "jar verified|CN=Holo Collab|will expire" <<<"$CERT_OUT"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
unzip -q "$AAB" -d "$TMP"

# 16 KB ELF LOAD alignment + minimum NDK version check
SO_COUNT=0
for so in "$TMP"/base/lib/arm64-v8a/*.so; do
  SO_COUNT=$((SO_COUNT + 1))
  BAD=$(readelf -lW "$so" | awk '/LOAD/ && $NF != "0x4000" && $NF != "0x10000" {print $0}')
  if [ -n "$BAD" ]; then
    echo "ERROR: $(basename "$so") is NOT 16 KB aligned: $BAD"
    exit 1
  fi
  NDK_ERR=$(python3 - "$so" <<'PY'
import re, subprocess, sys
out = subprocess.check_output(["readelf", "-n", sys.argv[1]], text=True, errors="ignore")
for m in re.finditer(r"description data:\s*([0-9a-f ]+)", out):
    raw = bytes.fromhex(m.group(1).replace(" ", ""))
    if len(raw) >= 68:
        ndk = raw[4:68].split(b"\x00", 1)[0].decode("ascii", "ignore")
        rm = re.match(r"r(\d+)", ndk)
        if rm and int(rm.group(1)) < 25:
            print(f"{ndk} (< r25)")
            sys.exit(0)
PY
)
  if [ -n "$NDK_ERR" ]; then
    echo "ERROR: $(basename "$so") built with too-old Android NDK: $NDK_ERR"
    exit 1
  fi
done
echo "16 KB ELF alignment & NDK check: ALL $SO_COUNT shared libraries OK (0x4000, NDK >= r25)"

# Static DEX scan
DEX_HITS=$(strings "$TMP"/base/dex/*.dex | grep -iE "REQUEST_INSTALL_PACKAGES|QUERY_ALL_PACKAGES|PathClassLoader|DexClassLoader|qnn-runtime|qnn-litert-delegate|libQnnHtp|canRequestPackageInstalls|AppUpdateInstallReceiver|ExtensionSettingsActivity|releases/download|torrentio\.strem|comick\.dev|holo-ext-convert-js" | sort -u || true)
if [ -n "$DEX_HITS" ]; then
  echo "ERROR: Forbidden strings found in Play DEX:"
  echo "$DEX_HITS"
  exit 1
fi
echo "Static DEX compliance scan: CLEAN (0 forbidden hits)"

# Android 15+ BOOT_COMPLETED / background JobService FGS guard: ensure neither AiringAlertReceiver
# nor BackgroundHost references UpdateService or startForegroundService in the Play DEX.
DEXDUMP="$(find "${ANDROID_HOME:-$HOME/Android/Sdk}/build-tools" -name dexdump 2>/dev/null | sort -V | tail -n 1 || true)"
if [ -n "$DEXDUMP" ]; then
  python3 - "$DEXDUMP" "$TMP"/base/dex/*.dex <<'PY'
import re, subprocess, sys
dexdump = sys.argv[1]
bad = []
for dex in sys.argv[2:]:
    out = subprocess.check_output([dexdump, "-d", dex], errors="ignore")
    for cblock in re.split(r'\nClass #\d+', out)[1:]:
        cm = re.search(r"Class descriptor\s+:\s+'([^']+)'", cblock)
        if not cm:
            continue
        cls = cm.group(1)
        if any(k in cls for k in ("AiringAlertReceiver", "AiringAlertRescheduleJob", "BackgroundHost", "AutoUpdateJob", "AutoBackupJob", "TrackingJobService")):
            for mblock in re.split(r'\n    #\d+\s+:\s+\(in ', cblock)[1:]:
                if "UpdateService" in mblock or "startForegroundService" in mblock or "startForeground" in mblock:
                    m = re.search(r"name\s+:\s+'([^']+)'", mblock)
                    bad.append(f"{cls}->{m.group(1) if m else '?'}")
if bad:
    print("ERROR: Background/boot component references UpdateService or startForeground:", bad)
    sys.exit(1)
print("Android 15+ FGS/boot isolation scan: CLEAN (0 background/boot refs to UpdateService)")
PY
fi

# Manifest check
MANIFEST_STRINGS=$(strings "$TMP/base/manifest/AndroidManifest.xml")
for bad in QUERY_ALL_PACKAGES REQUEST_INSTALL_PACKAGES AppUpdateInstallReceiver ExtensionSettingsActivity android.intent.action.BOOT_COMPLETED; do
  if grep -q "$bad" <<<"$MANIFEST_STRINGS"; then
    echo "ERROR: Forbidden manifest entry found: $bad"
    exit 1
  fi
done
grep -q "app.holocollab.manga" <<<"$MANIFEST_STRINGS" || { echo "ERROR: applicationId app.holocollab.manga missing"; exit 1; }
echo "Manifest compliance scan: CLEAN (app.holocollab.manga, zero restricted permissions)"

mkdir -p dist/playstore
OUT_AAB="dist/playstore/holo-manga-play-release.aab"
cp -f "$AAB" "$OUT_AAB"
ls -lh "$OUT_AAB"
sha256sum "$OUT_AAB"
