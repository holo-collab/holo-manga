#!/usr/bin/env python3
"""Writes android/app/src/main/assets/licenses.html, the app's open-source licenses page.
With --desktop, writes crates/desktop/assets/licenses.html for the Linux, Windows and Mac app
instead (it also runs the desktop extension helper's Gradle build).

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
OUT_DESKTOP = os.path.join(ROOT, "crates", "desktop", "assets", "licenses.html")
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

def rust_entries(t, root_name="manga-app", platforms=("aarch64-linux-android",)):
    pkgs, seen = {}, set()
    for platform in platforms:
        meta = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--filter-platform", platform], cwd=ROOT))
        pkgs.update({p["id"]: p for p in meta["packages"]})
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        root = next(p["id"] for p in meta["packages"] if p["name"] == root_name)

        def is_proc_macro(p):
            return any("proc-macro" in tg["kind"] for tg in p["targets"])

        # Only what is linked into the app: normal dependencies, not build tools or macros.
        stack, here = [root], set()
        while stack:
            i = stack.pop()
            if i in here:
                continue
            here.add(i)
            for d in nodes[i]["deps"]:
                if any(k["kind"] is None for k in d["dep_kinds"]) and not is_proc_macro(pkgs[d["pkg"]]):
                    stack.append(d["pkg"])
        seen |= here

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
EXTRA_TEXTS = {("uy.kohesive.injekt", None): "injekt.txt", ("org.brotli", None): "brotli.txt", ("org.json", None): "json-java.txt"}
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
    "de.femtopedia.dex2jar": "dex2jar", "org.json": "JSON-java", "org.ow2.asm": "ASM",
}


def gradle_coords(project="android", task=":app:dependencies", config="releaseRuntimeClasspath"):
    out = subprocess.check_output(
        ["sh", "gradlew", task, "--configuration", config, "-q"],
        cwd=os.path.join(ROOT, project), text=True)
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


def gradle_entries(t, coords=None):
    groups = {}
    for g, a, v in coords if coords is not None else gradle_coords():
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


FFMPEG_ANDROID_VERSION = "6.0.1"
FFMPEG_ANDROID_SHA256 = "9b16b8731d78e596b4be0d720428ca42df642bb2d78342881ff7f5bc29fc9623"


def ffmpeg_android_entries(t):
    """The phone app's sound decoder: Media3's FFmpeg module over an LGPL FFmpeg, built by tools/build-ffmpeg-decoder.sh."""
    lgpl21 = open(os.path.join(TEXTS, "extra", "mpv-LGPL-2.1.txt"), encoding="utf-8").read()
    apache = t.standard("Apache-2.0")
    return [
        entry("FFmpeg (sound decoder)", FFMPEG_ANDROID_VERSION, "LGPL-2.1-or-later",
              f"https://ffmpeg.org/releases/ffmpeg-{FFMPEG_ANDROID_VERSION}.tar.xz",
              ["Copyright © the FFmpeg developers"], [t.add("FFmpeg — LGPL 2.1", lgpl21)],
              "Plays ac3, eac3, dts and truehd sound on phones that cannot. Built as an LGPL build "
              "(without --enable-gpl and without --enable-nonfree, only the ac3, eac3, dca, truehd and mlp decoders) "
              "by the script tools/build-ffmpeg-decoder.sh from the source release ffmpeg-" + FFMPEG_ANDROID_VERSION +
              ".tar.xz (sha256 " + FFMPEG_ANDROID_SHA256 + "), from https://ffmpeg.org/releases/ffmpeg-" +
              FFMPEG_ANDROID_VERSION + ".tar.xz. It is the separate file libffmpegJNI.so inside the app."),
        entry("Media3 FFmpeg decoder module", "1.9.2", "Apache-2.0", "https://github.com/androidx/media/tree/1.9.2/libraries/decoder_ffmpeg",
              ["Copyright © 2019 The Android Open Source Project"], [apache],
              "The glue between the player and FFmpeg, built from source with the script above."),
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


# ---- The desktop app ----

MPV_COMMIT = "6a981983120a7008d206bfd754837749ab8ea128"
FFMPEG_COMMIT = "a2c031c45"
ENGINE = os.path.join(TEXTS, "engine")
# The copyright of a license text itself, not of the library under it.
LICENSE_AUTHORS = ("Free Software Foundation", "Sam Hocevar")


def engine_part_entries(t, mac=False):
    """Every library built into libmpv-2.dll beside mpv and FFmpeg: the list in
    tools/engine-parts.json, with the files tools/fetch-engine-licenses.py saved. With
    mac, the Mac engine's libraries instead (tools/engine-parts-macos.json), each its own
    file in the app's Frameworks folder."""
    name = "engine-parts-macos.json" if mac else "engine-parts.json"
    parts = json.load(open(os.path.join(ROOT, "tools", name), encoding="utf-8"))
    mpl2 = None
    out = []
    for p in parts:
        folder = os.path.join(ENGINE + ("-macos" if mac else ""), p["id"])
        source, ref = open(os.path.join(folder, "SOURCE"), encoding="utf-8").read().split("\n")[:2]
        texts, ids = [], []
        for f in sorted(os.listdir(folder)):
            path = os.path.join(folder, f)
            if f == "SOURCE" or f.startswith("crates") or not os.path.isfile(path):
                continue
            text = open(path, encoding="utf-8", errors="replace").read()
            texts.append(text)
            ids.append(t.add(f"{p['name']} — {f.replace('__', '/')}", text))
            if p["id"] == "subrandr":
                mpl2 = ids[-1]
        e = entry(p["name"], p["version"], p["license"], source.removesuffix(".git"), texts, ids)
        e["copyright"] = p.get("copyright") or [
            c.replace("<br>", "").strip() for c in e["copyright"]
            if not any(a in c for a in LICENSE_AUTHORS) and not c.lower().startswith("copyright holder")
        ] or [f"Copyright © the {p['name']} authors and contributors (see its source)"]
        at = f"at {ref}" if not ref.endswith((".tar.gz", ".tar.xz", ".tar.bz2")) else f"release file {ref}"
        where = "Mac only, in the app's Frameworks folder." if mac else "Built into libmpv-2.dll."
        e["note"] = f"{p['what']} {where} Source: {source.removesuffix('.git')} {at}."
        out.append(e)
        if p.get("rust_root"):
            for c in json.load(open(os.path.join(folder, "crates.json"), encoding="utf-8")):
                sub = os.path.join(folder, "crates", f"{c['name']}-{c['version']}")
                ctexts = [open(os.path.join(sub, f), encoding="utf-8", errors="replace").read() for f in c["files"]]
                cids = [t.add(f"{c['name']} — {f}", x) for f, x in zip(c["files"], ctexts)]
                if not cids:
                    cids = [x for x in (t.standard(i) for i in spdx_ids(c["license"])) if x is not None]
                ce = entry(c["name"], c["version"], c["license"] or "see license text", c["url"], ctexts, cids,
                           f"Rust library inside subrandr, built into libmpv-2.dll.")
                if not ce["copyright"] and c["authors"]:
                    ce["copyright"] = ["By " + ", ".join(a for a in c["authors"] if a)]
                out.append(ce)
    for e in out:
        if e["name"] == "libpsl" and mpl2 is not None:
            # The Public Suffix List compiled into libpsl is under the MPL 2.0.
            e["texts"] = sorted(set(e["texts"]) | {mpl2})
            e["note"] += " Its built-in Public Suffix List (https://publicsuffix.org) is under the Mozilla Public License 2.0."
    return out


