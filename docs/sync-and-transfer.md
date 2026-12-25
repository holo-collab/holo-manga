[← Back to README](../README.md)

# Backup, Restore, Transfer & Sync Guide

Every backup, restore, device-to-device transfer, and cloud sync option in Holo Manga lives under **More → Settings → Data and storage**.

## Video Walkthrough: Side-by-Side Real-Device Demo (Nearby & Wi-Fi Transfer)

Recorded live side-by-side on **Sharp SH-04H (Sender)** and **Sony Xperia XZ2 Compact (Receiver)** transferring 396 titles and 8,131 history entries over encrypted local Wi-Fi — covering both **Part 1: AirDrop-Style Nearby Transfer** (`0:00–0:31`) and **Part 2: Local Wi-Fi QR & Pairing Code (`HLN2`)** (`0:33–0:50`):

[![Watch Side-by-Side Backup & Restore Video Demo](../.github/readme/sync/video-demo-poster.png)](https://holocollab.app/guide.html#video-demo)

> [Watch inline on holocollab.app/guide.html#video-demo](https://holocollab.app/guide.html#video-demo) · [Direct MP4 (`1.5 MB`)](https://holocollab.app/backup-transfer-demo.mp4)

## Which Method Should I Use?

| Mechanism | Best For | Network Needed | Encryption | Includes Private Vault? |
| --- | --- | --- | --- | --- |
| **[1. Manual, Private & Auto Backups (`.tachibk`)](#1-manual-private--automatic-backups-tachibk)** | Local archive, Mihon/Aniyomi migration, scheduled snapshots | None | Standard or private-marked vault | Separate **Create private backup** |
| **[2. DIY Cloud Sync (`holo-sync`)](#2-diy-cloud-sync-holo-sync)** | Continuous multi-device sync & cloud restore | LAN / Tailscale / Internet | Zero-knowledge E2EE (`Argon2id` + `XChaCha20-Poly1305`) | Optional toggle |
| **[3. AirDrop-Style Nearby Transfer](#3-airdrop-style-nearby-transfer-ble--wi-fi)** | Fastest phone ↔ phone / phone ↔ PC migration | Local Wi-Fi or Bluetooth LE | SPAKE2 + 6-digit SAS + `XChaCha20-Poly1305` (`HLN2`) | Optional toggle (+ Sync settings) |
| **[4. Local Wi-Fi QR & Pairing Code](#4-local-wi-fi-qr--pairing-code-transfer-hln2)** | Direct LAN migration with QR scan or manual code | Same Wi-Fi / LAN | SPAKE2 PAKE + `XChaCha20-Poly1305` (`HLN2`) | Optional toggle (+ Sync settings) |
| **[5. Offline Animated Multi-QR Fountain](#5-offline-animated-multi-qr-fountain-transfer)** | Air-gapped camera-to-screen transfer | **None** (zero Wi-Fi / BT) | Local screen-to-camera | Standard library |

> **What migrates & restores automatically:** Library entries (Manga & Anime), reading/watching progress, history, categories, tracker links, statistics, and extension repository URLs. When moving between Android APKs and iOS/Desktop/Play JS extensions, Holo Manga maps sources automatically, shows live extension install progress, and actively prefetches covers onto persistent storage.

---

## 1. Manual, Private & Automatic Backups (`.tachibk`)

![Manual, private, and automatic backup screens](../.github/readme/sync/manual-auto-backup.png)

### Create a Manual Backup
1. Open **More → Settings → Data and storage**.
2. Tap **Save** next to **Create backup** to export your library as a Mihon-compatible `.tachibk` archive.
3. To back up titles locked in your **Private Library Vault**, tap **Save** next to **Create private backup** (requires biometric/password unlock). Private backups embed a private marker so they always restore back behind your vault lock.

### Restore a `.tachibk` Backup
- **On a fresh install:** Tap **I have a backup** right on the **Welcome to Holo Manga** setup screen (*panel 1 above*) and pick your `.tachibk` file.
- **In an existing install:** Go to **More → Settings → Data and storage** and tap **Restore** next to **Restore backup** (*panel 2 above*).
- When restoring a standard backup, Holo Manga inspects the file, shows the exact manga/anime count, and asks whether to restore into **My library** or **Private library** (private-marked backups restore straight to **Private library** after unlock).
- After restore finishes, Holo Manga automatically queues extension installation (if needed) and prefetches missing library covers onto persistent storage.

### Configure Scheduled Automatic Backups
1. In **Data and storage**, tap **Automatic backups** (*panel 3 above*) and pick an interval: **Off**, **Every hour**, **Every 12 hours**, **Daily**, or **Weekly**.
2. Tap **Choose** next to **Backup folder** to pick where snapshots are saved (macOS stores a security-scoped bookmark automatically).
3. Tap **Backups to keep** to set how many rolling `.tachibk` files are retained before older snapshots are pruned.

---

## 2. DIY Cloud Sync (`holo-sync`)

Optional, zero-knowledge end-to-end encrypted sync (`Argon2id` + `XChaCha20-Poly1305`) hosted on your own [`holo-sync`](https://github.com/holo-collab/holo-sync) server. Your server only ever stores opaque ciphertext.

### Step 0: Host Your Server (One Command or Cloudflare Free Tier)

Run the interactive installer on Linux, macOS, Termux, or an OpenWrt router (choose LAN-only, Tailscale, or Cloudflare Tunnel):

```sh
curl -fsSL https://raw.githubusercontent.com/holo-collab/holo-sync/main/install.sh | sh
```

Or deploy free on **Cloudflare Workers + D1** or **Docker** — see [`holo-sync/README.md`](https://github.com/holo-collab/holo-sync#readme).

### Steps 1–2: Enter Server Address & E2EE Passphrase

![DIY Cloud Sync server address and passphrase setup](../.github/readme/sync/diy-sync-configure.png)

1. Open **More → Settings → Data and storage → DIY cloud sync**.
2. Tap **Server address** and enter your server URL (LAN IP like `http://192.168.1.10:8787`, Tailscale IP, or your HTTPS Worker / Tunnel URL), then tap **OK**.
3. Tap **Sync passphrase** and enter a strong passphrase (**at least 12 characters**), then tap **OK**. This passphrase derives both your vault identifier and encryption key locally on-device.
4. *(Optional)* Tap **Server access key (optional)** if you configured `SYNC_ACCESS_KEY` on your server.
5. Toggle **Include Private Vault** if you want encrypted Private Library entries synced, and leave **Sync automatically** on for automatic delta sync.

### Steps 3–4: Verify, Sync on Device A & Restore on Device B

![DIY Cloud Sync check connection, sync, and restore on a second device](../.github/readme/sync/diy-sync-connect-restore.png)

6. On **Device A**, tap **Check connection** and confirm it reports **Connected** (for example `Connected (sqlite-rust)` or Cloudflare D1).
7. Tap **Sync** next to **Sync now** to upload your initial encrypted vault (`Synced with server`).
8. On **Device B** (a new phone, tablet, or computer), enter the **exact same Server address, Sync passphrase, and Access key**, verify **Check connection**, and tap **Restore** next to **Restore from server** (*panel 4 above*) to merge your remote library, progress, history, categories, statistics, and repos into Device B.

> **Shortcut for Device B:** Instead of typing your sync URL, passphrase, and access key again, toggle **Include Sync settings** inside **Nearby & Wi-Fi transfer** when transferring from Device A to Device B.

---

## 3. AirDrop-Style Nearby Transfer (BLE + Wi-Fi)

Transfers directly between nearby phones, tablets, desktops, and `--big-screen` handhelds without typing IP addresses or codes. Uses Bluetooth LE + LAN discovery with a fast encrypted `HLN2` Wi-Fi transfer path (falling back to Bluetooth when needed).

### Steps 1–2: Start Receiving & Discover Nearby Device

![Nearby transfer waiting for device and discovering peer](../.github/readme/sync/nearby-discover.png)

1. Open **More → Settings → Data and storage → Nearby & Wi-Fi transfer** on both devices.
2. *(Optional, on the sending device)* Toggle **Include Private Vault** and/or **Include Sync settings** (copies your DIY sync URL, passphrase, and access key automatically).
3. On the **receiving device**, tap **Receive** next to **Nearby transfer (Receive)**. It becomes discoverable (*Waiting for device*, panel 1).
4. On the **sending device**, tap **Send** next to **Nearby transfer (Send)**. Once the receiving device appears in the list with its transport badge (**Wi-Fi** or **Bluetooth**, panel 2), tap it to connect.

### Steps 3–4: Verify 6-Digit Security Code & Complete Transfer

![Nearby transfer 6-digit SAS verification and library received confirmation](../.github/readme/sync/nearby-verify-done.png)

5. Both devices display a matching **6-digit security code** (*Verify security code*, panel 3) along with the number of titles being sent. Confirm the numbers match and tap **Accept** on the receiving device.
6. The encrypted snapshot transfers immediately and merges into the receiving library (*Library received*, panel 4). Tap **Open Library** to start reading.

---

## 4. Local Wi-Fi QR & Pairing Code Transfer (`HLN2`)

Ideal when both devices are on the same Wi-Fi/LAN and you want to pair by scanning a QR code (phone camera) or typing a one-time `IP:PORT-PIN` code (desktops, Steam Deck, or devices without a camera).

![Wi-Fi QR receive modal and Export with Code prompt](../.github/readme/sync/wifi-qr-code.png)

### Step-by-Step
1. Open **More → Settings → Data and storage → Nearby & Wi-Fi transfer** on both devices.
2. *(Optional, on the sending device)* Enable **Include Private Vault** and/or **Include Sync settings**.
3. On the **receiving device**, tap **Import** next to **Wi-Fi QR (Show to receive)** (*panel 1*). Holo Manga starts an ephemeral one-time listener showing a high-contrast QR code and a pairing code (`IP:PORT-PIN`).
4. On the **sending device**, choose one:
   - **Phone / Tablet with camera:** Tap **Scan** next to **Wi-Fi QR (Scan to send)** and point the camera at the receiver's QR code.
   - **Desktop / Handheld / Manual entry:** Tap **Export** next to **Wi-Fi Code (Type to send)** (*panel 2*), type the exact `IP:PORT-PIN` code shown on the receiver, and tap **OK**.
5. Once complete, the receiver displays the merged title/history summary and automatically closes the listener.

### Security Details (`HLN2`)
- **Mutual PAKE & AEAD Encryption:** SPAKE2 mutual authentication over the one-time PIN derives directional confirmation keys and encrypts the gzip snapshot with `XChaCha20-Poly1305` (`AAD_LAN_V2`), protecting against passive sniffing, offline PIN brute-force, and active MitM even on shared Wi-Fi.
- **Lifecycle & DoS Guards:** Enforces per-IP and global rate limits, strict handshake/transfer deadlines, capped decompression limits, and automatic listener teardown on Cancel, completion, 180-second timeout, or mobile backgrounding.

---

## 5. Offline Animated Multi-QR Fountain Transfer

Moves your library from one screen to another device's camera with **zero Wi-Fi, zero Bluetooth, and zero internet**.

![Offline QR backup menu and live animated QR fountain](../.github/readme/sync/offline-qr-fountain.png)

### Step-by-Step
1. On the **sending device** (desktop, tablet, or phone), open **More → Settings → Data and storage → Nearby & Wi-Fi transfer** (*panel 1*) and tap **Show** next to **Offline QR backup (Send)**.
2. An animated looping QR fountain appears (*panel 2*):
   - Tap the left mode button (**Titles** / **Full**) to choose between compact mode (titles, trackers & repos — fastest to scan) or full mode (also includes chapter read progress & history).
   - Tap the speed button (e.g. **6 fps**) to adjust frame rate for your receiving camera, or **Pause** to hold a frame.
3. On the **receiving phone or tablet**, open **More → Settings → Data and storage → Nearby & Wi-Fi transfer**, tap **Scan** next to **Offline QR backup (Scan)**, and point the camera steadily at the animated QR code until the progress bar reaches 100% — fountain coding lets the scanner catch blocks in any order without restarting if a frame is missed.
4. As soon as all blocks are collected, Holo Manga restores the snapshot directly into your library.

---

## 6. Library Trackers (12 Supported)

Sign in under **More → Settings → Tracking** to keep external lists in sync:

- **9 Online Trackers:** **AniList**, **MyAnimeList**, **Kitsu**, **MangaUpdates**, **Shikimori**, **Bangumi**, **Hikka**, **MangaBaka**, and **Comick** *(direct builds)* — with synonym search/migration, cross-linking, and progress pull/import.
- **3 Self-Hosted Progress Trackers:** **Komga**, **Kavita**, and **Suwayomi** — sync read progress back to your own server through the corresponding extension (no OAuth sign-in required).

## Related Guides

- [Features](features.md)
- [Translation & AI Upscaling](translation-and-upscaling.md)
- [Interface Languages](languages.md)
- [Building from Source](building.md)
