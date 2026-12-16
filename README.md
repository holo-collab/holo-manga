# Holo Manga (`holo-manga`)

Cross-platform manga reader and anime player for **Android**, **iOS**, **Linux**, **Windows**, and **macOS**, powered by a shared Rust core and GPU-accelerated UI (`OpenGL ES 3.0` on Android, `WGPU`/`Metal` on Desktop and iOS).

## At a Glance

- **GPU UI & Big-Screen Mode**: Modern translucent glass and Classic Holo themes, plus controller/keyboard `--big-screen` mode for handhelds and TVs.
- **Reader & Private Vault**: RTL, LTR, Webtoon, and Dual-Page reading modes, 120Hz zoom/fling physics, **Save page image**, and biometric-locked Private Vault.
- **Extensions & Offline Library**: Mihon/Aniyomi APK support on Android, in-process JS extensions (`JavaScriptCore` / `QuickJS`) on iOS and Desktop, CBZ/ZIP archives, and `.tachibk` backups.
- **Wi-Fi Transfer, DIY Cloud Sync & Trackers**: SPAKE2 + `XChaCha20-Poly1305` QR/code local Wi-Fi transfer (`HLN2`), encrypted DIY cloud sync, and 9 library trackers.
- **Translation, Upscaling & Anime Player**: On-device OCR and translation into 14 languages, `Real-ESRGAN`/`XLSR` + GPU video upscaling, `rav1d` AV1 playback, and offline downloads.

## Documentation

| Guide | Covers |
| --- | --- |
| [Features](docs/features.md) | Themes, `--big-screen` handheld mode, reader controls, extensions, Private Vault, and anime player |
| [Sync, Wi-Fi Transfer & Trackers](docs/sync-and-transfer.md) | Encrypted local Wi-Fi QR/code transfer (`HLN2`), DIY cloud sync, and supported trackers |
| [Translation & AI Upscaling](docs/translation-and-upscaling.md) | `holo-translate` pipeline, model comparison samples, NPU/GPU upscalers, and motion interpolation |
| [Interface Languages](docs/languages.md) | App UI languages, community contributions, and `tools/translations.py` workflow |
| [Building from Source](docs/building.md) | Desktop, Android (`full`/`lite`), and iOS build commands plus license generation |
| [Translation Guide](translations/README.md) | Translating bundled UI catalogs in `translations/*.json` |

## Quick Start

```sh
cargo test -p manga-core
cargo build -p holo-desktop --release
```

See [Building from Source](docs/building.md) for Desktop, Android, and iOS targets.
