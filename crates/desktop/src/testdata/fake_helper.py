# Stands in for the Java helper in the desktop app's tests: a source with one title.
import json, struct, sys, zlib

def send(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()

def png(w, h, px=b"\xff\x00\x00\xff"):
    raw = b"".join(b"\x00" + px * w for _ in range(h))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")

send({"event": "ready", "converter": 1})
for line in sys.stdin:
    m = json.loads(line)
    if "reply" in m:
        continue
    op, i = m.get("op"), m.get("id")
    if op == "feed":
        title = m.get("filters") or "One"
        send({"id": i, "ok": {"items": [{"url": "/t/1", "title": title, "thumbnail_url": "https://c/1.png", "memo": {"slug": "one"}}], "more": True}})
    elif op == "filters":
        send({"id": i, "ok": [{"type": "select", "name": "Genre", "values": ["Any", "Action"], "state": 0}]})
    elif op == "chapters":
        send({"id": i, "ok": [{"url": "/c/1", "name": json.dumps(m.get("memo")), "number": 1.0, "date": 5}]})
    elif op == "pages":
        if "broken" in str(m.get("url")):
            send({"id": i, "err": "the site said no"})
        else:
            send({"id": i, "ok": [{"index": n, "url": "/p/%d" % n, "image_url": ""} for n in range(3)]})
    elif op in ("image", "cover"):
        with open(m["out"], "wb") as f:
            f.write(png(2, 3) if op == "image" else png(4, 5, b"\x00\xff\x00\xff"))
        send({"id": i, "ok": {"file": m["out"]}})
    elif op == "episode":
        import os
        d = os.path.join(m["root"], "s%d" % m["source"], "m%d" % m["manga"], "c%d" % m["chapter"])
        os.makedirs(d, exist_ok=True)
        open(os.path.join(d, "video.mp4"), "wb").write(b"\x00" * 10)
        open(os.path.join(d, "episode.json"), "w").write(json.dumps({"video": "video.mp4", "title": m.get("quality", ""), "subtitles": []}))
        send({"event": "episode_progress", "chapter": m["chapter"], "done": 10, "total": 10})
        send({"id": i, "ok": {"dir": d, "err": ""}})
    elif op == "track_request":
        send({"id": i, "ok": {"status": 200, "retry_after": 4, "body": "echo:" + m.get("method", "")}})
    elif op == "track_setting":
        send({"id": i, "ok": {"value": "setting:" + m.get("key", "")}})
    elif op == "cancel_episode":
        send({"id": i, "ok": True})
    else:
        send({"id": i, "err": "not in the fake: " + str(op)})
