"""Write localized iOS permission prompts before signing an app bundle."""
import json
from pathlib import Path
import plistlib
import re
import sys

app, catalogs = map(Path, sys.argv[1:])
keys = ("NSFaceIDUsageDescription", "NSCameraUsageDescription", "NSLocalNetworkUsageDescription", "NSBluetoothAlwaysUsageDescription", "NSPhotoLibraryAddUsageDescription")
with (app / "Info.plist").open("rb") as source:
    plist = plistlib.load(source)
english_map = {k: plist[k] for k in keys if k in plist}
for path in catalogs.glob("*.json"):
    if not re.fullmatch("[a-z]{2}", path.stem):
        raise ValueError(f"Invalid language code {path.stem}")
    messages = json.loads(path.read_text(encoding="utf8"))
    directory = app / (path.stem + ".lproj")
    directory.mkdir(exist_ok=True)
    strings = {k: messages.get(v, v) for k, v in english_map.items()}
    with (directory / "InfoPlist.strings").open("wb") as output:
        plistlib.dump(strings, output, fmt=plistlib.FMT_BINARY)
