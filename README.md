# Holo Manga (`holo-manga`)

Cross-platform manga reader and anime player for **Android**, **iOS**, **Linux**, **Windows**, and **macOS**, powered by a shared Rust core, GPU-accelerated UI (`OpenGL ES 3.0` on Android, `WGPU`/`Metal` on Desktop and iOS), Mihon/Aniyomi extension compatibility, local Wi-Fi QR migration, encrypted DIY cloud sync, manga translation into 14 languages, and on-device AI upscaling.

## Features

- **Pure Rust GPU Renderer & Themes**:
  - **Modern & Classic Looks**: Supports both translucent glass **Modern** sheets/bars and crisp **Classic** Holo styling across Light and Dark themes.
  - **Big-Screen Handheld / Console Mode**: Full controller and keyboard UI for Steam Deck, handhelds, and TV setups (`--big-screen`), with a compact two-column Manga & Anime extension browse list.
- **Manga Reader & Page Tools**:
  - **Reading Modes**: Right-to-Left, Left-to-Right, Long Strip (Webtoon with seamless next-chapter scroll stitching), and Dual-Page spread layout (`>= 580dp` foldables/tablets/desktop).
  - **Smooth Navigation & Zoom**: 120Hz ViewPager-style swipes, spline fling physics, focal-point pinch zoom, double-tap zoom, and quick HUD toggles.
  - **Save Page Image**: Export any page (online, cached, CBZ/ZIP, translated, or local) directly from **Reader controls** (`Save page image`) or `Ctrl+S` / `Cmd+S` on desktop into Photos/Pictures/Files.
  - **Private Vault**: Biometric/password lock (`Face ID`, Android BiometricPrompt, OS screenshot blocking) for hiding selected titles and private backups.
- **Extensions & Offline Library**:
  - **Android (`Mihon` / `Aniyomi` APKs)**: Loads installed and private extension APKs (`ExtensionHost.kt`) with shared WebView cookie storage and device System WebView User-Agent.
  - **Desktop & iOS (`JS` / `WASM`)**: Runs converted extension modules in-process via `holo-ext-wasm` (JavaScriptCore on iOS/macOS, QuickJS across desktop).
  - **Offline Reading & Backups**: Reads local CBZ/ZIP archives and image folders, deduplicates scanlation uploads (`DEDUP`), downloads chapters offline, and exports/imports `.tachibk` backups.
- **Sync, LAN Transfer & Trackers**:
  - **Local Wi-Fi QR Pairing**: One-step encrypted library transfer (`XChaCha20-Poly1305` + gzip) over local Wi-Fi from phone to handheld, desktop, or another phone via camera QR scan or manual `IP:PORT-PIN` pairing code — migrating library entries, progress, history, categories, trackers, extension repos, and optional Private Vault / DIY Sync settings.
  - **DIY Cloud Sync (`holo-sync-client`)**: End-to-end encrypted multi-device sync against your own server (Cloudflare Workers, Termux, OpenWrt router, Tailscale, or Cloudflare Tunnel).
  - **Library Trackers**: Sync reading and watching progress with AniList, MyAnimeList, Shikimori, Bangumi, Hikka, MangaBaka, and Comick.
- **On-Device AI Upscaling**:
  - **Manga Super-Resolution**: Quantized `Real-ESRGAN-General-x4v3` and `XLSR` via LiteRT GPU/XNNPACK (plus optional Snapdragon QNN NPU runtime download on Android via `NpuRuntime.kt`), pre-sharpening options for downloaded chapters, and NVIDIA RTX VSR / Apple MetalFX support where available.
- **Manga Translation (`holo-translate`)**:
  - Detects speech balloons, runs on-device OCR across Japanese, Korean, Chinese, and Latin scripts, and typesets translations back into 14 languages while keeping originals switchable via **TL ON / OFF**.
  - Sends text per chapter to OpenAI-compatible servers, Anthropic, or Gemini with your own key (with optional **Send text pictures** mode and reasoning-budget control), plus per-run logs under **More → Translations**.
