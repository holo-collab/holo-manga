# Holo Manga (`holo-manga`)

Pure Rust OpenGL ES 3.0 manga reader and anime player for Android with a Mihon/Tachiyomi and Aniyomi extension compatibility host, offline CBZ/downloaded chapter and episode support, manga translation into 14 languages, and on-device Qualcomm Snapdragon NPU 4x AI super-resolution.

## Interface languages

Desktop, Android and iOS share a language picker at **More → Settings → Appearance → App language**.
The app follows the device by default. English and an initial Indonesian translation are bundled.
Some screens and native dialogs still use English. This setting leaves manga translation and source filters unchanged.

See [the contributor guide](translations/README.md) to translate the app. Maintainers can use a separate
repository for pull requests. Run these commands from the app checkout, replacing the example path
with the path of the translation checkout.

```sh
# Once, prepare an empty checkout with catalogs, contributor instructions and a CI check.
python3 tools/translations.py seed ../holo-translations

# After adding UI messages, update both English templates.
python3 tools/translations.py export
python3 tools/translations.py export ../holo-translations/translations

# After reviewing a translation revision, validate and copy its catalogs into the app.
python3 tools/translations.py import ../holo-translations/translations
python3 tools/translations.py check
cargo test -p manga-core --lib i18n::
```

Commit the JSON changes with the reviewed translation revision in the commit message.
Import keeps existing languages omitted from the checkout. Remove retired catalogs explicitly.
Cargo discovers language files at build time. Builds need neither Python nor a network connection
to read the bundled translations.

For new UI messages use `st.tr("English text")` before measuring or drawing the label.
The exporter recognizes literal calls and selected groups of enum labels. Check the generated diff
when adding indirect labels. Keep action identifiers, user content and extension data out of the catalog.

## Features
- **Pure Rust Dark Holo UI & GPU Renderer**: Single-call instanced OpenGL ES 3.0 batch renderer (`manga-draw` + `manga-platform`) with 120Hz ViewPager-style page drags, spline fling physics, and dual-page auto-spread on foldable / tablet displays (`>= 580dp`).
- **Dual-Page & Paged Reader**: RTL, LTR, Vertical Webtoon, and Dual-Page modes with focal-point pinch zoom, double-tap zoom, seamless previous/next chapter transitions, and quick HUD toggles.
- **On-Device AI Upscaler (`manga-app/src/upscale.rs`)**:
  - Executes quantized `Real-ESRGAN-General-x4v3` and `XLSR` (`w8a8`, `128x128 -> 512x512` overlapping tiles) directly in Rust via the `LiteRT 1.4.2` C API (`libtensorflowlite_jni.so`).
  - Runs on the graphics chip by default through Google's open-source LiteRT GPU delegate (`libtensorflowlite_gpu_jni.so`), with the LiteRT XNNPACK CPU as a last resort.
  - Optional: **Sharpen downloaded chapters** sharpens each page once after it downloads and saves it at 2x as JPEG, so reading it later needs no upscaling (pages already 2600 px or larger are kept as they are).
  - Optional: on supported Snapdragon chips (Hexagon `V68`–`V81`), Settings → Reader can download Qualcomm's QNN runtime and LiteRT delegate (2.51.0) from Maven Central (`NpuRuntime.kt`) to run on the faster AI chip. These Qualcomm files are not open source and are never packed into the APK.
- **Manga translation (`holo-translate` crate)**:
  - The **TL** button on a chapter downloads it, finds the speech balloons, reads the text on the phone, and letters the translation back into the balloons. It reads Japanese, Korean, Chinese, and languages written in Latin letters such as English and Indonesian, and translates into 14 languages, from English and Indonesian to Vietnamese and Russian. Originals are kept; **TL ON / OFF** in the reader switches between them.
  - By default only the words leave the phone. They go to a service you set up in Settings → Translation: any OpenAI-compatible server (including one you run yourself), Anthropic or Gemini, with your own key, which is never put in backups. The model is picked from the service's own list, and **Reasoning** can lower how long a thinking model works on each request, for speed and cost.
  - Optional: **Send text pictures** also sends a picture of each text box, so the service can read letters the phone misread. It costs more, and pictures of the text leave the phone.
  - A chapter is sent as one conversation, so names and tone stay the same from page to page, and the next pages are read while a request is out.
  - The reading models are a separate download, one per language. On supported Snapdragon phones they run on the AI chip, using the same optional Qualcomm runtime as page sharpening.
  - More → Translations lists every run with a step-by-step log, so a refusal or a failed request can be seen and retried.
