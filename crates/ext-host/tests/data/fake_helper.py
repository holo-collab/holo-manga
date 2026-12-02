# Stands in for the Java helper in tests: same line protocol, a few test-only requests.
import json, sys, time

def send(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()

if "--never-ready" not in sys.argv:
    send({"event": "ready", "converter": 5})
print("I/fake: started", file=sys.stderr, flush=True)
for line in sys.stdin:
    m = json.loads(line)
    if "reply" in m:
        continue
    op, i = m.get("op"), m.get("id")
    if op == "echo":
        send({"id": i, "ok": m["value"]})
    elif op in ("details", "chapters", "pages", "videos", "cover"):
        send({"id": i, "ok": {k: v for k, v in m.items() if k != "id"}})
    elif op == "fail":
        send({"id": i, "err": "the site answered HTTP 500"})
    elif op == "ask_app":
        send({"call": m.get("kind", "page"), "cid": 77, **m.get("body", {"url": m.get("url")})})
        reply = json.loads(sys.stdin.readline())
        send({"event": "notice", "text": "asked"})
        send({"id": i, "ok": reply})
    elif op == "die":
        sys.exit(3)
    elif op == "slow":
        time.sleep(5)
        send({"id": i, "ok": "late"})
