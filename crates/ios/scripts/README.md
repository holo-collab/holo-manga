Script files for the iPhone app: steps that act by NAME on what the page drew (no touches from outside).

Run: `--script-file=@docs/run.txt` (a file in the app's Documents; `@docs/` is that folder). Results go to
Documents/script-result.txt (PASS/FAIL per step, then `SCRIPT DONE pass=N fail=M`); pictures to Documents/shots/,
dumps to Documents/script/.
Simulator: put the file in the app's Documents (`xcrun simctl get_app_container <udid> dev.holomanga.ios.probe data`)
and `xcrun simctl launch <udid> dev.holomanga.ios.probe --skip-setup=modern --script-file=@docs/run.txt`.
Device: copy the file into the app's Documents (Files app, or the signing helper's devctl.sh) and launch with the same argument.

Steps: `tap "words"` (or `back`, `header:1`..) · `tap-nth "words" N` · `tap-at 0.5 0.5` (screen fractions) · `long-press "words"` · `swipe up|down|left|right [in "words"]` ·
`type "text"` / `type-submit "text"` · `wait 500` · `wait-for "words" [secs]` · `wait-gone "words" [secs]` · `wait-idle` · `expect "words"` · `expect-no "words"` ·
`shot name` · `dump name` · `restore-file name.zip` (a backup in Documents) · `note words`. See crates/ios/src/script.rs.
A tap that finds nothing, or several things, stops the script and lists what is on screen.

sweep/: the scripts of the function sweep (first-start guide, extension lists, reading, downloads, backup and restore, settings,
categories, search, player). They expect the test extension list on http://127.0.0.1:8765 (an index.json plus modules served from the Mac);
f23-f25 need a clip in Documents and `--play-url=file://<Documents>/clip.mp4`. Plain http:// video addresses are blocked by the system.
