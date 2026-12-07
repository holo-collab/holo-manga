#!/usr/bin/env python3
# Stands in for the Torrentio add-on in the desktop app's tests: the same start line, the same
# secret in every address, and a few fixed answers. It ends when its input closes or on /stop.
import json, os, secrets, struct, sys, threading, zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

data = sys.argv[sys.argv.index("--data") + 1] if "--data" in sys.argv else "."
os.makedirs(data, exist_ok=True)
if os.path.exists(os.path.join(data, "fail")):
    print(json.dumps({"error": "The add-on could not start: no room"}), flush=True)
    sys.exit(1)
with open(os.path.join(data, "started.log"), "a") as f:
    f.write("start\n")

SECRET = secrets.token_hex(16)

def png():
    raw = b"".join(b"\x00" + b"\x00\xff\x00\xff" * 4 for _ in range(5))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 4, 5, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")

class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def reply(self, code, body=None, kind="application/json"):
        raw = b"" if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def handle_any(self):
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n) if n else b""
        with open(os.path.join(data, "requests.log"), "a") as f:
            f.write(self.command + " " + self.path + " " + body.decode() + "\n")
        prefix = "/" + SECRET + "/"
        if not self.path.startswith(prefix):
            return self.reply(404)
        path, _, query = self.path[len(prefix):].partition("?")
        port = self.server.server_address[1]
        if path == "feed":
            return self.reply(200, {"items": [{"source_id": 7340000001, "url": "kitsu:1", "title": "Frieren", "kind": 1,
                "thumbnail_url": "http://127.0.0.1:%d%scover.png" % (port, prefix)}], "more": False, "asked": query})
        if path == "details":
            return self.reply(200, {"source_id": 7340000001, "url": "kitsu:1", "title": "Frieren", "status": 2, "kind": 1})
        if path == "episodes":
            return self.reply(200, [{"url": "series/kitsu:1:2", "name": "Episode 2", "chapter_number": 2.0, "date_upload": 5},
                                    {"url": "series/kitsu:1:1", "name": "Episode 1", "chapter_number": 1.0, "date_upload": 4}])
        if path == "videos":
            return self.reply(200, [{"name": "Torrentio", "lazy": False, "token": "tio|series/kitsu:1:1", "videos": [
                {"token": "tio|" + "a" * 40 + "|3", "title": "1080p · 1 GB · 5 sharers", "url": "", "resolution": 1080, "headers": {}}]}])
        if path == "resolve":
            token = json.loads(body or b"{}").get("token", "")
            if "bad" in token:
                return self.reply(504, {"error": "Nobody is sharing this version right now. Pick another one."})
            if "foreign" in token:
                return self.reply(200, {"token": token, "title": "x.mkv", "url": "http://evil.example/x.mkv", "headers": {}})
            return self.reply(200, {"token": token, "title": "x.mkv", "url": "http://127.0.0.1:%d%sstream/%s/3/x.mkv" % (port, prefix, "a" * 40), "headers": {}})
        if path == "cover.png":
            return self.reply(200, png(), "image/png")
        if path == "stats":
            hash = query.split("hash=")[-1]
            if hash.startswith("c" * 8):
                import time
                time.sleep(6)
            if hash.startswith("b" * 8):
                return self.reply(200, {"state": "blocked", "down_bps": 0, "sharers": 0, "have_bytes": 0, "waited_ms": 0, "error": "You are on mobile data."})
            return self.reply(200, {"state": "loading", "down_bps": 2048, "up_bps": 10, "sharers": 3, "have_bytes": 4096, "file_bytes": 99999, "waited_ms": 1500, "since_last_byte_ms": 40, "error": ""})
        if path == "settings":
            return self.reply(200, {"store_limit_bytes": 1, "mobile_data": False})
        if path in ("close", "network"):
            return self.reply(200, {})
        if path == "stop":
            self.reply(200, {})
            threading.Timer(0.05, lambda: os._exit(0)).start()
            return
        self.reply(404)

    do_GET = do_POST = do_HEAD = handle_any

srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
print(json.dumps({"port": srv.server_address[1], "secret": SECRET, "version": "0.1.0"}), flush=True)

def watch_input():
    sys.stdin.read()
    os._exit(0)

threading.Thread(target=watch_input, daemon=True).start()
srv.serve_forever()
