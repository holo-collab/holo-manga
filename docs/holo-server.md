[← Back to README](../README.md)

# Holo Server (`holo-server`)

`holo-server` is an optional, lightweight, headless self-hosted server for **Holo Manga** (Linux, macOS, Windows, Raspberry Pi, NAS, or Docker).

It combines four jobs in a single native Rust binary with zero GPU/GUI dependencies:

1. **Built-in `holo-sync` v1 E2EE Server (`/v1/health`, `/v1/sync`)**: Syncs your library, reading/watching progress, history, categories, extension repos, and tracker links across iOS, Android, macOS, Windows, and Linux — or pairs with an external `holo-sync` server (such as Cloudflare Workers).
2. **`.tachibk` Backup & Restore**: Upload/restore a Mihon, Aniyomi, or Holo Manga `.tachibk` backup from the web UI or CLI, download live `.tachibk` exports, and keep automatic scheduled snapshots.
3. **24/7 Library Updater & Auto-Downloader (Manga + Anime) with Storage Cap**: Periodically checks your library for new chapters and episodes, downloads new unread releases automatically, cleans up read/watched downloads once finished on your devices, and enforces a configurable download storage cap (evicting read downloads first, then oldest downloads).
4. **Direct LAN Cache Peer (`UDP 48220` + `TCP 48221`)**: Shares cached covers, reader pages, downloaded manga chapters, and downloaded anime episodes (with full `HTTP 206` Range streaming) directly over your local Wi-Fi or Tailscale network. Media traffic **never** routes through Cloudflare or public sync servers.

> **Private Vault privacy:** Private Vault titles are **excluded by default** from sync, updates, auto-downloads, `.tachibk` backups, and LAN cache serving. You can optionally opt in via **Include Private Vault** in the server settings.

---

## Quick Start

### Run from Source
```sh
cargo run --release --bin holo-server -- --data ~/.local/share/holo-server
```

### Run with Docker Compose
```sh
cd crates/server
docker compose up -d --build
```

Open the minimal Web Dashboard on your local network:
- **Web Dashboard**: `http://<server-lan-ip>:48222/`
- **Built-in `holo-sync` URL**: `http://<server-lan-ip>:48222` (enter this in **Holo Manga → More → Settings → Data and storage → DIY cloud sync**)
- **Direct LAN Cache Peer**: automatically discovered over Wi-Fi (`UDP 48220` / `TCP 48221`) using the **exact same Sync Passphrase** (or standalone LAN key).

---

## CLI Subcommands

```sh
# Run daemon (Web Dashboard + Embedded holo-sync + Scheduler + LAN Cache)
holo-server --data /path/to/data --bind 0.0.0.0:48222 [--sync-bind 0.0.0.0:8787]

# One-shot .tachibk backup export
holo-server backup --data /path/to/data --out my-library.tachibk

# One-shot .tachibk restore (auto-installs missing JS extensions & prefetches covers)
holo-server restore --data /path/to/data my-library.tachibk

# One-shot update + auto-download + storage cap pass
holo-server update --data /path/to/data
```

## Environment Variables

| Variable | Default | Purpose |
| --- | --- | --- |
| `HOLO_SERVER_DATA` | OS data dir | Data directory (`manga.db`, `sync_vaults.db`, `downloads/`, `backups/`, `server-config.json`) |
| `HOLO_SERVER_BIND` | `0.0.0.0:48222` | Bind address for Web Dashboard + embedded `holo-sync` v1 |
| `HOLO_SERVER_SYNC_BIND` | *(off)* | Optional second bind address dedicated strictly to `holo-sync` v1 (e.g. `0.0.0.0:8787`) |
| `HOLO_SERVER_ADMIN_KEY` | *(LAN-only)* | Admin key (`X-Holo-Admin`) protecting `/api/*` and the Web Dashboard |
| `HOLO_SERVER_SYNC_ACCESS_KEY` | *(open)* | Access key (`X-Holo-Access`) protecting the embedded `holo-sync` v1 endpoints |

## Security Notes
- When no `HOLO_SERVER_ADMIN_KEY` is set, `/api/*` endpoints strictly accept requests **only from private LAN / Tailscale IPs** and automatically reject public or Cloudflare-Tunnel-proxied callers (`CF-Connecting-IP` / public `X-Forwarded-For`).
- `/v1/health` and `/v1/sync` always use `holo-sync`'s zero-knowledge E2EE authentication (`X-Holo-Vault` + `Authorization: Bearer` + optional `X-Holo-Access` + rate limiting).
- LAN cache reuse (`TCP 48221`) enforces `is_private_lan_ip` on both ends so covers, chapters, and video streams never traverse public internet sync proxies.
