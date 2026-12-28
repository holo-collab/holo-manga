[← Back to README](../README.md) · [Backup, Transfer & Sync Guide](sync-and-transfer.md)

# Holo Server (`holo-server` & Built-in Desktop Host)

**Holo Server** is an optional, self-hosted companion server for **Holo Manga** — available both as a **one-click feature built right into Holo Desktop** (Linux, macOS, Windows direct builds) and as a **standalone headless binary / Docker container** for NAS, Raspberry Pi, or home servers.

## What Does Holo Server Add Beyond `holo-sync`?

While standalone [`holo-sync`](https://github.com/holo-collab/holo-sync) focuses purely on lightweight E2EE sync (+ optional Disk/S3 media cache), **Holo Server** adds:

1. **Built-in `holo-sync` v1 E2EE Server (`/v1/health`, `/v1/verify`, `/v1/sync`, `/v1/cache/*`)**: Syncs your library, progress, history, categories, repos, and tracker links across iOS, Android, macOS, Windows, and Linux — or pairs with an external `holo-sync` server (e.g. Cloudflare Workers).
2. **Zero-Upload E2EE Media Cache (`HCC2` `AES-256-GCM`)**: Choose **`None (Sync only)`**, **`Local Disk E2EE`** (default `5 GB` manga/covers LRU pool), or **`S3 / Cloudflare R2 E2EE`**. Phones never upload images — the server fetches upstream, encrypts in RAM, stores ciphertext, and returns it in 1 roundtrip.
3. **Opt-in Anime HLS Segment Cache & Remote Episode Streaming**: Separate `20 GB` default LRU pool for HLS video segments (never evicts manga covers/pages), plus authenticated `/v1/episodes/stream` (`HTTP 206` Range) for pre-downloaded episodes over LAN or Tailscale.
4. **24/7 Library Updater & Auto-Downloader with Storage Cap**: Periodically checks your library for new manga chapters and anime episodes, downloads unread releases automatically, cleans up read/watched downloads, and enforces a configurable storage cap.
5. **`.tachibk` Backup & Restore + Direct LAN Cache Peer**: Scheduled rolling `.tachibk` snapshots, Web UI upload/export, and direct Wi-Fi / Tailscale peer sharing (`UDP 48220` + `TCP 48221`).
6. **LAN Web Dashboard with Setup Checklist & Inline QR**: Visual checklist for passphrase, vault, cache test (`POST /api/cache/test`), and remote sync port, plus an inline SVG **Setup QR** (`holosync://setup?...`, never contains your Sync Passphrase).

> **Private Vault privacy:** Private Vault titles are **excluded by default** from sync, updates, auto-downloads, `.tachibk` backups, remote episode streaming, and LAN cache serving unless you explicitly enable **Include Private Vault**.

---

## Option 1: One-Click Hosting in Holo Desktop (Easiest)

Direct desktop builds of **Holo Manga** (Linux, macOS DMG, Windows portable/setup — excluded from sandboxed Mac App Store builds) embed `holo-server` directly with **no separate install** and **zero admin/root privileges**.

1. Open **Holo Manga Desktop → More → Settings → Data and storage → Sync & cache**.
2. Scroll to **Host Holo Server on this PC** and toggle **Run Holo Server on this PC** ON.
   - Starts `holo-desktop --server-only` (zero window/GPU, **0.0% idle CPU**, ~18–38 MB RAM).
   - Automatically reuses your Desktop Sync Passphrase and auto-connects the desktop app itself.
3. *(Optional)* Toggle **Keep running in background & start at login**:
   - **Windows:** User-level `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (`HoloMangaServer`) — no UAC prompt.
   - **macOS:** User LaunchAgent (`~/Library/LaunchAgents/dev.holomanga.server.plist`) — no `sudo`.
   - **Linux:** User service (`~/.config/systemd/user/holo-manga-server.service`, with `~/.config/autostart/` fallback) — no `sudo`.
   - When OFF, closing the Holo Manga window stops the local server automatically.
4. Pick **Server media cache** (`Off`, `Local Disk · 5 / 20 / 50 GB`, or `S3 / Cloudflare R2` via Web Dashboard) and optionally enable **Cache anime HLS video segments (20 GB)**.
5. Click **Show QR** next to **Pair phone with Setup QR**, then on your phone open **More → Settings → Data and storage → Sync & cache → Scan setup QR**. Enter the **exact same Sync Passphrase** on your phone and tap **Verify setup**.
6. Click **Open Web Dashboard** anytime to configure S3/R2 credentials, scheduler intervals, `.tachibk` backups, or a remote sync-only port.

> **One-time firewall note:** Binding port `48222` needs no admin privileges, but on first LAN listen Windows/macOS will show their standard one-time "Allow incoming connections on Private networks" prompt. On Linux with an active firewall (such as `ufw`), allow TCP `48222` on your local network (e.g. `sudo ufw allow from 192.168.1.0/24 to any port 48222 proto tcp`).

---

## Option 2: Standalone Headless Binary (Linux, macOS, Windows, Pi)

Download `holo-server-*` from the [latest GitHub Release](https://github.com/holo-collab/holo-manga/releases) or build from source:

```sh
cargo run --release --bin holo-server -- --data ~/.local/share/holo-server
```

### Run with Docker Compose
```sh
cd crates/server
docker compose up -d --build
```

Open the Web Dashboard on your local network:
- **Web Dashboard**: `http://<server-lan-ip>:48222/` (includes Setup Checklist, **Test Cache**, and inline **Setup QR**)
- **Built-in `holo-sync` URL**: `http://<server-lan-ip>:48222` (or your separate sync-only port `:8787` when configured)
- **Direct LAN Cache Peer**: automatically discovered over Wi-Fi (`UDP 48220` / `TCP 48221`) using your Sync Passphrase (or standalone LAN key).

---

## E2EE Media Cache & HLS Video Rules

| Backend | Manga / Covers Pool | Anime HLS Video Pool | Remote Access Note |
| --- | --- | --- | --- |
| `none` | Off (sync only) | Off | Sync & `.tachibk` only |
| `disk` (Local Disk E2EE) | Default `5 GB` (`media/`) | Opt-in, default `20 GB` (`hls/`) | Allowed on **LAN & Tailscale**. **Auto-bypassed** if reached via a public Cloudflare Tunnel to comply with Cloudflare CDN terms. |
| `s3` (S3 / Cloudflare R2) | Bucket prefix (encrypted `HCC2`) | Opt-in `hls/` prefix | Direct R2 serving is CDN-compliant (`$0` egress). Set a **3–7 day lifecycle rule** on the `hls/` prefix to cap storage. |

When your server reports `cache.enabled = false` or setup is unverified, **Use encrypted server cache** stays dimmed/locked OFF in Holo Manga, and switching to a cacheless server auto-disables it with a toast.

---

## CLI Subcommands

```sh
# Standalone headless daemon (Web Dashboard + Embedded holo-sync + Scheduler + LAN Cache)
holo-server --data /path/to/data --bind 0.0.0.0:48222 [--sync-bind 0.0.0.0:8787]

# Embedded desktop binary in headless server-only mode (0.0% idle CPU)
holo-desktop --server-only [--data /path/to/data] [--bind 0.0.0.0:48222] [--sync-bind 0.0.0.0:8787]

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
| `HOLO_SERVER_DATA` | OS data dir | Data directory (`manga.db`, `sync_vaults.db`, `downloads/`, `e2ee_cache/`, `backups/`, `config.json`) |
| `HOLO_SERVER_BIND` | `0.0.0.0:48222` | Bind address for Web Dashboard + embedded `holo-sync` v1 |
| `HOLO_SERVER_SYNC_BIND` | *(off)* | Optional sync-only listener (e.g. `0.0.0.0:8787`) — exposes **only** `/v1/*` so the Web Dashboard stays strictly LAN-only |
| `HOLO_SERVER_ADMIN_KEY` | *(LAN-only)* | Admin key (`X-Holo-Admin`) protecting `/api/*` and the Web Dashboard |
| `HOLO_SERVER_SYNC_ACCESS_KEY` | *(open)* | Access key (`X-Holo-Access`) protecting the embedded `holo-sync` v1 endpoints |

## Key Endpoints

- **Sync-only port (`--sync-bind`, e.g. `:8787`) & primary port (`:48222`)**: `GET /v1/health`, `GET /v1/verify`, `GET`/`POST /v1/sync`, `POST /v1/cache/<key>/fetch`, `GET /v1/cache/<key>`, `GET`/`HEAD /v1/episodes/stream`
- **Dashboard & Management (`:48222` only, LAN/Admin-gated)**: `GET /`, `GET /api/status` (includes `setup_checklist`, `setup_uri`, `setup_qr_svg`), `POST /api/config`, `POST /api/cache/test`, `POST /api/action/update`, `POST /api/action/sync`, `POST /api/action/backup`, `POST /api/action/shutdown` (**localhost-only**)

## Security & Power Notes
- **Idle Efficiency:** Uses `Condvar` scheduler sleep and blocking TCP `accept()` with loopback wakeup — **0.0% idle CPU** (~18–38 MB RAM) across Linux, macOS, and Windows.
- **Dashboard Isolation:** When exposing sync externally (Tailscale or Cloudflare Tunnel), point your **Remote Sync URL** only at the sync-only port (`HOLO_SERVER_SYNC_BIND=0.0.0.0:8787`). `/` on the sync-only port returns health JSON, never the Web Dashboard.
- **LAN-Only Fallback:** When no `HOLO_SERVER_ADMIN_KEY` is set, `/api/*` strictly allows only private LAN / Tailscale source IPs and rejects public or proxied callers (`CF-Connecting-IP` / public `X-Forwarded-For`).
- **Localhost-Only Shutdown:** `POST /api/action/shutdown` strictly rejects non-loopback IPs with `403`.
- **LAN Cache Protection:** Peer reuse (`TCP 48221`) enforces `is_private_lan_ip` on both ends so media never traverses public sync proxies.
