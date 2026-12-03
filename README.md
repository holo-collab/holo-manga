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

### Manga page sharpening (4x)
The same spots on one page, enlarged 4x: the page's own pixels, a plain enlarge with no AI, and the two models the reader offers. XLSR keeps screentone and shading; Real-ESRGAN gives the cleanest ink lines and text but smooths shading away. Both run the same on the graphics chip and the optional AI chip.

![Eye and glasses](.github/readme/upscale-face.png)
![Speech bubble text](.github/readme/upscale-text.png)
![Hair lines](.github/readme/upscale-hair.png)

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

### Anime4K in the player
A 360p stream on a 1080p screen, paused on the same shot, without and with Anime4K.

![Bookshelves](.github/readme/anime4k-shelves.png)
![Character and picture frame](.github/readme/anime4k-character.png)

### All four video upscalers
A 1080p frame shrunk to 360p and compressed like a low-quality stream, then enlarged back to 1080p by each upscaler on a Snapdragon 845 phone. The first tile is the original 1080p frame, kept only to check against; the second is the small frame every upscaler was given. Anime4K draws the boldest lines; GSR and FSR stay closest to the original; NIS enlarges at most 2x and leaves the rest to a plain stretch.

![Eyes](.github/readme/video-upscalers-eyes.png)
![Shop corner](.github/readme/video-upscalers-shop.png)

### On the desktop, with NVIDIA RTX
Measured on the desktop app with an RTX 4090 laptop graphics card. Each test shrinks real pictures, lets every method enlarge or rebuild them, and compares the result with the original. In every picture below, the first tile is that original (no method ever sees it) and the second is the shrunk version every method was given. Apple MetalFX ran in the Mac app on a Mac mini M2. Three scores: PSNR and SSIM say how close the pixels are (higher is better); LPIPS says how different the result looks, judged by a network trained on what people notice (lower is better). "Best" counts the pictures where a method had the lowest LPIPS.

#### Manga page sharpening (4x)
Five pages shrunk from 3855x5432 to 857x1208, then enlarged 4x to 3428x4832. XLSR and Real-ESRGAN ran exactly as the app runs them. NVIDIA RTX ran at the same 4x size for a fair comparison (the app draws RTX pages 4096 pixels tall).

| Method | PSNR | SSIM | LPIPS | Best |
|---|---|---|---|---|
| Plain enlarge | 16.12 | 0.753 | 0.386 | 0/5 |
| XLSR | **18.16** | **0.835** | **0.184** | **5/5** |
| Real-ESRGAN | 17.39 | 0.832 | 0.200 | 0/5 |
| NVIDIA RTX | 17.59 | 0.825 | 0.204 | 0/5 |

XLSR wins on every page. It keeps screentone dots that Real-ESRGAN paints over with flat grey. RTX keeps the dots too, but softer, and draws thinner ink lines. The eye is shown at twice real size: the dots inside it were lost when the page was shrunk, so no method can bring them back.

![Eye](.github/readme/desktop-sharpen-eye.png)
![Town](.github/readme/desktop-sharpen-town.png)
![Speech bubble text](.github/readme/desktop-sharpen-text.png)

#### Video upscalers in the desktop player
28 frames, 14 from a soft-looking show and 14 from a sharp one, shrunk and enlarged back to 1080p as the desktop player draws them. Numbers are LPIPS (lower is better) and how many of the 14 frames each method won.

| Method | Soft, 360p | Soft, 360p compressed | Soft, 720p | Sharp, 360p | Sharp, 360p compressed | Sharp, 720p |
|---|---|---|---|---|---|---|
| Off (plain stretch) | 0.063 (0) | 0.143 (0) | **0.007 (7)** | 0.103 (0) | 0.179 (0) | 0.013 (1) |
| Anime4K | 0.082 (0) | 0.136 (1) | 0.035 (0) | 0.098 (1) | 0.149 (0) | 0.028 (0) |
| AMD FSR | 0.046 (4) | 0.119 (3) | 0.010 (5) | 0.078 (0) | 0.147 (0) | **0.011 (9)** |
| NVIDIA NIS | **0.042 (5)** | 0.120 (3) | 0.009 (2) | 0.073 (3) | 0.144 (1) | 0.012 (4) |
| NVIDIA RTX VSR | 0.076 (0) | 0.124 (3) | 0.048 (0) | 0.074 (4) | **0.119 (11)** | 0.043 (0) |
| Apple MetalFX (Mac) | 0.043 (5) | **0.118 (4)** | 0.025 (0) | **0.071 (6)** | 0.143 (2) | 0.024 (0) |

