[← Back to README](../README.md)

# Features

## Pure Rust GPU Renderer, Liquid Glass & Adaptive Layouts

- **Modern & Classic Looks**: Switch between translucent **Modern Liquid Glass** sheets/bars and crisp **Classic** Holo styling across Dark, Light, and System themes.
- **120Hz GPU-Tier Glass Quality (`Auto` / `Full` / `Lite` / `Fast`)**: `Auto` detects your GPU tier and selects full blur, 1/8-res Lite blur, or zero-pass specular glass with a runtime frame-budget guard and GPU-driven retained scroll cache for low-power 120Hz scrolling across Vulkan, Metal, D3D12, and Android GLES3 fallback.
- **Adaptive Form Factors**:
  - **iPad & Tablets**: Floating vertical Liquid Glass rail, two-pane Title Detail and Settings layouts, popover sheets, and live Split View / Stage Manager resizing.
  - **iPhone Duo Foldable**: Native foldable support with trailing vertical-bar glass rail, seamless cover-to-unfolded continuity, and automatic RTL two-page spreads.
  - **Desktop & Big-Screen Mode**: Two-column Modern Settings on desktop, plus `--big-screen` full controller/keyboard UI for Steam Deck, handhelds, and TVs.

## Manga Reader, Cover Persistence & Private Vault

- **Reading Modes**: Right-to-Left, Left-to-Right, Long Strip (Webtoon with seamless next-chapter scroll stitching), and Dual-Page spread layout (`>= 580dp` foldables/tablets/desktop).
- **Smooth Navigation & Zoom**: 120Hz ViewPager-style swipes, spline fling physics, focal-point pinch zoom, double-tap zoom, and quick HUD toggles.
- **Save Page & Selective Crop**: Export any full page or drag a custom crop box (online, cached, CBZ/ZIP, translated, or local) from **Reader controls** or `Ctrl+S` / `Cmd+S` on desktop straight into Photos/Pictures/Files.
- **Persistent Cover Cache**: Library covers are persisted reliably on storage so they survive cache purges and temporary Cloudflare blocks, and automatically prefetch in the background after backup restore.
- **Private Library Vault**: Long-press library covers to batch-move titles into Categories or Private Library, protected by **biometrics** (Face ID / Touch ID / Android BiometricPrompt) or password with local `Argon2id` + `XChaCha20-Poly1305` encryption, OS screenshot blocking, and automatic lock when backgrounded.

## Extensions, One-Click Deep Links & Offline Library

- **Android Sideload (`Full` / `Lite` — Hybrid APK + JS)**: Loads Mihon/Aniyomi extension APKs (`ExtensionHost.kt`, shared WebView cookies & System WebView User-Agent) alongside converted JS extensions.
- **iOS, Desktop & Google Play (`JS`)**: Runs standalone TeaVM JavaScript modules in-process via `holo-js-host` (Apple JavaScriptCore on iOS/macOS, QuickJS across Linux/Windows/Android) built with [holo-ext-convert-js](https://github.com/holo-collab/holo-ext-convert-js). Store builds ship with no preconfigured catalogs.
- **One-Click Website Deep Links (`holomanga://`)**: Click a link on any website to add a repository or install an extension across **all 5 platforms** (always gated by an in-app confirmation dialog):
  - Add repo: `holomanga://add-repo?url=<encoded-index-url>[&name=<encoded-name>]`
  - Add extension: `holomanga://add-extension?pkg=<package-id>[&repo=<encoded-index-url>][&name=<encoded-name>]`
  - Desktop builds forward links to an already-running instance via single-instance IPC (Unix socket on Linux, named pipe + protocol registration on Windows, App Sandbox-safe `kAEGetURL` Apple Event handler on macOS).
  - Android sideload builds (`Full` / `Lite`) also accept existing `tachiyomi://` and `aniyomi://` links (excluded from Google Play and App Store builds).
- **Offline Reading & Backups**: Reads local CBZ/ZIP archives and image folders (with macOS security-scoped bookmarks), deduplicates scanlation uploads (`DEDUP`), downloads chapters offline, and supports standard & private `.tachibk` backups with scheduled auto-backups.

## Native Anime Player (`holo-player`)

- **Zero-Copy Hardware Decoding**: Native `holo-player` powered by `wgpu` with VideoToolbox (iOS/macOS), NVDEC / VAAPI (Linux), D3D11VA (Windows), and FFmpeg MediaCodec (Android), plus `dav1d` AV1 software decode and stylized ASS / PGS / SRT / WebVTT subtitles.
- **Bed-Safe One-Hand Landscape Controls (Mobile)**: Enable under **More → Settings → Player → One-hand controls** (`Off` / `Right` / `Left`) for vertical bar+dot brightness, volume, and timeline sliders within thumb reach — press and hold any bar to expand for fine scrubbing, plus a bed-safe lock toggle.
- **Lossless Video Clipper**: Mark start and end points in the player HUD to export trimmed MP4 / MKV clips directly without re-encoding.
- **Streaming, Buffering & Upscaling**: Local MPEG-DASH / HLS / MP4 loopback relay with adaptive chunking, episode read-ahead, offline downloads, smooth motion interpolation, and GPU video upscalers (`Anime4K`, `Snapdragon GSR`, `AMD FSR`, `NVIDIA NIS`, `NVIDIA RTX` VSR, `Apple MetalFX`, `Apple AI`).

## Statistics & Opt-In Discovery / More Info

- **Statistics Dashboard**: View active reading and watching time, library totals, and per-device breakdown/filtering under **More → Statistics** (preserved in backups and sync).
- **Opt-In Third-Party Extras (all default off)**: Enable individually under **More → Settings → Browse**:
  - **Title metadata & related**: On-demand **Info** button opening the Editorial **More Info** sheet with circular multi-site rating rings (tap any ring to open its page), synopsis, Characters, Related, and Recommendations.
  - **Anime airing schedule**: Airing calendar tab in Browse.
  - **Discovery charts**: Trending and top Discovery charts in Browse.

## Related Guides

- [Sync, Backups, Transfer & Trackers](sync-and-transfer.md)
- [Translation & AI Upscaling](translation-and-upscaling.md)
- [Interface Languages](languages.md)
- [Building from Source](building.md)