def engine_entries(t):
    """mpv's engine in the Windows app: the LGPL build, kept as its own file."""
    mpv_text = open(os.path.join(TEXTS, "extra", "mpv-LGPL-2.1.txt"), encoding="utf-8").read()
    lgpl3 = open(os.path.join(TEXTS, "extra", "ffmpeg-LGPL-3.0.txt"), encoding="utf-8").read()
    gpl3 = open(os.path.join(TEXTS, "extra", "ffmpeg-GPL-3.0.txt"), encoding="utf-8").read()
    where = ("Windows only: the file libmpv-2.dll among the app's parts, which the app unpacks into its data folder. "
             "It stays its own file: you may replace it with your own build of the same mpv version, and nothing in "
             "the app's terms forbids changing it or taking it apart to fix it. On Linux the app uses the mpv "
             "library already on the computer instead. ")
    recipe = ("Built as an LGPL build (-Dgpl=false, FFmpeg without --enable-gpl) by "
              "https://github.com/zhongfly/mpv-winbuild, release 2026-12-02-6a98198312, from the recipe at "
              "https://github.com/shinchiro/mpv-winbuild-cmake with its compile-lgpl-libmpv.patch. ")
    return [
        entry("mpv (libmpv)", MPV_COMMIT[:10], "LGPL-2.1-or-later", f"https://github.com/mpv-player/mpv/tree/{MPV_COMMIT}",
              ["Copyright © the mpv developers, and the MPlayer and mplayer2 developers before them"],
              [t.add("mpv — LICENSE.LGPL", mpv_text)],
              "The video engine inside the app's player. " + where + recipe +
              f"Source: https://github.com/mpv-player/mpv/tree/{MPV_COMMIT}"),
        entry("FFmpeg", FFMPEG_COMMIT, "LGPL-3.0-or-later", f"https://github.com/FFmpeg/FFmpeg/tree/{FFMPEG_COMMIT}",
              ["Copyright © the FFmpeg developers"],
              [t.add("FFmpeg — COPYING.LGPLv3", lgpl3), t.add("FFmpeg — COPYING.GPLv3 (part of the LGPL version 3)", gpl3)],
              "Reads and decodes the video, built into libmpv-2.dll. " + recipe +
              f"Source: https://github.com/FFmpeg/FFmpeg/tree/{FFMPEG_COMMIT}. "
              "The other libraries built into that file are listed below, each with its license."),
    ] + engine_part_entries(t)


