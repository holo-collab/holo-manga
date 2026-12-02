# Holo Manga (`manga-reader-rs`)

Pure Rust OpenGL ES 3.0 manga reader and anime player for Android with a Mihon/Tachiyomi and Aniyomi extension compatibility host, offline CBZ/downloaded chapter and episode support, manga translation into 14 languages, and on-device Qualcomm Snapdragon NPU 4x AI super-resolution.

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
  - By default only the words leave the phone. They go to a service you set up in Settings → Translation: any OpenAI-compatible server (including one you run yourself), Anthropic or Gemini, with your own key, which is never put in backups. The model is picked from the service's own list.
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
  - **Video upscaler**: optional GPU sharpening for low-resolution video, applied only when the picture is enlarged. Pick Anime4K, Snapdragon GSR 1, AMD FSR 1 or NVIDIA NIS in Settings → Player (the last three need OpenGL ES 3.1).
  - **AV1 software fallback**: phones without a hardware AV1 decoder play AV1 streams through `rav1d`.
  - Anime, episodes and watch positions are included in `.tachibk` backups.
- **Mihon/Tachiyomi Compatibility**: Loads installed Mihon 1.x extension APKs (`ExtensionHost.kt`), supports `.tachibk` backup export/import, repo management, chapter deduplication (`DEDUP`), and offline chapter downloads.

## Samples

### Manga page sharpening (4x)
The same spots on one page, enlarged 4x: the page's own pixels, a plain enlarge with no AI, and the two models the reader offers. XLSR keeps screentone and shading; Real-ESRGAN gives the cleanest ink lines and text but smooths shading away. Both run the same on the graphics chip and the optional AI chip.

![Eye and glasses](.github/readme/upscale-face.png)
![Speech bubble text](.github/readme/upscale-text.png)
![Hair lines](.github/readme/upscale-hair.png)

### Translation: local model vs cloud model
Six pages each from one Japanese, one Korean and one Chinese chapter, translated twice by the app with the same settings: once by a local model (Qwen3.8 Flash Next, abliterated, IQ3_S, thinking off) and once by a cloud model (Claude Sonnet 5.5). The last column is the published English edition of the same chapter, for reference.

![Japanese page](.github/readme/translate-ja.jpg)
![Korean page](.github/readme/translate-ko.jpg)
![Chinese page](.github/readme/translate-zh.jpg)

- Both are readable and follow the story. On plain dialogue they are close to each other and to the published English.
- The cloud model kept names and odd words right where the local one guessed: "Joyo? Joyo? No!!" (local: "Jojo"), "Sera" (local: "Sela"), "kopi luwak" (local: "Co-pil-ac"), "Oh, it's Touya." (local: "It's Fuyuya...?").
- It also caught sounds better: a giggle came out as "Heh heh heh." (published: "Tee-hee."; local: "B-b-but it w-was—").
- Given a scrap of loose text, the cloud model tended to leave it alone and the local model to translate it, sometimes well: "Don't fail and get held back!" (published: "Don't you dare get me held back a year.").
- Both are only as good as what the phone reads, since they are sent the same words. Two-line captions set close together (どこに行っても / コーヒーの匂いがする！, "No matter where I go, I smell coffee!") and short names written down the page (早苗, Sanae) now read correctly. Lettering drawn into the artwork (그렇 겠죠, "Yeah, I know.") is still not picked up, and white captions on a dark background can still be misread.

### Translation: English into Indonesian
Six pages of an English chapter translated into Indonesian the same two ways. The last column is a published Indonesian translation of the same chapter, done by people.

![English page into Indonesian](.github/readme/translate-en-id.jpg)

- The phone reads English lettering well, including all-caps comic fonts. Both models give natural, casual Indonesian close to the published version.
- The cloud model came closer to the published wording: "Kamu terlalu ceroboh!" for "You're being too careless!", word for word what the human translator wrote (local: "Kau terlalu berani!", too bold).
- It kept one voice throughout, casual "kamu" and "aku" like the published version, while the local model slipped into formal "Saya" for one line.
- As in the other chapters, the cloud model left scraps the phone misread alone, and the local model made something up for them: sound marks became "K-K-K-K-K?".

### Anime4K in the player
A 360p stream on a 1080p screen, paused on the same shot, without and with Anime4K.

![Bookshelves](.github/readme/anime4k-shelves.png)
![Character and picture frame](.github/readme/anime4k-character.png)

### All four video upscalers
A 1080p frame shrunk to 360p and compressed like a low-quality stream, then enlarged back to 1080p by each upscaler on a Snapdragon 845 phone. Anime4K draws the boldest lines; GSR and FSR stay closest to the original; NIS enlarges at most 2x and leaves the rest to a plain stretch.

![Eyes](.github/readme/video-upscalers-eyes.png)
![Shop corner](.github/readme/video-upscalers-shop.png)

<sub>Sample crops from *You Are a Four-Leaf Clover* (Koushi), *Frieren: Beyond Journey's End* (Madhouse) and *Hotel Inhumans* season 2, shown only to compare the upscalers. Translation samples from *RE: united*, *Futari no Kyori no Hakari kata* (Korean edition) and *Wolf-chan wa Sumashitai* (Chinese edition) with their English editions, and *To Aru Myouto no Nichijou* in English with its Indonesian edition, as found on MangaDex, shown only to compare the translations. All rights belong to their owners.</sub>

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
