# Stands in for holo-browser: answers each page request by its id, later ones first.
import json, sys
pending = []
for line in sys.stdin:
    m = json.loads(line)
    pending.append(m)
    if len(pending) == 2:
        for p in reversed(pending):
            sys.stdout.write(json.dumps({"id": p["id"], "url": p["url"], "cookies": [{"url": p["url"], "set": "cf=1"}], "ua": "Engine/1"}) + "\n")
        sys.stdout.flush()
        pending = []