IOS_MPVKIT = "1.1.0-n9.0.2"

# (name, version, SPDX-style licence, upstream URL, what it does, engine texts folder or None, extra standard licence ids)
IOS_PARTS = [
    ("libplacebo", "7.360.1", "LGPL-2.1-or-later", "https://code.videolan.org/videolan/libplacebo", "Video scaling and colour.", "libplacebo", []),
    ("dav1d", "1.5.3", "BSD-2-Clause", "https://code.videolan.org/videolan/dav1d", "Decodes AV1 video in software.", "dav1d", []),
    ("GnuTLS", "3.8.11", "LGPL-2.1-or-later", "https://www.gnutls.org", "Secure connections (https) for FFmpeg.", None, ["mpv-LGPL-2.1"]),
    ("Nettle and Hogweed", "as built in gnutls-build 3.8.11", "LGPL-3.0-or-later (also offered under GPL-2.0-or-later; used under the LGPL)", "https://www.lysator.liu.se/~nisse/nettle/", "Encryption used by GnuTLS.", None, ["ffmpeg-LGPL-3.0"]),
    ("GMP", "as built in gnutls-build 3.8.11", "LGPL-3.0-or-later (also offered under GPL-2.0-or-later; used under the LGPL)", "https://gmplib.org", "Large-number maths used by GnuTLS and FFmpeg.", None, ["ffmpeg-LGPL-3.0"]),
    ("OpenSSL", "3.3.5", "Apache-2.0", "https://www.openssl.org", "Encryption routines linked beside GnuTLS.", "openssl", []),
    ("libass", "0.17.5", "ISC", "https://github.com/libass/libass", "Subtitle drawing code linked into the fallback player (the app draws subtitle text itself).", "libass", []),
    ("FreeType", "as built in libass-build 0.17.5", "FTL OR GPL-2.0-or-later (used under the FreeType License)", "https://freetype.org", "Font rendering used by libass.", "freetype", []),
    ("HarfBuzz", "as built in libass-build 0.17.5", 'MIT ("Old MIT")', "https://harfbuzz.github.io", "Text shaping used by libass.", "harfbuzz", []),
    ("FriBidi", "as built in libass-build 0.17.5", "LGPL-2.1-or-later", "https://github.com/fribidi/fribidi", "Right-to-left text used by libass.", "fribidi", []),
    ("libunibreak", "as built in libass-build 0.17.5", "Zlib", "https://github.com/adah1972/libunibreak", "Line breaking used by libass.", "libunibreak", []),
    ("uchardet", "0.0.8", "MPL-1.1 OR GPL-2.0-or-later OR LGPL-2.1-or-later (used under MPL-1.1)", "https://www.freedesktop.org/wiki/Software/uchardet/", "Guesses the text encoding of subtitle files.", "uchardet", []),
    ("Little CMS (lcms2)", "2.17.0", "MIT", "https://www.littlecms.com", "Colour management.", "lcms2", []),
    ("libbluray", "1.4.0", "LGPL-2.1-or-later", "https://www.videolan.org/developers/libbluray.html", "Reads Blu-ray structures (linked in, not used by the app).", "libbluray", []),
    ("uavs3d", "1.2.1 (MPVKit fix build)", "BSD-3-Clause", "https://github.com/uavs3/uavs3d", "Decodes AVS3 video.", "uavs3d", []),
    ("libdovi", "3.3.2", "MIT", "https://github.com/quietvoid/dovi_tool", "Reads Dolby Vision data.", None, ["MIT"]),
    ("shaderc", "2025.5.0", "Apache-2.0", "https://github.com/google/shaderc", "Compiles shaders for libplacebo.", "shaderc", []),
    ("MoltenVK", "1.4.2", "Apache-2.0", "https://github.com/KhronosGroup/MoltenVK", "Vulkan on Metal, linked with libplacebo (the app draws with OpenGL ES).", None, ["Apache-2.0"]),
    ("Mozilla CA certificate list", "Debian ca-certificates bundle of 2026-08-13", "MPL-2.0", "https://wiki.mozilla.org/CA", "The trusted certificate list the fallback player checks https sites against (file cacert.pem in the app).", "subrandr", []),
]


