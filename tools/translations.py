"""Export English UI messages and validate or import a reviewed catalog checkout."""
import argparse
import json
import re
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BUNDLED = ROOT / "translations"


def rust_literal(literal):
    # Rust writes Unicode escapes with braces, JSON uses literal characters.
    return json.loads(re.sub(r'\\u\{([0-9a-fA-F]{1,6})\}',
                             lambda m: json.dumps(chr(int(m[1], 16)))[1:-1], literal))


def template():
    core = ROOT / "crates/core/src"
    keys = set()
    # Literal call sites can span lines or contain escaped quotes. Only collect
    # explicitly marked strings, never extension content or arbitrary diagnostics.
    for src in (core, ROOT / "crates/ui/src", ROOT / "crates/desktop/src", ROOT / "crates/ios/src", ROOT / "crates/app/src"):
        for path in src.rglob("*.rs"):
            if "tests" in path.name:
                continue
            source = path.read_text(encoding="utf8")
            if path.name == "i18n.rs":
                source = source.split("#[cfg(test)]", 1)[0]
            keys.update(rust_literal(literal) for literal in re.findall(
                r'(?:\.tr\s*\(|i18n::translate\(\s*[^,]+,)\s*("(?:[^"\\\n]|\\.)*")\s*,?\s*\)', source))
    android = ROOT / "android/app/src/main/java"
    for path in android.rglob("*.kt"):
        keys.update(json.loads(literal) for literal in re.findall(
            r'\buiText\(\s*("(?:[^"\\\n]|\\.)*")\s*\)', path.read_text(encoding="utf8")))
    ios = (ROOT / "tools/bundle-ios.sh").read_text(encoding="utf8")
    keys.update(re.findall(r'<key>(?:NSFaceIDUsageDescription|NSCameraUsageDescription|NSLocalNetworkUsageDescription|NSPhotoLibraryAddUsageDescription)</key><string>([^<]+)</string>', ios))
    web = ROOT / "crates/ios/csrc/web.m"
    keys.update(re.findall(r'messages\[@"([^"]+)"\]', web.read_text(encoding="utf8")))
    # These labels are selected by an enum or constant before lookup.
    for name in ("ui", "ui_types", "ui_setup", "model", "ui_library", "ui_more", "ui_choices"):
        source = (core / f"{name}.rs").read_text(encoding="utf8")
        keys.update(re.findall(r'(?:MainTab|BrowseSubTab|LibSheetTab|SettingsSection|SetupPage|LibraryDisplay|LibrarySort|ReaderMode)::\w+ => "([A-Z][^"]*)"', source))
        keys.update(re.findall(r'const (?:PRIVATE_EMPTY_TITLE|EMPTY_TITLE|TRANSLATIONS_TITLE|BIG_ROW_NAME|OFFICIAL_LIST_LABEL): &str = "([^"]+)"', source))
    source = (core / "ui_settings_wide.rs").read_text(encoding="utf8")
    rows = source.split("pub fn settings_rows(", 1)[1].split("let hidden =", 1)[0]
    keys.update(re.findall(r'\(\s*"([A-Z][^"\n]*)"\s*[,)]', rows))
    keys.difference_update({"Holo Manga", "CARGO_PKG_VERSION", "Version "})
    for name in ("ui_select", "ui_library", "ui_auto_update", "ui_auto_backup", "big_menu", "ui_translate"):
        source = (core / f"{name}.rs").read_text(encoding="utf8")
        keys.update(re.findall(r'(?:SelAction|TrayAct|LibNote)::[^\n]+? => "([^"]+)"', source))
        keys.update(re.findall(r'MenuEntry::\w+, "([^"]+)"', source))
        if name.startswith("ui_auto_"):
            keys.update(re.findall(r'=> "([A-Z][^"]+)"', source.split("impl AppState")[0]))
    calendar = (core / "ui.rs").read_text(encoding="utf8")
    keys.update(re.findall(r'"([A-Z][a-z]{2})"', calendar.split("const MONTHS:", 1)[1].split(";", 2)[1]))
    keys.update(re.findall(r'"([A-Z][a-z]{2})"', calendar.split("const WEEKDAYS:", 1)[1].split(";", 2)[1]))
    keys.update(re.findall(r'\btr\("([^"]+)"\)', calendar.split("fn day_words(", 1)[1].split("fn civil_from_days", 1)[0]))
    keys.update(["Now", "Didn't finish", "Undo", "Repos", "On failure",
                 "Scan", "Export", "Import",
                 "Translation pack", "Read Japanese", "Read Korean", "Read Chinese",
                 "Read English, Indonesian and more", "Pages sent at once", "Send text pictures to the AI service",
                 "Show translated pages", "1. Service", "2. Address", "3. Key", "4. Model", "5. Reasoning", "6. Check connection"])
    keys.update(["Small", "Normal", "Large", "Larger", "Unread", "Unwatched",
                 "Last watched", "Unwatched count", "Total episodes", "Latest episode",
                 "Show unread count badge", "Show unwatched count badge"])
    return {"@name": "English", **{k: k for k in sorted(keys)}}


