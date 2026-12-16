[← Back to README](../README.md)

# Features

## Pure Rust GPU Renderer & Themes

- **Modern & Classic Looks**: Supports both translucent glass **Modern** sheets/bars and crisp **Classic** Holo styling across Light and Dark themes.
- **Big-Screen Handheld / Console Mode**: Full controller and keyboard UI for Steam Deck, handhelds, and TV setups (`--big-screen`), with a compact two-column Manga & Anime extension browse list.

## Manga Reader & Page Tools

- **Reading Modes**: Right-to-Left, Left-to-Right, Long Strip (Webtoon with seamless next-chapter scroll stitching), and Dual-Page spread layout (`>= 580dp` foldables/tablets/desktop).
- **Smooth Navigation & Zoom**: 120Hz ViewPager-style swipes, spline fling physics, focal-point pinch zoom, double-tap zoom, and quick HUD toggles.
- **Save Page Image**: Export any page (online, cached, CBZ/ZIP, translated, or local) directly from **Reader controls** (`Save page image`) or `Ctrl+S` / `Cmd+S` on desktop into Photos/Pictures/Files.
- **Private Vault**: Biometric/password lock (`Face ID`, Android BiometricPrompt, OS screenshot blocking) for hiding selected titles and private backups.

## Extensions & Offline Library

- **Android (`Mihon` / `Aniyomi` APKs)**: Loads installed and private extension APKs (`ExtensionHost.kt`) with shared WebView cookie storage and device System WebView User-Agent.
- **Desktop & iOS (`JS`)**: Runs converted extension modules in-process via `holo-ext-wasm` (JavaScriptCore on iOS/macOS, QuickJS across desktop).
- **Offline Reading & Backups**: Reads local CBZ/ZIP archives and image folders, deduplicates scanlation uploads (`DEDUP`), downloads chapters offline, and exports/imports `.tachibk` backups.

## Anime Player (`holo-rtx-player` & Android Media3 / iOS AVPlayer + libmpv)

- **Hardware Playback & HUD**: GPU-drawn HUD, server & quality picker, stylized SSA/ASS/SRT subtitles, double-tap/skip controls, and brightness & volume gestures.
- **Streaming, Buffering & Downloads**: Local stream relay (`StreamProxy.kt`), episode read-ahead (`ReadAhead.kt`), offline HLS/MP4 episode downloads (`EpisodeDownloader.kt`), `av1` software fallback via `rav1d`, smooth motion interpolation, and GPU video upscalers (`Anime4K`, Snapdragon GSR, AMD FSR, NVIDIA NIS, RTX VSR, MetalFX).

## Related Guides

- [Sync, Wi-Fi Transfer & Trackers](sync-and-transfer.md)
- [Translation & AI Upscaling](translation-and-upscaling.md)
- [Interface Languages](languages.md)
- [Building from Source](building.md)