def ios_fallback_entries(t):
    """The fallback player on iPhone: MPVKit's LGPL build (no GPL parts), linked statically."""
    mpv_text = open(os.path.join(TEXTS, "extra", "mpv-LGPL-2.1.txt"), encoding="utf-8").read()
    lgpl3 = open(os.path.join(TEXTS, "extra", "ffmpeg-LGPL-3.0.txt"), encoding="utf-8").read()
    gpl3 = open(os.path.join(TEXTS, "extra", "ffmpeg-GPL-3.0.txt"), encoding="utf-8").read()
    where = ("iPhone only, linked into the app (the fallback player for video the system player cannot play, such as AV1 "
             "on phones without an AV1 chip). The LGPL build: mpv with -Dgpl=false, FFmpeg with --enable-version3 and "
             "without --enable-gpl, from MPVKit " + IOS_MPVKIT + " (https://github.com/mpvkit/MPVKit, the non-GPL variant). ")
    out = [
        entry("mpv (libmpv)", "0.41.0", "LGPL-2.1-or-later", "https://github.com/mpv-player/mpv/tree/v0.41.0",
              ["Copyright © the mpv developers, and the MPlayer and mplayer2 developers before them"],
              [t.add("mpv — LICENSE.LGPL", mpv_text)],
              "The video engine of the fallback player. " + where +
              "Because it is linked statically, you may relink the app with your own build of this library: the app's "
              "build keeps the static libraries and a how-to for that."),
        entry("FFmpeg", "n9.0.2", "LGPL-3.0-or-later", "https://github.com/FFmpeg/FFmpeg/tree/n9.0.2",
              ["Copyright © the FFmpeg developers"],
              [t.add("FFmpeg — COPYING.LGPLv3", lgpl3), t.add("FFmpeg — COPYING.GPLv3 (part of the LGPL version 3)", gpl3)],
              "Reads and decodes the video. " + where),
    ]
    for name, version, lic, url, what, folder, extra in IOS_PARTS:
        texts, ids = [], []
        if folder:
            d = os.path.join(ENGINE, folder)
            for f in sorted(os.listdir(d)):
                path = os.path.join(d, f)
                if f == "SOURCE" or f.startswith("crates") or not os.path.isfile(path):
                    continue
                text = open(path, encoding="utf-8", errors="replace").read()
                texts.append(text)
                ids.append(t.add(f"{name} — {f.replace('__', '/')}", text))
        for x in extra:
            path = os.path.join(TEXTS, "extra", x + ".txt")
            if os.path.exists(path):
                text = open(path, encoding="utf-8").read()
                texts.append(text)
                ids.append(t.add(f"{x} text", text))
            else:
                i = t.standard(x)
                if i is not None:
                    ids.append(i)
        e = entry(name, version, lic, url, texts, ids, f"{what} iPhone only, linked into the app's fallback player (MPVKit {IOS_MPVKIT}).")
        if not e["copyright"]:
            e["copyright"] = [f"Copyright © the {name} authors and contributors (see its source)"]
        out.append(e)
    return out


