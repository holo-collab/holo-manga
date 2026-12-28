# Holo Manga (`holo-manga`)

Cross-platform manga reader and anime player for **Android**, **iOS / iPadOS**, **Linux**, **Windows**, and **macOS**, powered by a shared Rust core and pure GPU-accelerated UI (`wgpu` Vulkan / Metal / D3D12, with native OpenGL ES 3.0 fallback on older Android GPUs).

## At a Glance

- **120Hz GPU UI & Adaptive Layouts**: Translucent **Modern Liquid Glass** (Auto / Full / Lite / Fast GPU-tier quality) and crisp **Classic** themes in Light/Dark/System modes, adaptive layouts for phones, **iPad & tablets**, **iPhone Duo** foldables, desktops, and controller/keyboard `--big-screen` handheld/TV mode.
- **Reader, Persistent Covers & Private Vault**: RTL, LTR, Webtoon (seamless next-chapter stitching), and Dual-Page reading modes, 120Hz low-power scroll & zoom physics, **Save Page & Selective Crop**, persistent cover caching (surviving cache purges & Cloudflare blocks, with active post-restore prefetch), and biometric/password-locked **Private Library Vault** (`Argon2id` + `XChaCha20-Poly1305`).
- **Extensions, One-Click Deep Links & Offline Library**: Hybrid Mihon/Aniyomi APKs + JS extensions on Android sideload builds, in-process JS extensions (`JavaScriptCore` / `QuickJS` via [holo-ext-convert-js](https://github.com/holo-collab/holo-ext-convert-js)) on iOS, Desktop, and Google Play builds, one-click `holomanga://` repo/extension deep links across all 5 platforms (`tachiyomi://` & `aniyomi://` on Android sideload), local CBZ/ZIP archives, and `.tachibk` backups.
- **Backups, Nearby Transfer, DIY Cloud Sync & 12 Trackers**: Scheduled auto-backups, AirDrop-style Nearby Transfer (BLE + `HLN2` SPAKE2 Wi-Fi), Local Wi-Fi QR/code transfer, offline animated multi-QR fountain transfer, zero-knowledge E2EE **DIY Cloud Sync** ([holo-sync](https://github.com/holo-collab/holo-sync)), **Statistics** dashboard, **12 library trackers** (9 online + Komga/Kavita/Suwayomi), and opt-in Discovery charts, Airing schedule, and Editorial More Info sheets.
- **Native Video Player, Translation & AI Upscaling**: Native `holo-player` with zero-copy hardware decode (VideoToolbox / NVDEC / VAAPI / D3D11 / MediaCodec), AV1 via `dav1d`, bed-safe one-hand landscape controls, lossless MP4/MKV clipper, on-device OCR & manga translation into 14 languages, `Real-ESRGAN`/`XLSR` + GPU video upscaling, and **7 bundled UI languages**.

## Documentation

| Guide | Covers |
| --- | --- |
| [Features](docs/features.md) | Themes, Liquid Glass, adaptive layouts, reader, one-click deep links, Private Vault, Statistics, opt-in Discovery, and `holo-player` |
| [Sync & cache, Backups, Transfer & Trackers](docs/sync-and-transfer.md) | `.tachibk` backups, Nearby/Wi-Fi/Offline-QR transfer, unified **Sync & cache** hub with Setup QR & `/v1/verify`, and 12 supported trackers |
| [Holo Server (Desktop & Headless)](docs/holo-server.md) | One-click **Host Holo Server on this PC** (zero-admin autostart, `--server-only`), standalone/Docker server, E2EE Disk/S3/R2 & HLS segment cache |
| [Translation & AI Upscaling](docs/translation-and-upscaling.md) | `holo-translate` pipeline, model comparison samples, NPU/GPU upscalers, and motion interpolation |
| [Interface Languages](docs/languages.md) | 7 bundled UI languages, community contributions, and `tools/translations.py` workflow |
| [Building from Source](docs/building.md) | Desktop, Android (`full` / `lite` / `play`), iOS & Mac App Store builds, Windows NSIS installer, and license generation |
| [Translation Guide](translations/README.md) | Translating bundled UI catalogs in `translations/*.json` |

## Quick Start

```sh
cargo test -p manga-core
cargo build -p holo-desktop --release
```

See [Building from Source](docs/building.md) for Desktop, Android, and iOS targets, or visit the [Holo Manga Guide](https://holocollab.app/guide.html).
