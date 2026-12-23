#!/usr/bin/env python3
"""Upload a signed Android App Bundle (.aab) to Google Play via Android Publisher API v3.

Usage:
  python3 tools/upload-play.py \
    --aab dist/playstore/holo-manga-play-release.aab \
    --track alpha \
    --name "14 (0.3.0)" \
    --notes "Fix 16 KB page-size NDK compatibility and airing schedule day headers."
"""

import argparse
import base64
import json
import os
import sys
import time
from pathlib import Path

import requests
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import padding

DEFAULT_SA = "/home/debian/manga-reader-rs-docs/private/play-service-account.json"
DEFAULT_PKG = "app.holocollab.manga"
SCOPE = "https://www.googleapis.com/auth/androidpublisher"


def b64u(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def get_access_token(sa_path: Path) -> str:
    sa = json.loads(sa_path.read_text(encoding="utf-8"))
    now = int(time.time())
    hdr = b64u(json.dumps({"alg": "RS256", "typ": "JWT"}).encode("utf-8"))
    claims = b64u(
        json.dumps(
            {
                "iss": sa["client_email"],
                "scope": SCOPE,
                "aud": sa.get("token_uri", "https://oauth2.googleapis.com/token"),
                "iat": now,
                "exp": now + 3600,
            }
        ).encode("utf-8")
    )
    key = serialization.load_pem_private_key(sa["private_key"].encode("utf-8"), password=None)
    sig = b64u(key.sign(f"{hdr}.{claims}".encode("ascii"), padding.PKCS1v15(), hashes.SHA256()))
    resp = requests.post(
        sa.get("token_uri", "https://oauth2.googleapis.com/token"),
        data={
            "grant_type": "urn:ietf:params:oauth:grant-type:jwt-bearer",
            "assertion": f"{hdr}.{claims}.{sig}",
        },
        timeout=30,
    )
    if resp.status_code != 200:
        sys.exit(f"OAuth2 token exchange failed ({resp.status_code}): {resp.text[:400]}")
    return resp.json()["access_token"]


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--aab", required=True, type=Path, help="Path to signed .aab file")
    p.add_argument("--package", default=DEFAULT_PKG, help="Android applicationId")
    p.add_argument("--track", default="alpha", help="Play track (internal, alpha, beta, production)")
    p.add_argument("--name", default="", help="Release name (e.g. '14 (0.3.0)')")
    p.add_argument("--notes", default="", help="en-US release notes")
    p.add_argument("--status", default="completed", choices=["completed", "draft", "halted", "inProgress"])
    p.add_argument(
        "--sa-json",
        type=Path,
        default=Path(os.environ.get("HOLO_PLAY_SA_JSON", DEFAULT_SA)),
        help="Path to Google Cloud service account JSON key",
    )
    p.add_argument("--changes-not-sent-for-review", action="store_true")
    args = p.parse_args()

    if not args.aab.is_file():
        sys.exit(f"AAB not found: {args.aab}")
    if not args.sa_json.is_file():
        sys.exit(f"Service account JSON not found: {args.sa_json}")

    token = get_access_token(args.sa_json)
    auth = {"Authorization": f"Bearer {token}"}
    api_base = f"https://androidpublisher.googleapis.com/androidpublisher/v3/applications/{args.package}"
    upload_base = f"https://androidpublisher.googleapis.com/upload/androidpublisher/v3/applications/{args.package}"

    r = requests.post(f"{api_base}/edits", headers=auth, json={}, timeout=30)
    if r.status_code != 200:
        sys.exit(f"edits.insert failed ({r.status_code}): {r.text[:600]}")
    edit_id = r.json()["id"]
    print(f"Created edit: {edit_id}")

    try:
        size_mb = args.aab.stat().st_size / (1024 * 1024)
        print(f"Uploading {args.aab.name} ({size_mb:.1f} MiB)...")
        with args.aab.open("rb") as fh:
            up = requests.post(
                f"{upload_base}/edits/{edit_id}/bundles?uploadType=media",
                headers={**auth, "Content-Type": "application/octet-stream"},
                data=fh,
                timeout=300,
            )
        if up.status_code != 200:
            sys.exit(f"bundles.upload failed ({up.status_code}): {up.text[:800]}")
        bundle = up.json()
        vc = bundle["versionCode"]
        print(f"Uploaded bundle: versionCode={vc} sha256={bundle.get('sha256', '')[:16]}...")

        release = {
            "versionCodes": [str(vc)],
            "status": args.status,
        }
        if args.name:
            release["name"] = args.name
        if args.notes:
            release["releaseNotes"] = [{"language": "en-US", "text": args.notes}]

        tr = requests.put(
            f"{api_base}/edits/{edit_id}/tracks/{args.track}",
            headers=auth,
            json={"track": args.track, "releases": [release]},
            timeout=30,
        )
        if tr.status_code != 200:
            sys.exit(f"tracks.update failed ({tr.status_code}): {tr.text[:800]}")
        print(f"Updated track '{args.track}': {json.dumps(tr.json())}")

        params = {}
        if args.changes_not_sent_for_review:
            params["changesNotSentForReview"] = "true"
        cm = requests.post(f"{api_base}/edits/{edit_id}:commit", headers=auth, params=params, timeout=60)
        if cm.status_code != 200:
            sys.exit(f"edits.commit failed ({cm.status_code}): {cm.text[:800]}")
        print(f"Committed edit {edit_id}: {cm.json()}")
    except BaseException:
        requests.delete(f"{api_base}/edits/{edit_id}", headers=auth, timeout=15)
        raise


if __name__ == "__main__":
    main()
