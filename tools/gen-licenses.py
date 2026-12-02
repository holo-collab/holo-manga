#!/usr/bin/env python3
"""Writes android/app/src/main/assets/licenses.html, the app's open-source licenses page.

It lists everything that ships inside the app: the Rust libraries built into
libmangareader.so, the Android libraries packed into the APK, code copied in from
other projects, and the bundled models. Each entry shows its license, its copyright
lines, and links to the full license text, which appears once at the end of the page.

Run it from the repository root after changing dependencies:

    python3 tools/gen-licenses.py

It needs cargo, the Android build (it runs gradlew to list the Android libraries)
and the downloaded Gradle and Cargo caches. Standard license texts live in
tools/license-texts/; texts for libraries that ship none of their own are in
tools/license-texts/extra/.
"""

import glob
import hashlib
import html
import io
import json
import os
import re
import subprocess
import sys
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TEXTS = os.path.join(ROOT, "tools", "license-texts")
OUT = os.path.join(ROOT, "android", "app", "src", "main", "assets", "licenses.html")
GRADLE_CACHE = os.path.expanduser("~/.gradle/caches/modules-2/files-2.1")
LICENSE_NAME = re.compile(r"^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)", re.I)
COPYRIGHT = re.compile(r"^\s*(copyright\b.*\d|copyright\s+(\(c\)|©)\s+\w|\(c\)\s*\d|©)", re.I)


class Texts:
    """License texts, each kept once; components refer to them by number."""

    def __init__(self):
        self.items = []  # (title, text)
        self.by_hash = {}

    def add(self, title, text):
        text = text.replace("\r\n", "\n").strip("\n")
        key = hashlib.sha1(" ".join(text.split()).encode()).hexdigest()
        if key not in self.by_hash:
            self.by_hash[key] = len(self.items)
            self.items.append((title, text))
        return self.by_hash[key]

    def standard(self, spdx):
        path = os.path.join(TEXTS, spdx + ".txt")
        if not os.path.exists(path):
            return None
        return self.add(spdx, open(path, encoding="utf-8").read())


def spdx_ids(expr):
    return [t for t in re.split(r"[\s()/]+|\bOR\b|\bAND\b|\bWITH\b", expr or "") if t and t not in ("OR", "AND", "WITH")]


def copyright_lines(texts):
    seen, out = set(), []
    for text in texts:
        for line in text.splitlines():
            # Some licence files are written as source comments ("// Copyright ...").
            line = line.strip().lstrip("/#*").strip()
            if COPYRIGHT.match(line) and "copyright notice" not in line.lower() and "copyright owner" not in line.lower() \
                    and "copyright license" not in line.lower() and line not in seen and len(line) < 200:
                seen.add(line)
                out.append(line)
    return out[:6]


def entry(name, version, license_expr, url, texts, text_ids, note=""):
    return {
        "name": name, "version": version, "license": license_expr, "url": url,
        "copyright": copyright_lines(texts), "texts": sorted(set(text_ids)), "note": note,
    }


# ---- Rust libraries ----

