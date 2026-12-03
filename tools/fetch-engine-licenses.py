#!/usr/bin/env python3
"""Fetches the license files of every library built into libmpv-2.dll, the Windows video
engine (see tools/bundle-desktop.sh), into tools/license-texts/engine/<part>/.

The engine is zhongfly/mpv-winbuild release 2026-12-02-6a98198312, built from
shinchiro/mpv-winbuild-cmake with its LGPL patch. Its recipe builds most parts from each
project's newest source, so the files are taken as they stood at the build time.
The list of parts is tools/engine-parts.json; gen-licenses.py --desktop reads both.

The Mac app's engine is a different build: media-kit/libmpv-darwin-build v0.7.3, whose
libraries ship as separate files. Its list is tools/engine-parts-macos.json, each part
taken from the exact release file that build used; --mac fetches those into
tools/license-texts/engine-macos/<part>/.

    tools/fetch-engine-licenses.py            fetch what is missing
    tools/fetch-engine-licenses.py --again    fetch everything again
    tools/fetch-engine-licenses.py --mac      the same for the Mac's engine
"""
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PARTS = os.path.join(ROOT, "tools", "engine-parts.json")
OUT = os.path.join(ROOT, "tools", "license-texts", "engine")
BUILT = "2026-12-02T16:03:00Z"
NAMES = re.compile(r"^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)([._-].*)?$", re.I)


def git(*args, cwd=None):
    return subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True, text=True, timeout=600).stdout


def from_git(url, subdirs, dest, tag=None, extra=(), skip=()):
    with tempfile.TemporaryDirectory() as tmp:
        repo = os.path.join(tmp, "r")
        if tag:
            git("clone", "-q", "--bare", "--filter=blob:none", "--depth=1", "--branch", tag, url, repo)
            sha = git("rev-parse", "HEAD^{commit}", cwd=repo).strip()
        else:
            try:
                git("clone", "-q", "--bare", "--filter=blob:none", "--shallow-since=2026-06-01", url, repo)
            except subprocess.CalledProcessError:
                git("clone", "-q", "--bare", "--filter=blob:none", "--depth=1", url, repo)
            sha = git("rev-list", "-1", f"--before={BUILT}", "HEAD", cwd=repo).strip() or git("rev-parse", "HEAD", cwd=repo).strip()
        got = []
        for path in extra:
            data = subprocess.run(["git", "cat-file", "-p", f"{sha}:{path}"], cwd=repo, check=True,
                                  capture_output=True, timeout=600).stdout
            if path.endswith(".h"):
                # Only the license comment at the top of a header.
                m = re.match(rb"\s*(/\*.*?\*/)", data, re.S)
                data = m.group(1) + b"\n" if m else b""
            save(dest, path.replace("/", "__"), data)
            got.append(path)
        for sub in subdirs:
            prefix = f"{sha}:{sub}" if sub else sha
            for line in git("ls-tree", prefix, cwd=repo).splitlines():
                kind, name = line.split()[1], line.split("\t", 1)[1]
                if kind == "blob" and NAMES.match(name) and name not in skip and not name.endswith(".cfg"):
                    path = f"{sub}/{name}" if sub else name
                    data = subprocess.run(["git", "cat-file", "-p", f"{sha}:{path}"], cwd=repo, check=True,
                                          capture_output=True, timeout=600).stdout
                    save(dest, path.replace("/", "__"), data)
                    got.append(path)
        return (f"{tag} " if tag else "") + sha[:12], got