MAC_MPV = "0.36.0"
MAC_FFMPEG = "6.0"


def mac_engine_entries(t):
    """mpv's engine in the Mac app: media-kit's LGPL build, as separate library files."""
    mpv_text = open(os.path.join(TEXTS, "extra", "mpv-LGPL-2.1.txt"), encoding="utf-8").read()
    lgpl3 = open(os.path.join(TEXTS, "extra", "ffmpeg-LGPL-3.0.txt"), encoding="utf-8").read()
    gpl3 = open(os.path.join(TEXTS, "extra", "ffmpeg-GPL-3.0.txt"), encoding="utf-8").read()
    where = ("Mac only: the file libmpv.dylib in the app's Frameworks folder (Holo Manga.app/Contents/Frameworks). "
             "It stays its own file: you may replace it with your own build of the same mpv version, and nothing in "
             "the app's terms forbids changing it or taking it apart to fix it. ")
    recipe = ("Built as an LGPL build (mpv -Dgpl=false; FFmpeg with --enable-version3 and without --enable-gpl) by "
              "https://github.com/media-kit/libmpv-darwin-build, release v0.7.3, file "
              "libmpv-libs_v0.7.3_macos-arm64-video-full.tar.gz. ")
    ff = "libavcodec, libavfilter, libavformat, libavutil, libswresample and libswscale"
    return [
        entry("mpv (libmpv)", MAC_MPV, "LGPL-2.1-or-later", f"https://github.com/mpv-player/mpv/tree/v{MAC_MPV}",
              ["Copyright © the mpv developers, and the MPlayer and mplayer2 developers before them"],
              [t.add("mpv — LICENSE.LGPL", mpv_text)],
              "The video engine inside the app's player. " + where + recipe +
              f"Source: https://github.com/mpv-player/mpv/archive/refs/tags/v{MAC_MPV}.tar.gz"),
        entry("FFmpeg", MAC_FFMPEG, "LGPL-3.0-or-later", "https://ffmpeg.org",
              ["Copyright © the FFmpeg developers"],
              [t.add("FFmpeg — COPYING.LGPLv3", lgpl3), t.add("FFmpeg — COPYING.GPLv3 (part of the LGPL version 3)", gpl3)],
              f"Reads and decodes the video. Mac only: the files {ff} (.dylib) in the app's Frameworks folder. " +
              recipe + f"Source: https://ffmpeg.org/releases/ffmpeg-{MAC_FFMPEG}.tar.xz, with the four patches "
              "in that build's patches folder. The other libraries beside it are listed below, each with its license."),
    ] + engine_part_entries(t, mac=True)