def rust_entries(t):
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--filter-platform", "aarch64-linux-android"], cwd=ROOT))
    pkgs = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = next(p["id"] for p in meta["packages"] if p["name"] == "manga-app")

    def is_proc_macro(p):
        return any("proc-macro" in tg["kind"] for tg in p["targets"])

    # Only what is linked into the app: normal dependencies, not build tools or macros.
    seen, stack = set(), [root]
    while stack:
        i = stack.pop()
        if i in seen:
            continue
        seen.add(i)
        for d in nodes[i]["deps"]:
            if any(k["kind"] is None for k in d["dep_kinds"]) and not is_proc_macro(pkgs[d["pkg"]]):
                stack.append(d["pkg"])

    out = []
    for i in seen:
        p = pkgs[i]
        if p["source"] is None:
            continue  # this app's own crates
        d = os.path.dirname(p["manifest_path"])
        files = []
        # git checkouts keep the license at the repository root, above the crate.
        for _ in range(4 if p["source"].startswith("git") else 1):
            files = [os.path.join(d, f) for f in sorted(os.listdir(d)) if LICENSE_NAME.match(f) and os.path.isfile(os.path.join(d, f))]
            if files or os.path.basename(os.path.dirname(d)) == "checkouts":
                break
            d = os.path.dirname(d)
        texts, ids = [], []
        for f in files:
            if f.lower().endswith((".pdf", ".html")):
                continue
            text = open(f, encoding="utf-8", errors="replace").read()
            texts.append(text)
            ids.append(t.add(f"{p['name']} — {os.path.basename(f)}", text))
        if not ids:
            ids = [x for x in (t.standard(s) for s in spdx_ids(p.get("license"))) if x is not None]
        git = re.match(r"git\+(https://[^?#]+)", p["source"])
        url = p.get("repository") or p.get("homepage") or (git.group(1) if git else f"https://crates.io/crates/{p['name']}")
        e = entry(p["name"], p["version"], p.get("license") or "see license text", url, texts, ids)
        if not e["copyright"] and p.get("authors"):
            # No notice in its files: name its authors as the package does (without e-mail addresses).
            names = [re.sub(r"\s*<[^>]*>", "", a).strip() for a in p["authors"]]
            e["copyright"] = ["By " + ", ".join(n for n in names if n)]
        out.append(e)

        if p["name"] == "holo-video-gl":
            shaders = os.path.join(os.path.dirname(p["manifest_path"]), "shaders")
            for folder, name, lic, url, note in [
                ("anime4k", "Anime4K shaders", "MIT", "https://github.com/bloc97/Anime4K", "Built into holo-video-gl."),
                ("sgsr", "Snapdragon Game Super Resolution 1", "BSD-3-Clause",
                 "https://github.com/SnapdragonStudios/snapdragon-gsr", "Built into holo-video-gl."),
                ("fsr", "AMD FidelityFX Super Resolution 1", "MIT", "https://github.com/GPUOpen-Effects/FidelityFX-FSR",
                 "Ported to OpenGL ES in holo-video-gl."),
                ("nis", "NVIDIA Image Scaling", "MIT", "https://github.com/NVIDIAGameWorks/NVIDIAImageScaling",
                 "Adapted for OpenGL ES in holo-video-gl."),
            ]:
                path = os.path.join(shaders, folder, "LICENSE")
                if os.path.exists(path):
                    text = open(path, encoding="utf-8").read()
                    out.append(entry(name, "", lic, url, [text], [t.add(f"{name} — LICENSE", text)], note))
        if p["name"] == "libsqlite3-sys":
            out.append(entry("SQLite", "", "blessing (public domain)", "https://sqlite.org/copyright.html", [],
                             [t.standard("blessing")], "Built in through libsqlite3-sys."))
    return sorted(out, key=lambda e: (e["name"].lower(), e["version"]))


# ---- Android libraries ----

POM_LICENSES = [("apache", "Apache-2.0"), ("mit", "MIT"), ("bsd 3", "BSD-3-Clause"), ("bsd-3", "BSD-3-Clause")]
# Google and JetBrains publish these without license details in the files Gradle keeps.
GROUP_LICENSES = [("androidx.", "Apache-2.0"), ("com.google.guava", "Apache-2.0"), ("org.jetbrains.kotlin", "Apache-2.0")]
EXTRA_TEXTS = {("uy.kohesive.injekt", None): "injekt.txt", ("org.brotli", None): "brotli.txt"}
NOT_OPEN = {"com.qualcomm.qti"}
# Who makes them, for Apache-licensed packages whose files carry no notice of their own.
MAKERS = [("androidx.", "The Android Open Source Project"), ("com.squareup.", "Square, Inc."),
          ("com.google.guava", "The Guava Authors"), ("org.jetbrains", "JetBrains"), ("io.reactivex", "Netflix, Inc. and RxJava contributors")]
FRIENDLY = {
    "androidx.media3": "AndroidX Media3 (video player)", "com.squareup.okhttp3": "OkHttp",
    "com.squareup.okio": "Okio", "com.squareup.zstd": "zstd-kmp", "com.google.guava": "Guava",
    "com.google.ai.edge.litert": "LiteRT", "io.reactivex": "RxJava", "org.brotli": "Brotli decoder",
    "org.jetbrains": "JetBrains annotations", "org.jetbrains.kotlin": "Kotlin standard library",
    "org.jetbrains.kotlinx": "Kotlin coroutines and serialization", "org.jsoup": "jsoup",
    "org.nanohttpd": "NanoHTTPD", "uy.kohesive.injekt": "Injekt",
    "com.qualcomm.qti": "Qualcomm QNN delegate for LiteRT",
}


def gradle_coords():
    out = subprocess.check_output(
        ["sh", "gradlew", ":app:dependencies", "--configuration", "releaseRuntimeClasspath", "-q"],
        cwd=os.path.join(ROOT, "android"), text=True)
    coords = set()
    for m in re.finditer(r"([\w.\-]+):([\w.\-]+):([\w.\-]+)(?: -> ([\w.\-]+))?", out):
        coords.add((m.group(1), m.group(2), m.group(4) or m.group(3)))
    return sorted(coords)


