[← Back to README](../README.md)

# Sync, Wi-Fi Transfer & Trackers

## Local Wi-Fi Transfer

Local Wi-Fi transfer is separate from DIY cloud sync and lets you move your library directly over a local network between phones, handhelds (`--big-screen`), and desktops:

- **Actions**:
  - **Import (show QR and code)**: Starts an ephemeral one-time receiver displaying a pairing QR code and `IP:PORT-PIN` pairing code.
  - **Export with QR**: Scans the receiver's QR code with the camera to push a snapshot directly.
  - **Export with Code**: Connects manually using the receiver's `IP:PORT-PIN` pairing code (useful on desktops or devices without a camera).
- **What Migrates**: Library entries, reading/watching progress, history, categories, trackers, extension repos, and optional Private Vault / DIY Sync settings.
- **Security (`HLN2`)**:
  - **Mutual Authentication & Encryption**: Uses `HLN2` SPAKE2 mutual PAKE authentication over the one-time 6-digit PIN to derive directional confirmation keys and encrypts the gzip-compressed snapshot with `XChaCha20-Poly1305` (`AAD_LAN_V2`). This protects against passive sniffing, offline PIN brute-force attacks, and active fake-receiver/sender MitM even on shared/public Wi-Fi.
  - **Resource & DoS Protections**: Enforces per-IP and global connection/failure rate limits, strict handshake and transfer deadlines, streaming chunk reads verified after key confirmation (no unauthenticated pre-allocation), and a capped gzip decompression limit.
  - **Ephemeral Listener Lifecycle**: The receiver TCP listener stops immediately on Cancel, transfer completion, or 180-second expiry, and mobile builds automatically close active listening modals when sent to the background.

## DIY Cloud Sync (`holo-sync-client`)

- End-to-end encrypted multi-device library sync against your own sync server (Cloudflare Workers, Termux, OpenWrt router, Tailscale, or Cloudflare Tunnel).

## Library Trackers

- Sync reading and watching progress with **AniList**, **MyAnimeList**, **Kitsu**, **MangaUpdates**, **Shikimori**, **Bangumi**, **Hikka**, **MangaBaka**, and **Comick**.

## Related Guides

- [Features](features.md)
- [Translation & AI Upscaling](translation-and-upscaling.md)
- [Building from Source](building.md)
