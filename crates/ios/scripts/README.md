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

Third pass (sweep/n*.txt). They need a few helpers outside the app, all on the Mac that runs the simulator:
- n01: a fresh install; switching the update schedule on is what asks for notification permission (never the start).
- n02, n08: `--play-url=http://127.0.0.1:PORT/stream.m3u8` against a loopback server that answers the playlist and then never sends the video
  (a few lines of Python; ThreadingMixIn HTTPServer, sleep in the segment handler). The slow-source card shows after 30 seconds.
- n03: the extension list on 127.0.0.1:8765 with KickAssAnime installed (live site, one episode).
- n04: the translation pack (sorter, tracer, one reader) copied into the app's data folder, two chapters of a page image under
  Documents/Local/<title>/<chapter>/, and a fake OpenAI-style service on the loopback (replies "Fake translation N-M" to each numbered box).
  The address and key typed in the script are the fake's; no real service is used. Answer the system's notification question once per install first.
- n05: the same local chapters; "Sharpen pages" on; the log shows `sharpening page N` and `sharpened page N: now WxH` (the simulator's graphics are slow: about 15 s a page).
- n06: MangaDex installed from the list, one title added, then moved to a local folder title ("Move to another source").
- n07: starts the download of one episode from KickAssAnime. HLS downloads take the best stream (1080p, about 550 MB for a 23 minute episode), so it was stopped.