- RTX VSR is clearly best on a sharp show streamed at low quality: it won 11 of 14 frames and smooths away the blocky compression the others keep.
- It also cleans up pictures that need no cleaning, so on clean 720p it comes last. Leave it for low-quality streams.
- FSR and NIS are the safe choice on clean video. On a 720p source the plain stretch is already almost perfect.
- On a Mac, MetalFX does about as well as NIS on 360p video and has the best average on two of the sets. Like RTX VSR, it softens clean 720p, so it helps most on low-resolution streams.

![Eyes](.github/readme/desktop-upscalers-eyes.png)
![Face](.github/readme/desktop-upscalers-face.png)
![Forest](.github/readme/desktop-upscalers-forest.png)

#### Real low-resolution manga
Pages from two chapters that only exist at about 800 pixels wide (*Inu ga Hito ni Naru Hanashi* and *Kinnikuman II-Sei*), enlarged 4x. No sharper version exists, so there are no scores: the first tile is the scan itself, each pixel shown as a block. XLSR keeps the dot shading on faces and hair; RTX is the cleanest but softer; Real-ESRGAN draws bold, clean lines but turns the shading into flat grey.

![Eyes](.github/readme/lowres-sharpen-eyes.png)
![Tears](.github/readme/lowres-sharpen-tears.png)
![Surprised face](.github/readme/lowres-sharpen-face.png)

#### Smooth motion (in-between frames)
Nine moving shots from *Big Buck Bunny* at 60 frames a second. Each method got frames 1 and 3 and had to make frame 2, which was then compared with the real frame 2. "Off" repeats a frame. "Blend" mixes the two frames, which is what mpv's smooth motion shows when a screen refresh falls between them. NVIDIA RTX frame generation works out how things move and draws the new position.

| Method | PSNR | SSIM | LPIPS | Best |
|---|---|---|---|---|
| Off (repeat a frame) | 22.09 | 0.867 | 0.094 | 0/9 |
| Blend (mpv smoothing) | 24.27 | 0.880 | 0.095 | 0/9 |
| NVIDIA RTX frame gen | **33.30** | **0.947** | **0.037** | **9/9** |

RTX frame generation won every shot. Blending leaves a double image; RTX puts things where they should be. On very fast, blurred motion it still smears (the rabbit's head below), but less than blending.

![Moving log](.github/readme/frame-gen-log.png)
![Fast head turn](.github/readme/frame-gen-rabbit.png)

#### RTX HDR (not in the player yet)
NVIDIA RTX Video HDR turns a normal picture into HDR10. The app already downloads it, but the player cannot show HDR yet, so this is a preview of what it does. Six frames (four anime, two from *Big Buck Bunny*), measured in nits, the unit screens use for brightness. Normal white on an HDR screen is about 203 nits.

| Peak setting | Brightest 0.1% | Average | Brighter than normal white | Brighter than 400 nits |
|---|---|---|---|---|
| 650 nits | 480-647 | 175 | 37% of the picture | 9% |
| 1000 nits | 639-997 | 207 | 39% of the picture | 19% |

It pushes the sky, clouds and other bright areas past normal white and leaves darker parts close to where they were. On bright anime frames that includes pale skin. In orange below: everything it made brighter than normal white.

![RTX HDR brightness](.github/readme/rtx-hdr-brightness.jpg)

The same shot as a real HDR picture (HDR10, tagged for browsers). On an HDR screen in a browser that understands the tag, the sky glows brighter than the page's white; elsewhere it looks washed out:

![RTX HDR sample](.github/readme/rtx-hdr-sample.png)

<sub>Sample crops from *You Are a Four-Leaf Clover* (Koushi), *Frieren: Beyond Journey's End* (Madhouse) and *Hotel Inhumans* season 2, shown only to compare the upscalers. Translation samples from *RE: united*, *Futari no Kyori no Hakari kata* (Korean edition) and *Wolf-chan wa Sumashitai* (Chinese edition) with their English editions, and *To Aru Myouto no Nichijou* in English with its Indonesian edition, as found on MangaDex, shown only to compare the translations. Desktop samples from *MAXED OUT!*, *From Far Away* and *Hotel Inhumans* season 2, shown only to compare the methods. All rights belong to their owners. *Big Buck Bunny* © Blender Foundation, [peach.blender.org](https://peach.blender.org), used under [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).</sub>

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