def rust_crates(url, sha, root, dest):
    """The Rust libraries compiled into a Rust part on Windows (not build tools or macros),
    each with its license files, into dest/crates/<name-version>/ and dest/crates.json."""
    with tempfile.TemporaryDirectory() as tmp:
        work = os.path.join(tmp, "w")
        git("clone", "-q", url, work)
        git("checkout", "-q", sha, cwd=work)
        meta = json.loads(subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-gnu"],
            cwd=work, check=True, capture_output=True, text=True, timeout=900).stdout)
    pkgs = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    macro = lambda p: any("proc-macro" in t["kind"] for t in p["targets"])  # noqa: E731
    stack, seen = [next(i for i, p in pkgs.items() if p["name"] == root)], set()
    while stack:
        i = stack.pop()
        if i in seen:
            continue
        seen.add(i)
        for d in nodes[i]["deps"]:
            if any(k["kind"] is None for k in d["dep_kinds"]) and not macro(pkgs[d["pkg"]]):
                stack.append(d["pkg"])
    listed = []
    for i in sorted(seen, key=lambda i: pkgs[i]["name"]):
        p = pkgs[i]
        if p["source"] is None:
            continue  # the part's own crates, covered by its license
        folder = os.path.dirname(p["manifest_path"])
        files = sorted(f for f in os.listdir(folder) if NAMES.match(f) and os.path.isfile(os.path.join(folder, f)))
        sub = os.path.join(dest, "crates", f"{p['name']}-{p['version']}")
        for f in files:
            save(sub, f, open(os.path.join(folder, f), "rb").read())
        listed.append({"name": p["name"], "version": p["version"], "license": p.get("license") or "",
                       "url": p.get("repository") or f"https://crates.io/crates/{p['name']}", "files": files,
                       "authors": [re.sub(r"\s*<[^>]*>", "", a).strip() for a in p.get("authors") or []]})
    save(dest, "crates.json", json.dumps(listed, indent=1).encode())
    return len(listed)


def from_tarball(url, subdirs, dest, skip=(), extra=()):
    data = urllib.request.urlopen(url, timeout=300).read()
    got = []
    with tarfile.open(fileobj=io.BytesIO(data)) as t:
        for m in t.getmembers():
            parts = m.name.split("/", 1)
            if len(parts) < 2 or not m.isfile():
                continue
            sub, name = os.path.split(parts[1])
            if (sub in subdirs and NAMES.match(name) and name not in skip) or parts[1] in extra:
                path = f"{sub}/{name}" if sub else name
                save(dest, path.replace("/", "__"), t.extractfile(m).read())
                got.append(path)
    return os.path.basename(url), got


def save(dest, name, data):
    os.makedirs(dest, exist_ok=True)
    with open(os.path.join(dest, name), "wb") as f:
        f.write(data)


def main():
    global OUT
    again = "--again" in sys.argv
    parts_file = PARTS
    if "--mac" in sys.argv:
        parts_file = os.path.join(ROOT, "tools", "engine-parts-macos.json")
        OUT = os.path.join(ROOT, "tools", "license-texts", "engine-macos")
    parts = json.load(open(parts_file, encoding="utf-8"))
    failed = []
    for p in parts:
        dest = os.path.join(OUT, p["id"])
        if not again and os.path.isdir(dest) and os.listdir(dest):
            continue
        subdirs = p.get("dirs", [""])
        if os.path.isdir(dest):
            shutil.rmtree(dest)
        try:
            if p["source"].endswith((".tar.gz", ".tar.xz", ".tar.bz2")):
                ref, got = from_tarball(p["source"], subdirs, dest, p.get("skip", ()), p.get("extra", ()))
            else:
                ref, got = from_git(p["source"], subdirs, dest, p.get("tag"), p.get("extra", ()), p.get("skip", ()))
        except Exception as e:  # noqa: BLE001 - report every failure at the end
            failed.append(f"{p['id']}: {e}")
            continue
        if not got:
            failed.append(f"{p['id']}: no license file found in {subdirs}")
            continue
        if p.get("rust_root"):
            n = rust_crates(p["source"], ref.split()[-1], p["rust_root"], dest)
            got.append(f"{n} Rust libraries")
        save(dest, "SOURCE", f"{p['source']}\n{ref}\n".encode())
        print(f"{p['id']}: {ref} {', '.join(got)}")
    if failed:
        print("\nFAILED:\n" + "\n".join(failed), file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
