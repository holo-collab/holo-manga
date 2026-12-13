"""Write localized iOS permission prompts before signing an app bundle."""
import json
from pathlib import Path
import plistlib
import re
import sys

app, catalogs = map(Path, sys.argv[1:])
key = "NSFaceIDUsageDescription"
with (app / "Info.plist").open("rb") as source:
    english = plistlib.load(source)[key]
for path in catalogs.glob("*.json"):
    if not re.fullmatch("[a-z]{2}", path.stem):
        raise ValueError(f"Invalid language code {path.stem}")
    messages = json.loads(path.read_text(encoding="utf8"))
    directory = app / (path.stem + ".lproj")
    directory.mkdir(exist_ok=True)
    with (directory / "InfoPlist.strings").open("wb") as output:
        plistlib.dump({key: messages.get(english, english)}, output, fmt=plistlib.FMT_BINARY)