def pom_license(g, a, v):
    seen = set()
    while (g, a, v) not in seen:
        seen.add((g, a, v))
        poms = glob.glob(f"{GRADLE_CACHE}/{g}/{a}/{v}/*/*.pom")
        if not poms:
            return None, ""
        text = open(poms[0], encoding="utf-8", errors="replace").read()
        names = re.findall(r"<license>.*?<name>(.*?)</name>", text, re.S)
        url = re.search(r"<url>(.*?)</url>", text)
        if names:
            return names[0].strip(), url.group(1) if url else ""
        parent = re.search(r"<parent>.*?<groupId>(.*?)</groupId>.*?<artifactId>(.*?)</artifactId>.*?<version>(.*?)</version>", text, re.S)
        if not parent:
            return None, url.group(1) if url else ""
        g, a, v = parent.groups()
    return None, ""


def packaged_files(g, a, v):
    """The artifact's jar or aar, if it has one (platform lists and empty stubs do not)."""
    return [f for f in glob.glob(f"{GRADLE_CACHE}/{g}/{a}/{v}/*/*")
            if f.endswith((".jar", ".aar")) and not f.endswith(("-sources.jar", "-javadoc.jar"))]


def license_files_inside(path):
    found = []
    try:
        z = zipfile.ZipFile(path)
        zips = [z]
        if path.endswith(".aar") and "classes.jar" in z.namelist():
            zips.append(zipfile.ZipFile(io.BytesIO(z.read("classes.jar"))))
        for zz in zips:
            for n in zz.namelist():
                base = n.rsplit("/", 1)[-1]
                if LICENSE_NAME.match(base) and not n.endswith((".class", "/")):
                    found.append((base, zz.read(n)))
    except zipfile.BadZipFile:
        pass
    return found


def gradle_entries(t):
    groups = {}
    for g, a, v in gradle_coords():
        files = packaged_files(g, a, v)
        if not files:
            continue
        lic_name, url = pom_license(g, a, v)
        spdx = None
        if lic_name:
            low = lic_name.lower()
            spdx = next((s for k, s in POM_LICENSES if k in low), None)
        if spdx is None and lic_name is None:
            spdx = next((s for k, s in GROUP_LICENSES if g.startswith(k)), None)
        grp = groups.setdefault(g, {"artifacts": [], "license": set(), "url": url, "texts": [], "ids": [], "pdf": False})
        grp["artifacts"].append(f"{a} {v}")
        grp["license"].add(spdx or lic_name or "unknown")
        grp["url"] = grp["url"] or url
        for f in files:
            for base, data in license_files_inside(f):
                if base.lower().endswith(".pdf"):
                    grp["pdf"] = True
                    continue
                text = data.decode("utf-8", errors="replace")
                grp["texts"].append(text)
                grp["ids"].append(t.add(f"{g} — {base}", text))

    open_src, not_open = [], []
    for g, grp in sorted(groups.items()):
        lic = " / ".join(sorted(grp["license"]))
        extra = EXTRA_TEXTS.get((g, None))
        if extra:
            text = open(os.path.join(TEXTS, "extra", extra), encoding="utf-8").read()
            grp["texts"].append(text)
            grp["ids"].append(t.add(f"{g} — LICENSE", text))
        if not grp["ids"]:
            grp["ids"] = [x for x in (t.standard(s) for s in sorted(grp["license"])) if x is not None]
        name = FRIENDLY.get(g) or ("AndroidX " + g.split(".", 1)[1] if g.startswith("androidx.") else g)
        e = entry(f"{name} ({g})", ", ".join(sorted(grp["artifacts"])), lic, grp["url"], grp["texts"], grp["ids"])
        maker = next((m for k, m in MAKERS if g.startswith(k)), None)
        if not e["copyright"] and maker:
            e["copyright"] = ["By " + maker]
        if g in NOT_OPEN:
            e["note"] = "Not open source. Its license is a PDF inside the package." if grp["pdf"] else "Not open source."
            not_open.append(e)
        else:
            open_src.append(e)
    return open_src, not_open


# ---- Code copied into this app, and bundled models ----

def copied_entries(t):
    apache = t.standard("Apache-2.0")
    return [
        entry("Mihon", "", "Apache-2.0", "https://github.com/mihonapp/mihon", ["Copyright © 2015 Javier Tomás", "Copyright © 2024 Mihon Open Source Project"], [apache],
              "The extension interfaces (eu.kanade.tachiyomi.source, tachiyomi.core, mihon.core) are adapted from Mihon so manga extensions run unchanged."),
        entry("Aniyomi", "", "Apache-2.0", "https://github.com/aniyomiorg/aniyomi",
              ["Copyright © 2015 Javier Tomás", "Copyright © 2024 Mihon Open Source Project", "Copyright © 2024 Aniyomi Open Source Project"], [apache],
              "The anime extension interfaces (eu.kanade.tachiyomi.animesource) are adapted from Aniyomi so anime extensions run unchanged."),
    ]