- **Anime (Aniyomi extensions)**:
  - Installs and runs Aniyomi anime extension APKs alongside manga extensions; the library has separate **Manga** and **Anime** tabs, and library updates and their notifications count episodes.
  - **Player** (`holo-player` video crates + AndroidX Media3): GPU-drawn controls, server and quality picker, subtitles, skip back/forward buttons (length set in settings), swipes for brightness and volume, a screen lock, previous/next episode, and resume from where you stopped. Episodes are marked watched past a set point.
  - **Stream relay** (`StreamProxy.kt`): plays HLS and MP4 streams through a local relay that adds the extension's headers and cookies, unlocks AES-128 HLS pieces, and fixes audio the phone can't play as-is.
  - **Read-ahead** (`ReadAhead.kt`): once an episode starts, the rest of it is fetched in the background (two connections at most, so sites don't refuse), so seeking is instant and the episode keeps playing if the connection drops. Reopening an episode reuses saved video links and stored pieces.
  - **Episode downloads** (`EpisodeDownloader.kt`): HLS and MP4 episodes with subtitles for offline viewing, with resume after a failed try and cancel from the episode row.
  - **Smooth motion**: optional frames drawn in between the video's own on the graphics chip, so fast scenes move more smoothly. Pick 2x to 5x in Settings → Player: 2x turns 24 frames a second into 48, 5x into 120, and the app asks the screen to refresh at that rate where it can. Hard-to-follow moments (smoke, flashes) are blended, and scene cuts are left as they are.
  - **Video upscaler**: optional GPU sharpening for low-resolution video, applied only when the picture is enlarged. Pick Anime4K, Snapdragon GSR 1, AMD FSR 1 or NVIDIA NIS in Settings → Player (the last three need OpenGL ES 3.1).
  - **AV1 software fallback**: phones without a hardware AV1 decoder play AV1 streams through `rav1d`.
  - Anime, episodes and watch positions are included in `.tachibk` backups.
- **Mihon/Tachiyomi Compatibility**: Loads installed Mihon 1.x extension APKs (`ExtensionHost.kt`), supports `.tachibk` backup export/import, repo management, chapter deduplication (`DEDUP`), and offline chapter downloads.

## Samples

### Translation: local, budget cloud and cloud models
Six pages each from one Japanese, one Korean and one Chinese chapter translated into English, and from one English chapter translated into Indonesian. Each was translated three times by the app with the same settings: by a local model (Qwen3.8 Flash Next, abliterated, IQ3_S, thinking off), by a budget cloud model (GPT 6 Luna, low reasoning) and by a cloud model (Claude Sonnet 5.5). The last column is the published translation of the same chapter, done by people, for reference.

![Japanese page](.github/readme/translate-ja.jpg)
![Korean page](.github/readme/translate-ko.jpg)
![Chinese page](.github/readme/translate-zh.jpg)
![English page into Indonesian](.github/readme/translate-en-id.jpg)

- All three are readable and follow the story. On plain dialogue they are close to each other and to the published translations.
- Both cloud models kept names and odd words right where the local one guessed: "kopi luwak" (local: "Co-piracle"), "Oh, it's Touya." (local: "It's Fuyuya."), "Maybe Sera and I..." (local: "Tapun, you and me and Sera").
- GPT 6 Luna is close to Sonnet on most lines and sometimes catches the tone better: 无所谓个头啊 became ""Didn't do anything," my ass!" (published: "The hell it is."; Sonnet: "What do you mean, "no big deal"?"; local: "It was no big deal at all.").
- Where the phone misread the text, Sonnet usually left it alone, while Luna and the local model made something up. 嘿嘿嘿 read as 黑黑黑 came out as "Heh heh heh." from Sonnet, "B-b-b-boyfriend?!" from Luna and "Bl-bl-black..." from the local model.
- Luna also slipped on a few small words: 안녕 선배 ("hi, senpai") became "Bye, senpai!".
- Into Indonesian, all three wrote natural, casual Indonesian. The cloud models were closest to the published wording: for "You're being too careless!" Sonnet wrote "Kamu terlalu ceroboh!", word for word what the human translator wrote, and Luna "Kau terlalu ceroboh!".
- All three are only as good as what the phone reads, since they are sent the same words. Two columns set so close that they touch (别擅自 / 上我留级啊, "Don't go making me repeat a year!"), two-line captions set close together (どこに行っても / コーヒーの匂いがする！) now read correctly, and English comic lettering in capitals reads well. Lettering drawn into the artwork (그렇 겠죠, "Yeah, I know.") is still not picked up, and white captions on a dark background can still be misread.

### Upscalers and smooth motion
The desktop app can enlarge manga pages with XLSR or Real-ESRGAN, sharpen video with Anime4K, AMD FSR, NVIDIA NIS, NVIDIA RTX VSR (on NVIDIA cards that support it) or Apple MetalFX (on a Mac), and build in-between frames with NVIDIA RTX frame generation where it is available. NVIDIA RTX Video HDR is downloaded by the app, but the player cannot show HDR yet.

<sub>Translation samples from *RE: united*, *Futari no Kyori no Hakari kata* (Korean edition) and *Wolf-chan wa Sumashitai* (Chinese edition) with their English editions, and *To Aru Myouto no Nichijou* in English with its Indonesian edition, as found on MangaDex, shown only to compare the translations. All rights belong to their owners.</sub>

## Building

### Prerequisites
- Rust toolchain with `aarch64-linux-android` target (`rustup target add aarch64-linux-android`)
- Android SDK & NDK `28.2.13676358`
- JDK 17+

### 1. Build Native Rust Library (`arm64-v8a`)
```powershell
$ndk = "$env:ANDROID_HOME\ndk\28.2.13676358\toolchains\llvm\prebuilt\windows-x86_64\bin"
$env:CC_aarch64_linux_android = "$ndk\aarch64-linux-android28-clang.cmd"
$env:AR_aarch64_linux_android = "$ndk\llvm-ar.exe"
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$ndk\aarch64-linux-android28-clang.cmd"

cargo test -p manga-core
cargo build -p manga-app --target aarch64-linux-android --release
New-Item -ItemType Directory -Force -Path android\app\src\main\jniLibs\arm64-v8a | Out-Null
Copy-Item -Force target\aarch64-linux-android\release\libmangareader.so android\app\src\main\jniLibs\arm64-v8a\libmangareader.so
```

### 2. Build Android APK
```powershell
cd android
.\gradlew.bat assembleRelease
```

The release APK is written to `android/app/build/outputs/apk/release/app-release.apk`.

### 3. Open-source licenses page
The in-app licenses page (Settings → About → Open-source licenses) is `android/app/src/main/assets/licenses.html`. Regenerate it after changing Rust or Android dependencies:
```sh
python3 tools/gen-licenses.py
```
It lists every Rust crate linked into the app, every Android library in the APK, code adapted from Mihon and Aniyomi, and the bundled models, with their license texts.