def unique(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate JSON key")
    return result


def validate(path, english):
    if not re.fullmatch("[a-z]{2}", path.stem):
        raise ValueError("expected a lowercase two-letter language code")
    data = json.loads(path.read_text(encoding="utf8"), object_pairs_hook=unique)
    if not isinstance(data, dict) or not data.get("@name") or len(data) < 2:
        raise ValueError("expected @name and at least one translation")
    if path.stem == "en" and data != english:
        raise ValueError("English template is stale. Run tools/translations.py export")
    for key, value in data.items():
        if key not in english:
            raise ValueError(f"unknown message {key!r}")
        if not isinstance(value, str) or not value.strip() or not value.isprintable():
            raise ValueError(f"invalid text for {key!r}")
        value.encode("utf8")
        if sorted(re.findall(r"{[^{}]*}", key)) != sorted(re.findall(r"{[^{}]*}", value)) or any(
            key.count(c) != value.count(c) for c in "{}"
        ):
            raise ValueError(f"incorrect placeholders for {key!r}")
    print(f"{path.name}  {len(data)-1}/{len(english)-1}")
    return data


def write(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("seed", "export", "check", "import"))
    parser.add_argument("directory", nargs="?", type=Path, default=BUNDLED)
    args = parser.parse_args()
    if args.command == "seed":
        if args.directory == BUNDLED or args.directory.exists() and any(
            entry.name != ".git" for entry in args.directory.iterdir()
        ):
            parser.error("seed needs a new directory or empty checkout")
        for path in (Path(__file__).resolve(), ROOT / ".github/workflows/translations.yml",
                     *BUNDLED.glob("*.json")):
            dest = args.directory / path.relative_to(ROOT)
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, dest)
        guide = (BUNDLED / "README.md").read_text(encoding="utf8")
        (args.directory / "README.md").write_text(guide.replace("(en.json)", "(translations/en.json)"), encoding="utf8")
        return
    # A copy of this script can also check a standalone translation repository.
    if args.command == "check" and not (ROOT / "crates/core/src").exists():
        english = json.loads((args.directory / "en.json").read_text(encoding="utf8"), object_pairs_hook=unique)
        if english.get("@name") != "English" or any(k != v for k, v in english.items() if k != "@name"):
            parser.error("invalid English template")
    else:
        english = template()
    if args.command == "export":
        args.directory.mkdir(parents=True, exist_ok=True)
        write(args.directory / "en.json", english)
        return
    catalogs = {}
    for path in sorted(args.directory.glob("*.json")):
        try:
            catalogs[path.name] = validate(path, english)
        except (OSError, ValueError) as error:
            parser.error(f"{path}: {error}")
    if "en.json" not in catalogs:
        parser.error("missing en.json")
    if args.command == "import":
        # Validate everything before changing the bundled snapshot.
        for old in BUNDLED.glob("*.json"):
            if old.name not in catalogs:
                validate(old, english)
        for name, data in catalogs.items():
            write(BUNDLED / name, data)


if __name__ == "__main__":
    main()