def on_request_entries():
    """Qualcomm's AI chip files: not in the APK, downloaded from Maven Central only when the user asks."""
    note = ("Not part of the app. Downloaded from Maven Central only if you tap INSTALL under Settings → Reader "
            "to run page sharpening on the AI chip. Its license is in the downloaded package.")
    return [
        entry("Qualcomm QNN runtime", "2.51.0", "Qualcomm license (not open source)",
              "https://central.sonatype.com/artifact/com.qualcomm.qti/qnn-runtime", [], [], note),
        entry("Qualcomm QNN delegate for LiteRT", "2.51.0", "Qualcomm license (not open source)",
              "https://central.sonatype.com/artifact/com.qualcomm.qti/qnn-litert-delegate", [], [], note),
    ]


def font_entries(t):
    text = open(os.path.join(ROOT, "crates", "translate", "assets", "OFL.txt"), encoding="utf-8").read()
    pangolin = open(os.path.join(ROOT, "crates", "translate", "assets", "OFL-Pangolin.txt"), encoding="utf-8").read()
    return [entry("Comic Neue", "", "OFL-1.1", "https://github.com/crozynski/comicneue", [text],
                  [t.add("Comic Neue — OFL", text)], "The lettering on translated pages."),
            entry("Pangolin", "", "OFL-1.1", "https://github.com/google/fonts/tree/main/ofl/pangolin", [pangolin],
                  [t.add("Pangolin — OFL", pangolin)],
                  "The lettering on pages translated into Vietnamese, Turkish or Russian.")]


def translate_model_entries(t):
    """The translation pack: open models, downloaded only when the user asks."""
    apache, mit = t.standard("Apache-2.0"), t.standard("MIT")
    note = ("Not part of the app. Downloaded from the Holo Manga translation pack on Hugging Face only if you "
            "download it under Settings → Translation. Converted by this project from the release named. ")
    return [
        entry("comic-text-and-bubble-detector (RT-DETR v4-s)", "", "Apache-2.0",
              "https://huggingface.co/ogkalu/comic-text-and-bubble-detector", [], [apache], note + "Finds the text on a page."),
        entry("comic-text-mask", "", "MIT", "https://huggingface.co/TareHimself/comic-text-mask", [], [mit],
              note + "Marks the letters to wipe."),
        entry("PP-OCRv6 small, manga (Japanese reader)", "", "Apache-2.0",
              "https://huggingface.co/fumetodev/PP-OCRv6_small_rec_manga", [], [apache], note + "Reads Japanese lines."),
        entry("PP-OCRv6 small (Chinese reader)", "", "Apache-2.0",
              "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx", [], [apache], note + "Reads Chinese lines."),
        entry("Korean PP-OCRv5 mobile (Korean reader)", "", "Apache-2.0",
              "https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec", [], [apache], note + "Reads Korean lines."),
    ]


def model_entries(t):
    out = []
    for name, url, fname, note in [
        ("Real-ESRGAN General x4v3", "https://github.com/xinntao/Real-ESRGAN", "real-esrgan.txt",
         "The page sharpening model. This app ships an 8-bit version converted by this project from the original release."),
        ("XLSR", "https://github.com/quic/aimet-model-zoo", "aimet-model-zoo.txt",
         "The fast page sharpening model, from Qualcomm's AIMET model zoo. This app ships an 8-bit version converted by this project from the original release."),
    ]:
        text = open(os.path.join(TEXTS, "extra", fname), encoding="utf-8").read()
        out.append(entry(name, "", "BSD-3-Clause", url, [text], [t.add(f"{name} — LICENSE", text)], note))
    return out


# ---- The page ----