- **Anime Player (`holo-rtx-player` & Android Media3 / iOS AVPlayer + libmpv)**:
  - Hardware playback with GPU-drawn HUD, server & quality picker, stylized SSA/ASS/SRT subtitles, double-tap/skip controls, brightness & volume gestures, stream relay (`StreamProxy.kt`), episode read-ahead (`ReadAhead.kt`), offline HLS/MP4 episode downloads (`EpisodeDownloader.kt`), `av1` software fallback via `rav1d`, smooth motion interpolation, and GPU video upscalers (`Anime4K`, Snapdragon GSR, AMD FSR, NVIDIA NIS, RTX VSR, MetalFX).

## Interface languages

Desktop, Android and iOS offer language selection during setup and at **More → Settings → Appearance → App language**.
The app follows the device by default. English and an initial Indonesian translation are bundled.
Some screens and native dialogs still use English. This setting leaves manga translation and source filters unchanged.

Contribute through [holo-translations](https://github.com/holo-collab/holo-translations).
Maintainers can sync reviewed catalogs from the app checkout.

```sh
git clone https://github.com/holo-collab/holo-translations.git ../holo-translations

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
Cargo discovers language files at build time. Builds need neither Python nor a network connection to read the bundled translations.

For new UI messages use `st.tr("English text")` before measuring or drawing the label.
The exporter recognizes literal calls and selected groups of enum labels. Check the generated diff when adding indirect labels. Keep action identifiers, user content and extension data out of the catalog.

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
The desktop app can enlarge manga pages with XLSR or Real-ESRGAN, sharpen video with Anime4K, AMD FSR, NVIDIA NIS, NVIDIA RTX VSR (on NVIDIA cards that support it) or Apple MetalFX (on a Mac), and build in-between frames with NVIDIA RTX frame generation where it is available.

<sub>Translation samples from *RE: united*, *Futari no Kyori no Hakari kata* (Korean edition) and *Wolf-chan wa Sumashitai* (Chinese edition) with their English editions, and *To Aru Myouto no Nichijou* in English with its Indonesian edition, as found on MangaDex, shown only to compare the translations. All rights belong to their owners.</sub>

## Building

### Prerequisites
- Rust toolchain (`edition = 2024`)
- Desktop: native C/C++ toolchain (`cargo-xwin` when cross-compiling Windows)
- Android: `cargo-ndk`, Android SDK & NDK `28.2.13676358`, JDK 17+, `aarch64-linux-android` (and `armv7-linux-androideabi` for 32-bit lite builds)
- iOS: macOS with Xcode command line tools and `aarch64-apple-ios` / `aarch64-apple-ios-sim` targets

### Desktop (Linux / Windows / macOS)
```sh
cargo test -p manga-core
cargo build -p holo-desktop --release
# Or produce a self-contained platform bundle under dist/:
bash tools/bundle-desktop.sh linux    # linux | windows | macos
```

### Android (`full` / `lite`)
```sh
# Full (arm64-v8a):
cargo ndk -t arm64-v8a -P 26 -o android/app/src/main/jniLibs build --release -p manga-app
bash ./android/gradlew -p android assembleFullRelease

# Lite (arm64-v8a + armeabi-v7a):
cargo ndk -t arm64-v8a -P 24 -o android/app/src/lite/jniLibs build --release -p manga-app --features lite
cargo ndk -t armeabi-v7a -P 24 -o android/app/src/lite/jniLibs build --release -p manga-app --features lite
bash ./android/gradlew -p android assembleLiteArm64Release assembleLiteArmv7Release
```

APKs are written under `android/app/build/outputs/apk/<flavor>/release/`.

### iOS (Simulator / Physical Device)
```sh
# Simulator -> target/ios/sim/HoloManga.app
bash tools/bundle-ios.sh sim

# Physical iPhone -> target/ios/device/HoloManga.app (links only; sign before installing)
HOLO_MPV_DIR="$HOME/holo-mpv/x" IOS_FONTS="$HOME/ios-holo-fonts" bash tools/bundle-ios.sh device
```

### Open-source licenses page
The in-app licenses page (Settings → About → Open-source licenses) is `android/app/src/main/assets/licenses.html`. Regenerate it after changing Rust or Android dependencies:
```sh
python3 tools/gen-licenses.py
```
It lists every Rust crate linked into the app, every Android/iOS library bundled, code adapted from Mihon and Aniyomi, and the bundled models, with their license texts.