def shader_entries(t):
    d = os.path.join(ROOT, "crates", "desktop", "assets", "mpv")
    anime = open(os.path.join(d, "LICENSE-Anime4K"), encoding="utf-8").read()

    def header(f):
        lines = []
        for line in open(os.path.join(d, f), encoding="utf-8"):
            if not line.startswith("//"):
                break
            lines.append(line[2:].strip())
        return "\n".join(lines).strip()

    out = [entry("Anime4K shaders", "", "MIT", "https://github.com/bloc97/Anime4K", [anime],
                 [t.add("Anime4K — LICENSE", anime)], "Video upscaler shaders run by the player.")]
    for f, name, url in [("FSR.glsl", "AMD FidelityFX Super Resolution 1", "https://github.com/GPUOpen-Effects/FidelityFX-FSR"),
                         ("NVScaler.glsl", "NVIDIA Image Scaling", "https://github.com/NVIDIAGameWorks/NVIDIAImageScaling")]:
        text = header(f)
        out.append(entry(name, "", "MIT", url, [text], [t.add(f"{name} — notice in {f}", text)],
                         "Video upscaler. The app runs its own version of it on the graphics chip (written "
                         "from this file, with NIS's filter tables copied in)."))
    return out


def java_entries():
    return [entry("Eclipse Temurin (Java runtime)", "25", "GPL-2.0 with Classpath Exception", "https://adoptium.net",
                  ["Copyright © Oracle and/or its affiliates, and the OpenJDK contributors"], [],
                  "Runs the manga and anime extensions. Packed with the app as its own folder (jre); its license "
                  "texts are in that folder's legal directory.")]


def nvidia_entries():
    return [entry("NVIDIA Video Effects (RTX Video Super Resolution and Frame Generation)", "0.2.0.0",
                  "NVIDIA license (not open source)", "https://pypi.nvidia.com/nvidia-vfx/", [], [],
                  "Not part of the app. Downloaded from NVIDIA's own package server only if you choose NVIDIA RTX "
                  "for pages or video on a computer with an RTX card. Its license is in the downloaded package.")]


def desktop_main():
    t = Texts()
    rust = rust_entries(t, "holo-desktop", ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc", "aarch64-apple-darwin"))
    helper = gradle_coords("desktop/ext-helper", "dependencies", "runtimeClasspath")
    java_open, java_not_open = gradle_entries(t, helper)
    sections = [
        ("Built into the app (Rust)", "", rust),
        ("The video engine (Windows)", "", engine_entries(t)),
        ("The video engine (Mac)", "", mac_engine_entries(t)),
        ("Extension helper (Java)", "", java_open + java_entries()),
        ("Code adapted from other projects", "", copied_entries(t)),
        ("Video upscaler shaders", "", shader_entries(t)),
        ("Bundled models", "", model_entries(t)),
        ("Bundled font", "", font_entries(t)),
        ("Translation models, downloaded only if you choose", "", translate_model_entries(t)),
        ("Not open source, included in the app", "", java_not_open),
        ("Not open source, downloaded only if you choose", "", nvidia_entries()),
    ]
    write(OUT_DESKTOP, [sec for sec in sections if sec[2]], t)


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
        ("Android libraries", "", android_open + ffmpeg_android_entries(t)),
        ("Code adapted from other projects", "", copied_entries(t)),
        ("Fallback video player (iPhone)", "", ios_fallback_entries(t)),
        ("Bundled models", "", model_entries(t)),
        ("Bundled font", "", font_entries(t)),
        ("Translation models, downloaded only if you choose", "", translate_model_entries(t)),
        ("Not open source, included in the app", "", not_open),
        ("Not open source, downloaded only if you choose", "", on_request_entries()),
    ]
    write(OUT, [sec for sec in sections if sec[2]], t)


def write(out, sections, t):
    page = render(sections, t)
    os.makedirs(os.path.dirname(out), exist_ok=True)
    with open(out, "w", encoding="utf-8") as f:
        f.write(page)
    # The Java runtime's texts are in its own folder, not repeated here.
    unknown = [i["name"] for title, _, items in sections if not title.startswith("Not open source")
               for i in items if ("unknown" in i["license"] or not i["texts"]) and not i["name"].startswith("Eclipse Temurin")]
    print(f"wrote {os.path.relpath(out, ROOT)}: {sum(len(s[2]) for s in sections)} entries, "
          f"{len(t.items)} license texts, {len(page) // 1024} KB")
    if unknown:
        print("check these, no license found:", ", ".join(unknown))
        sys.exit(1)


if __name__ == "__main__":
    desktop_main() if "--desktop" in sys.argv[1:] else main()