CSS = """
:root { color-scheme: light dark; --bg:#0c0c0c; --fg:#f2f2f2; --sub:#a8a8a8; --line:#262626; --acc:#33b5e5; --box:#151515; }
@media (prefers-color-scheme: light) { :root { --bg:#ffffff; --fg:#141414; --sub:#5a5a5a; --line:#e3e3e3; --acc:#0b7bb0; --box:#f5f5f5; } }
* { box-sizing: border-box; }
body { margin:0; padding:16px; background:var(--bg); color:var(--fg); font:15px/1.5 system-ui, sans-serif; }
h1 { font-size:22px; margin:4px 0 6px; } h2 { font-size:17px; margin:28px 0 8px; color:var(--acc); }
p.lead, .note, .meta { color:var(--sub); } .meta { font-size:13px; }
input { width:100%; padding:10px 12px; border-radius:8px; border:1px solid var(--line); background:var(--box); color:var(--fg); font-size:15px; }
details { border-bottom:1px solid var(--line); padding:8px 0; }
summary { cursor:pointer; overflow-wrap:anywhere; } summary b { font-weight:600; }
.lic { color:var(--acc); font-size:13px; }
.body { padding:6px 0 4px 14px; font-size:13px; overflow-wrap:anywhere; }
.body ul { margin:4px 0; padding-left:18px; }
a { color:var(--acc); }
pre { white-space:pre-wrap; overflow-wrap:anywhere; background:var(--box); padding:12px; border-radius:8px; font-size:12px; }
.text h3 { font-size:14px; margin:22px 0 6px; overflow-wrap:anywhere; }
"""

JS = """
const q = document.getElementById('q');
q.addEventListener('input', () => {
  const v = q.value.trim().toLowerCase();
  document.querySelectorAll('details.c').forEach(d => {
    d.style.display = !v || d.dataset.k.includes(v) ? '' : 'none';
  });
});
"""


def render(sections, t):
    e = html.escape
    count = sum(len(items) for _, _, items in sections)
    parts = [
        "<!doctype html><html lang='en'><head><meta charset='utf-8'>",
        "<meta name='viewport' content='width=device-width, initial-scale=1'>",
        f"<title>Open-source licenses</title><style>{CSS}</style></head><body>",
        "<h1>Open-source licenses</h1>",
        f"<p class='lead'>Holo Manga is built with {count} pieces of software and data made by other people. "
        "Each one is listed below with its license and copyright notice. Tap an entry for details; the full license "
        "texts are at the end of this page.</p>",
        "<input id='q' type='search' placeholder='Search by name or license'>",
    ]
    for title, lead, items in sections:
        parts.append(f"<h2>{e(title)} ({len(items)})</h2>")
        if lead:
            parts.append(f"<p class='note'>{e(lead)}</p>")
        for it in items:
            key = f"{it['name']} {it['license']} {it['version']}".lower()
            ver = f" <span class='meta'>{e(it['version'])}</span>" if it["version"] else ""
            parts.append(f"<details class='c' data-k='{e(key)}'><summary><b>{e(it['name'])}</b>{ver}<br>"
                         f"<span class='lic'>{e(it['license'])}</span></summary><div class='body'>")
            if it["note"]:
                parts.append(f"<div>{e(it['note'])}</div>")
            if it["copyright"]:
                parts.append("<ul>" + "".join(f"<li>{e(c)}</li>" for c in it["copyright"]) + "</ul>")
            if it["url"]:
                parts.append(f"<div><a href='{e(it['url'])}'>{e(it['url'])}</a></div>")
            links = ", ".join(f"<a href='#t{i}'>{e(t.items[i][0])}</a>" for i in it["texts"])
            if links:
                parts.append(f"<div>License text: {links}</div>")
            parts.append("</div></details>")
    parts.append("<h2>License texts</h2><div class='text'>")
    for i, (title, text) in enumerate(t.items):
        parts.append(f"<h3 id='t{i}'>{e(title)}</h3><pre>{e(text)}</pre>")
    parts.append(f"</div><script>{JS}</script></body></html>")
    return "\n".join(parts)


def main():
    t = Texts()
    rust = rust_entries(t)
    android_open, not_open = gradle_entries(t)
    sections = [
        ("Built into the app (Rust)", "", rust),
        ("Android libraries", "", android_open),
        ("Code adapted from other projects", "", copied_entries(t)),
        ("Bundled models", "", model_entries(t)),
        ("Bundled font", "", font_entries(t)),
        ("Translation models, downloaded only if you choose", "", translate_model_entries(t)),
        ("Not open source, included in the app", "", not_open),
        ("Not open source, downloaded only if you choose", "", on_request_entries()),
    ]
    sections = [sec for sec in sections if sec[2]]
    page = render(sections, t)
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "w", encoding="utf-8") as f:
        f.write(page)
    unknown = [i["name"] for title, _, items in sections if not title.startswith("Not open source")
               for i in items if "unknown" in i["license"] or not i["texts"]]
    print(f"wrote {os.path.relpath(OUT, ROOT)}: {sum(len(s[2]) for s in sections)} entries, "
          f"{len(t.items)} license texts, {len(page) // 1024} KB")
    if unknown:
        print("check these, no license found:", ", ".join(unknown))
        sys.exit(1)


if __name__ == "__main__":
    main()
