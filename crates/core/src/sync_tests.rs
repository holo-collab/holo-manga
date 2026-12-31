//! End-to-end tests for optional zero-knowledge DIY sync (`holo-sync`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use holo_sync_client::{
    Event, HealthResponseWire, LanTransferPayload, PushSyncRequest, RemoteDeltaWire,
    RemoteSnapshotWire, SyncResponseWire, Transport, VaultKeys, WorkerStateRef, handle_job,
};

use super::*;
use crate::model::{ChapterItem, MangaItem, TrackLink};

#[derive(Default)]
struct InMemVault {
    auth_hash: String,
    head_seq: i64,
    snapshot: Option<RemoteSnapshotWire>,
    deltas: Vec<(RemoteDeltaWire, String)>,
}

struct FakeSyncServer {
    access_key: Option<String>,
    fail_network: bool,
    fail_snapshot_413: bool,
    vaults: Mutex<HashMap<String, InMemVault>>,
}

impl FakeSyncServer {
    fn new(access_key: Option<&str>) -> Self {
        Self {
            access_key: access_key.map(str::to_string),
            fail_network: false,
            fail_snapshot_413: false,
            vaults: Mutex::new(HashMap::new()),
        }
    }

    fn auth_sha(token: &str) -> String {
        token.to_string()
    }

    fn check_access(&self, access_key: Option<&str>) -> Result<(), String> {
        if let Some(expected) = &self.access_key
            && access_key != Some(expected.as_str())
        {
            return Err("Invalid server access key".into());
        }
        Ok(())
    }
}

impl Transport for FakeSyncServer {
    fn health(&self, _url: &str) -> Result<HealthResponseWire, String> {
        if self.fail_network {
            return Err("Could not reach sync server".into());
        }
        Ok(HealthResponseWire {
            ok: true,
            server: "holo-sync".into(),
            backend: "fake".into(),
            version: 1,
            cloud_cache: false,
            ..Default::default()
        })
    }

    fn pull(
        &self,
        _url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        since: i64,
        device_id: &str,
    ) -> Result<SyncResponseWire, String> {
        if self.fail_network {
            return Err("Could not reach sync server".into());
        }
        self.check_access(access_key)?;
        let vaults = self.vaults.lock().unwrap();
        let Some(v) = vaults.get(&keys.vault_id) else {
            return Ok(SyncResponseWire::default());
        };
        if v.auth_hash != Self::auth_sha(&keys.auth_token) {
            return Err("Wrong passphrase or unauthorized".into());
        }
        let snap = v.snapshot.as_ref().filter(|s| s.seq > since).cloned();
        let deltas = v
            .deltas
            .iter()
            .filter(|(d, _)| d.seq > since && (since == 0 || d.device_id != device_id))
            .map(|(d, _)| d.clone())
            .collect();
        Ok(SyncResponseWire {
            head_seq: v.head_seq,
            acked: 0,
            snapshot: snap,
            deltas,
            long_poll: false,
        })
    }

    fn push(
        &self,
        _url: &str,
        keys: &VaultKeys,
        access_key: Option<&str>,
        req: &PushSyncRequest,
    ) -> Result<SyncResponseWire, String> {
        if self.fail_network {
            return Err("Could not reach sync server".into());
        }
        if self.fail_snapshot_413 && req.snapshot.is_some() {
            return Err("Server error (413): Request body exceeds limit".into());
        }
        self.check_access(access_key)?;
        if self.fail_snapshot_413 && req.snapshot.is_some() {
            return Err("Server error (413): Request body exceeds limit".into());
        }
        let mut vaults = self.vaults.lock().unwrap();
        let auth_sha = Self::auth_sha(&keys.auth_token);
        let v = vaults.entry(keys.vault_id.clone()).or_insert_with(|| InMemVault {
            auth_hash: auth_sha.clone(),
            ..Default::default()
        });
        if v.auth_hash != auth_sha {
            return Err("Wrong passphrase or unauthorized".into());
        }
        let mut acked = 0usize;
        for d in &req.deltas {
            if v.deltas.iter().any(|(_, cid)| cid == &d.client_id) {
                continue;
            }
            v.head_seq += 1;
            v.deltas.push((
                RemoteDeltaWire {
                    seq: v.head_seq,
                    device_id: req.device_id.clone(),
                    created_ms: d.created_ms,
                    cipher_b64: d.cipher_b64.clone(),
                },
                d.client_id.clone(),
            ));
            acked += 1;
        }
        if let Some(s) = &req.snapshot {
            v.head_seq += 1;
            v.snapshot = Some(RemoteSnapshotWire {
                seq: v.head_seq,
                created_ms: s.created_ms,
                cipher_b64: s.cipher_b64.clone(),
            });
            let snap_seq = v.head_seq;
            v.deltas.retain(|(d, _)| d.seq > snap_seq);
        }
        let snap = v.snapshot.as_ref().filter(|s| s.seq > req.since).cloned();
        let deltas = v
            .deltas
            .iter()
            .filter(|(d, _)| d.seq > req.since && d.device_id != req.device_id)
            .map(|(d, _)| d.clone())
            .collect();
        Ok(SyncResponseWire {
            head_seq: v.head_seq,
            acked,
            snapshot: snap,
            deltas,
            long_poll: false,
        })
    }
}

fn temp_dir_for(name: &str) -> PathBuf {
    let mut rnd = [0u8; 4];
    let _ = getrandom::getrandom(&mut rnd);
    let p = std::env::temp_dir().join(format!("holo_sync_test_{name}_{:08x}", u32::from_le_bytes(rnd)));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn pump_cmds(
    st: &mut AppState,
    db: &MangaDb,
    data_dir: &PathBuf,
    worker: &mut WorkerStateRef,
    srv: &FakeSyncServer,
) {
    let mut safety = 0;
    loop {
        let cmds: Vec<AppCmd> = st.take_cmds().into_iter().filter(|c| matches!(c, AppCmd::Sync(_))).collect();
        if cmds.is_empty() || safety > 8 {
            break;
        }
        safety += 1;
        let emitted = std::cell::RefCell::new(Vec::new());
        for cmd in cmds {
            if let AppCmd::Sync(job) = cmd {
                handle_job(data_dir, worker, job, srv, &|ev| emitted.borrow_mut().push(ev));
            }
        }
        for ev in emitted.into_inner() {
            st.on_sync_event(ev, db);
        }
    }
}

fn sample_manga(source_id: i64, url: &str, title: &str, kind: i32) -> MangaItem {
    MangaItem {
        source_id,
        url: url.into(),
        title: title.into(),
        author: "Author A".into(),
        description: "Desc".into(),
        genre: "Action".into(),
        status: 1,
        thumbnail_url: "https://example.com/c.jpg".into(),
        kind,
        ..Default::default()
    }
}

fn sample_chapter(url: &str, name: &str, num: f32) -> ChapterItem {
    ChapterItem {
        id: 0,
        manga_id: 0,
        url: url.into(),
        name: name.into(),
        scanlator: String::new(),
        chapter_number: num,
        date_upload: 1000,
        read: false,
        last_page_read: 0,
        total_pages: 24,
        downloaded_path: String::new(),
        position_ms: 0,
        duration_ms: 0,
    }
}

#[test]
fn unconfigured_sync_emits_zero_commands_and_zero_outbox_rows() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    st.take_cmds();

    st.sync_startup_probe(&db);
    st.maybe_auto_sync(&db);
    assert!(
        !st.take_cmds().iter().any(|c| matches!(c, AppCmd::Sync(_))),
        "unconfigured DIY sync must emit zero Sync commands"
    );

    let m = db.upsert_manga(&sample_manga(10, "/m/1", "Solo", 0)).unwrap();
    let cid = db.add_category("Favs").unwrap();
    db.set_in_library(m.id, true, cid).unwrap();
    db.sync_chapters(m.id, &[sample_chapter("/c/1", "Ch 1", 1.0)], 500).unwrap();
    let ch = &db.list_chapters(m.id).unwrap()[0];
    db.update_chapter_progress(ch.id, m.id, 12, 24, true, 1_700_000_000_000, true).unwrap();
    assert_eq!(db.sync_pending_count(), 0, "disabled sync must write zero outbox rows");
}

#[test]
fn two_device_e2ee_sync_restore_and_delta_merge_work_and_respect_private_vault() {
    let srv = FakeSyncServer::new(Some("topsecret-key"));
    let dir_a = temp_dir_for("dev_a");
    let dir_b = temp_dir_for("dev_b");
    let mut w_a = WorkerStateRef::default();
    let mut w_b = WorkerStateRef::default();

    // Device A: populate data BEFORE configuring sync (like an existing user adopting DIY sync)
    let db_a = MangaDb::open_in_memory().unwrap();
    let mut st_a = AppState::new(1.0);
    st_a.load_from_db(&db_a);

    let fav_id = db_a.add_category("Favorites").unwrap();
    db_a.add_repo("https://example.com/repo/index.min.json", "Example Repo").unwrap();

    let open_manga = db_a.upsert_manga(&sample_manga(77, "/m/open", "Open Title", 0)).unwrap();
    db_a.set_in_library(open_manga.id, true, fav_id).unwrap();
    db_a.sync_chapters(open_manga.id, &[sample_chapter("/c/1", "Ch 1", 1.0), sample_chapter("/c/2", "Ch 2", 2.0)], 1000).unwrap();
    let chs = db_a.list_chapters(open_manga.id).unwrap();
    db_a.update_chapter_progress(chs[0].id, open_manga.id, 24, 24, true, 1_700_000_010_000, true).unwrap();
    db_a.update_chapter_progress(chs[1].id, open_manga.id, 8, 24, false, 1_700_000_020_000, true).unwrap();
    db_a.set_tracks(open_manga.id, &[TrackLink {
        tracker_id: 1,
        remote_id: 4242,
        library_id: 0,
        title: "Open Title".into(),
        last_chapter_read: 1.0,
        total_chapters: 10,
        score: 8.5,
        status: 1,
        start_date: 0,
        finish_date: 0,
        tracking_url: "https://anilist.co/manga/4242".into(),
        private: false,
        episode_offset: 0,
        synced_at: 1_700_000_025_000,
    }]).unwrap();

    // Private manga must NOT leak when sync_include_private == false
    st_a.settings.sync_include_private = false;
    let _ = db_a.save_settings(&st_a.settings);
    let priv_manga = db_a.upsert_manga(&sample_manga(77, "/m/secret", "Secret Title", 0)).unwrap();
    db_a.set_manga_private(priv_manga.id, true, true).unwrap();

    // Configure sync on Device A via prompts/rows
    st_a.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db_a);
    st_a.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "my-strong-sync-pass".into(), &db_a);
    st_a.on_sync_prompt(PROMPT_SYNC_ACCESS_KEY, "topsecret-key".into(), &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);

    // Sync from Device A (auto-seeds snapshot to empty server vault)
    st_a.on_sync_row(ui_sync::SYNC_CHECK_ROW, &db_a);
    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);
    assert!(st_a.settings.sync_last_err.is_empty(), "A err: {}", st_a.settings.sync_last_err);
    assert!(st_a.settings.sync_last_ok_ms > 0);

    // Device B (empty brand-new install) tries wrong passphrase first -> rejected without corrupting DB
    let db_b = MangaDb::open_in_memory().unwrap();
    let mut st_b = AppState::new(1.0);
    st_b.load_from_db(&db_b);
    st_b.settings.sync_include_private = false;
    let _ = db_b.save_settings(&st_b.settings);
    st_b.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db_b);
    st_b.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "wrong-strong-pass-123".into(), &db_b);
    st_b.on_sync_prompt(PROMPT_SYNC_ACCESS_KEY, "topsecret-key".into(), &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    st_b.on_sync_row(ui_sync::SYNC_RESTORE_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    assert!(st_b.settings.sync_last_err.contains("Remote vault has no backup yet") || !st_b.settings.sync_last_err.is_empty());
    assert!(db_b.list_library(None, "", 0).unwrap().is_empty());

    // Device B enters matching passphrase -> restores open library, chapters, history, categories, repos, tracks (NO private item!)
    st_b.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "my-strong-sync-pass".into(), &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    st_b.on_sync_row(ui_sync::SYNC_RESTORE_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    assert!(st_b.settings.sync_last_err.is_empty(), "B restore err: {}", st_b.settings.sync_last_err);

    let lib_b = db_b.list_library(None, "", 0).unwrap();
    assert_eq!(lib_b.len(), 1);
    assert_eq!(lib_b[0].title, "Open Title");
    assert_eq!(db_b.count_private_library(0), 0, "private item stayed excluded");
    assert_eq!(db_b.list_categories().unwrap().len(), 1);
    assert_eq!(db_b.list_repos().unwrap().len(), 1);
    let chs_b = db_b.list_chapters(lib_b[0].id).unwrap();
    assert_eq!(chs_b.len(), 2);
    assert!(chs_b[0].read);
    assert_eq!(chs_b[1].last_page_read, 8);
    assert_eq!(db_b.history_of_manga(lib_b[0].id).unwrap().len(), 2);
    assert_eq!(db_b.list_tracks(lib_b[0].id).unwrap()[0].remote_id, 4242);

    // Incremental delta sync: Device B adds an anime + watches halfway -> syncs -> Device A pulls it!
    let anime_b = db_b.upsert_manga(&sample_manga(88, "/a/ep", "Anime One", 1)).unwrap();
    db_b.set_in_library(anime_b.id, true, 0).unwrap();
    db_b.sync_chapters(anime_b.id, &[sample_chapter("/ep/1", "Ep 1", 1.0)], 2000).unwrap();
    let ep1 = &db_b.list_chapters(anime_b.id).unwrap()[0];
    db_b.set_episode_position(ep1.id, 95_000, 1_400_000).unwrap();
    db_b.update_chapter_progress(ep1.id, anime_b.id, 0, 0, false, 1_700_000_050_000, true).unwrap();

    st_b.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    assert_eq!(db_b.sync_pending_count(), 0, "acked deltas drained");

    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);
    let anime_a = db_a.list_library(None, "", 1).unwrap();
    assert_eq!(anime_a.len(), 1);
    assert_eq!(anime_a[0].title, "Anime One");
    let ch_a = db_a.list_chapters(anime_a[0].id).unwrap();
    assert_eq!(ch_a[0].position_ms, 95_000);
    assert_eq!(ch_a[0].duration_ms, 1_400_000);

    // Enabling Include Private Vault syncs private manga too!
    st_a.on_sync_row(ui_sync::SYNC_PRIVATE_ROW, &db_a);
    st_b.on_sync_row(ui_sync::SYNC_PRIVATE_ROW, &db_b);
    st_a.trigger_sync(&db_a, true, true);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);
    st_b.on_sync_row(ui_sync::SYNC_RESTORE_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    assert_eq!(db_b.count_private_library(0), 1, "private vault synced when explicitly enabled");

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}

#[test]
fn offline_server_never_blocks_and_recovers_cleanly() {
    let mut srv = FakeSyncServer::new(None);
    srv.fail_network = true;
    let dir = temp_dir_for("offline");
    let mut worker = WorkerStateRef::default();

    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    st.on_sync_prompt(PROMPT_SYNC_URL, "https://offline.local".into(), &db);
    st.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "offline-strong-pass-123".into(), &db);
    pump_cmds(&mut st, &db, &dir, &mut worker, &srv);

    let m = db.upsert_manga(&sample_manga(1, "/m/off", "Offline", 0)).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
    assert_eq!(db.sync_pending_count(), 1);

    st.on_sync_row(ui_sync::SYNC_NOW_ROW, &db);
    pump_cmds(&mut st, &db, &dir, &mut worker, &srv);
    assert!(!st.sync_busy, "busy flag resets even when server unreachable");
    assert_eq!(st.settings.sync_last_err, "Could not reach sync server");
    assert_eq!(db.sync_pending_count(), 1, "unsent delta stays queued locally until online");

    // Comes back online -> succeeds and drains queued outbox!
    srv.fail_network = false;
    st.on_sync_row(ui_sync::SYNC_NOW_ROW, &db);
    pump_cmds(&mut st, &db, &dir, &mut worker, &srv);
    assert!(st.settings.sync_last_err.is_empty());
    assert_eq!(db.sync_pending_count(), 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_navigation_opens_diy_sync_and_lan_transfer_subpages() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    st.settings_row_tap(SettingsSection::DataStorage, DataRow::DiySync.index(), &db);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::DiySync));
    let sync_rows = st.settings_rows(SettingsSection::DiySync);
    assert_eq!(sync_rows.len(), ui_sync::SYNC_ROW_COUNT);
    assert!(sync_rows.iter().any(|(t, _, _)| t == "Scan setup QR"));
    assert!(sync_rows.iter().all(|(t, _, _)| !t.contains("Export") && !t.contains("Import")));

    st.settings_row_tap(SettingsSection::DataStorage, DataRow::LanTransfer.index(), &db);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::LanTransfer));
    let lan_rows = st.settings_rows(SettingsSection::LanTransfer);
    assert_eq!(lan_rows.len(), ui_sync::LAN_TRANSFER_ROW_COUNT);
    assert_eq!(lan_rows[ui_sync::LAN_BLE_SEND_ROW].0, "Nearby transfer (Send)");
    assert_eq!(lan_rows[ui_sync::LAN_BLE_RECV_ROW].0, "Nearby transfer (Receive)");
    assert_eq!(lan_rows[ui_sync::LAN_EXPORT_QR_ROW].0, "Wi-Fi QR (Scan to send)");
    assert_eq!(lan_rows[ui_sync::LAN_EXPORT_CODE_ROW].0, "Wi-Fi Code (Type to send)");
    assert_eq!(lan_rows[ui_sync::LAN_IMPORT_ROW].0, "Wi-Fi QR (Show to receive)");
}

#[test]
fn attacker_tampered_ciphertext_and_short_passphrase_cannot_corrupt_client_db() {
    assert!(holo_sync_client::derive_vault_keys("short").is_err());

    let srv = FakeSyncServer::new(Some("api-key-known-by-attacker"));
    let dir = temp_dir_for("tamper");
    let mut worker = WorkerStateRef::default();

    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);

    // Weak short passphrase must be rejected by prompt handler
    st.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "123456".into(), &db);
    assert!(!st.sync_passphrase_set);
    assert!(!st.take_cmds().iter().any(|c| matches!(c, AppCmd::Sync(_))));

    // Victim sets valid passphrase + local title
    let m = db.upsert_manga(&sample_manga(11, "/m/safe", "Safe Title", 0)).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();
    st.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db);
    st.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "victim-very-strong-pass".into(), &db);
    st.on_sync_prompt(PROMPT_SYNC_ACCESS_KEY, "api-key-known-by-attacker".into(), &db);
    pump_cmds(&mut st, &db, &dir, &mut worker, &srv);
    st.on_sync_row(ui_sync::SYNC_NOW_ROW, &db);
    pump_cmds(&mut st, &db, &dir, &mut worker, &srv);
    assert!(st.settings.sync_last_err.is_empty());

    // Simulate compromised server DB replacing snapshot with forged/corrupted ciphertext
    {
        let mut vaults = srv.vaults.lock().unwrap();
        let v = vaults.values_mut().next().unwrap();
        v.head_seq += 1;
        v.snapshot = Some(RemoteSnapshotWire {
            seq: v.head_seq,
            created_ms: 9_999_999_999,
            cipher_b64: "SFNZMS4uLmZvcmdlZGNpcGhlcnRleHR0aGF0ZmFpbHNhZWFk".into(),
        });
    }

    // Victim syncs/restores -> AEAD fails cleanly, local DB stays untouched
    st.on_sync_row(ui_sync::SYNC_RESTORE_ROW, &db);
    pump_cmds(&mut st, &db, &dir, &mut worker, &srv);
    assert!(!st.settings.sync_last_err.is_empty(), "forged ciphertext must fail AEAD check");
    let lib = db.list_library(None, "", 0).unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].title, "Safe Title");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_devices_with_completely_different_libraries_and_histories_converge_to_union() {
    let srv = FakeSyncServer::new(None);
    let dir_a = temp_dir_for("div_a");
    let dir_b = temp_dir_for("div_b");
    let mut w_a = WorkerStateRef::default();
    let mut w_b = WorkerStateRef::default();

    // Device A has Library X + History X + Category A + Repo A BEFORE enabling sync
    let db_a = MangaDb::open_in_memory().unwrap();
    let mut st_a = AppState::new(1.0);
    st_a.load_from_db(&db_a);
    let cat_a = db_a.add_category("Shonen").unwrap();
    db_a.add_repo("https://repo-a.example/index.min.json", "Repo A").unwrap();
    let mx = db_a.upsert_manga(&sample_manga(100, "/m/x", "Manga X", 0)).unwrap();
    db_a.set_in_library(mx.id, true, cat_a).unwrap();
    db_a.sync_chapters(mx.id, &[sample_chapter("/x/1", "X Ch 1", 1.0)], 1000).unwrap();
    let cx = &db_a.list_chapters(mx.id).unwrap()[0];
    db_a.update_chapter_progress(cx.id, mx.id, 19, 19, true, 1_700_000_010_000, true).unwrap();

    // Device B has completely different Library Y + History Y + Category B + Repo B + overlapping Manga Shared BEFORE enabling sync
    let db_b = MangaDb::open_in_memory().unwrap();
    let mut st_b = AppState::new(1.0);
    st_b.load_from_db(&db_b);
    let cat_b = db_b.add_category("Seinen").unwrap();
    db_b.add_repo("https://repo-b.example/index.min.json", "Repo B").unwrap();
    let my = db_b.upsert_manga(&sample_manga(200, "/m/y", "Manga Y", 0)).unwrap();
    db_b.set_in_library(my.id, true, cat_b).unwrap();
    db_b.sync_chapters(my.id, &[sample_chapter("/y/5", "Y Ch 5", 5.0)], 2000).unwrap();
    let cy = &db_b.list_chapters(my.id).unwrap()[0];
    db_b.update_chapter_progress(cy.id, my.id, 11, 30, false, 1_700_000_020_000, true).unwrap();

    // Both devices configure same server + passphrase and run Sync (A first, then B, then A)
    st_a.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db_a);
    st_a.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "shared-strong-pass-123".into(), &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);
    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);

    // B syncs: pulls A's snapshot, merges X into Y, and auto-pushes merged union X+Y
    st_b.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db_b);
    st_b.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "shared-strong-pass-123".into(), &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    st_b.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);

    // A syncs again: automatically receives B's Library Y, History Y, Category B, Repo B!
    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);

    let lib_a: Vec<String> = db_a.list_library(None, "", 0).unwrap().into_iter().map(|m| m.title).collect();
    let lib_b: Vec<String> = db_b.list_library(None, "", 0).unwrap().into_iter().map(|m| m.title).collect();
    assert_eq!(lib_a, vec!["Manga X", "Manga Y"]);
    assert_eq!(lib_b, vec!["Manga X", "Manga Y"]);

    assert_eq!(db_a.list_categories().unwrap().len(), 2);
    assert_eq!(db_b.list_categories().unwrap().len(), 2);
    assert_eq!(db_a.list_repos().unwrap().len(), 2);
    assert_eq!(db_b.list_repos().unwrap().len(), 2);
    assert_eq!(db_a.count_history(None).unwrap(), 2);
    assert_eq!(db_b.count_history(None).unwrap(), 2);

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}

#[test]
fn failed_merge_snapshot_upload_retries_automatically_on_next_sync() {
    let mut srv = FakeSyncServer::new(None);
    let dir_a = temp_dir_for("retry_a");
    let dir_b = temp_dir_for("retry_b");
    let mut w_a = WorkerStateRef::default();
    let mut w_b = WorkerStateRef::default();

    // Device A (Desktop) seeds server first.
    let db_a = MangaDb::open_in_memory().unwrap();
    let mut st_a = AppState::new(1.0);
    st_a.load_from_db(&db_a);
    let ma = db_a.upsert_manga(&sample_manga(10, "/m/desk", "Desktop Title", 0)).unwrap();
    db_a.set_in_library(ma.id, true, 0).unwrap();

    st_a.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db_a);
    st_a.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "shared-strong-pass-123".into(), &db_a);
    assert!(st_a.settings.sync_include_private, "private vault sync defaults on");
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);
    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);
    assert!(st_a.settings.sync_last_err.is_empty());

    // Device B (Fold) has pre-existing public + private data before configuring sync.
    let db_b = MangaDb::open_in_memory().unwrap();
    let mut st_b = AppState::new(1.0);
    st_b.load_from_db(&db_b);
    let mb = db_b.upsert_manga(&sample_manga(20, "/m/fold", "Fold Title", 0)).unwrap();
    db_b.set_in_library(mb.id, true, 0).unwrap();
    let pb = db_b.upsert_manga(&sample_manga(21, "/m/fold_priv", "Fold Secret", 0)).unwrap();
    db_b.set_manga_private(pb.id, true, true).unwrap();

    // Server temporarily rejects B's merged snapshot with 413 after B already pulled A's snapshot.
    srv.fail_snapshot_413 = true;
    st_b.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db_b);
    st_b.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "shared-strong-pass-123".into(), &db_b);
    assert!(st_b.settings.sync_include_private, "private vault sync defaults on");
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    st_b.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    assert!(st_b.settings.sync_last_err.contains("413"));
    assert!(db_b.sync_head_seq() > 0, "pull updated head_seq before merge push failed");
    assert!(db_b.sync_needs_snapshot(), "pending merged snapshot flag must survive failure");

    // Once router/server limit is raised, tapping normal Sync now on B automatically uploads the union snapshot!
    srv.fail_snapshot_413 = false;
    st_b.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    assert!(st_b.settings.sync_last_err.is_empty(), "B retry err: {}", st_b.settings.sync_last_err);
    assert!(!db_b.sync_needs_snapshot());

    // Device A pulls B's merged union + Private Vault!
    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);
    let lib_a: Vec<String> = db_a.list_library(None, "", 0).unwrap().into_iter().map(|m| m.title).collect();
    assert_eq!(lib_a, vec!["Desktop Title", "Fold Title"]);
    assert_eq!(db_a.count_private_library(0), 1);

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}

#[test]
fn enabling_private_vault_after_sync_uploads_private_library_on_next_sync() {
    let srv = FakeSyncServer::new(None);
    let dir_a = temp_dir_for("priv_a");
    let dir_b = temp_dir_for("priv_b");
    let mut w_a = WorkerStateRef::default();
    let mut w_b = WorkerStateRef::default();

    let db_a = MangaDb::open_in_memory().unwrap();
    let mut st_a = AppState::new(1.0);
    st_a.load_from_db(&db_a);
    let ma = db_a.upsert_manga(&sample_manga(1, "/m/a", "Shared A", 0)).unwrap();
    db_a.set_in_library(ma.id, true, 0).unwrap();
    st_a.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db_a);
    st_a.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "shared-strong-pass-123".into(), &db_a);
    st_a.settings.sync_include_private = false;
    let _ = db_a.save_settings(&st_a.settings);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);
    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);

    // Device B has a pre-existing private entry, syncs initially with Private Vault OFF.
    let db_b = MangaDb::open_in_memory().unwrap();
    let mut st_b = AppState::new(1.0);
    st_b.load_from_db(&db_b);
    st_b.settings.sync_include_private = false;
    let _ = db_b.save_settings(&st_b.settings);
    let pb = db_b.upsert_manga(&sample_manga(2, "/m/b_priv", "Hidden B", 0)).unwrap();
    db_b.set_manga_private(pb.id, true, true).unwrap();
    st_b.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db_b);
    st_b.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "shared-strong-pass-123".into(), &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    st_b.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    assert_eq!(db_a.count_private_library(0), 0);

    // User later toggles Include Private Vault ON on both devices and taps normal Sync now (0 outbox deltas!).
    st_b.on_sync_row(ui_sync::SYNC_PRIVATE_ROW, &db_b);
    st_b.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);

    st_a.on_sync_row(ui_sync::SYNC_PRIVATE_ROW, &db_a);
    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);
    assert_eq!(db_a.count_private_library(0), 1);

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}

#[test]
fn lan_qr_rows_emit_commands_and_toggle_transfer_flags() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    assert_eq!(ui_sync::SYNC_ROW_COUNT, 22);
    assert_eq!(st.sync_rows().len(), ui_sync::SYNC_ROW_COUNT);
    assert_eq!(ui_sync::LAN_TRANSFER_ROW_COUNT, 9);
    assert_eq!(st.lan_transfer_rows().len(), 9);
    st.take_cmds();

    st.on_lan_transfer_row(ui_sync::LAN_IMPORT_ROW, &db);
    assert!(st.lan_qr.is_some());
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Sync(holo_sync_client::Job::LanReceiveStart))));

    st.close_lan_qr_receive(&db);
    assert!(st.lan_qr.is_none());
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Sync(holo_sync_client::Job::LanReceiveStop))));

    st.on_lan_transfer_row(ui_sync::LAN_EXPORT_QR_ROW, &db);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::ScanQrCode)));

    st.on_lan_transfer_row(ui_sync::LAN_EXPORT_CODE_ROW, &db);
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::ShowTextPrompt { kind: PROMPT_LAN_CODE, .. })));

    assert!(!st.lan_include_private);
    st.on_lan_transfer_row(ui_sync::LAN_PRIVATE_ROW, &db);
    assert!(st.lan_include_private);

    assert!(st.lan_include_sync);
    st.on_lan_transfer_row(ui_sync::LAN_SYNC_SETTINGS_ROW, &db);
    assert!(!st.lan_include_sync);
}

#[test]
fn lan_received_merges_library_saves_sync_config_and_auto_installs_extensions() {
    use holo_sync_client::{Job, LanSyncSettings};

    // Sender phone (Android) builds full snapshot with manga + anime + private + DIY sync config.
    let db_phone = MangaDb::open_in_memory().unwrap();
    let cat_id = db_phone.add_category("Action").unwrap();
    db_phone.add_repo("https://keiyoushi.example/index.min.json", "Keiyoushi").unwrap();
    let m1 = db_phone.upsert_manga(&sample_manga(101, "/m/1", "Alpha Manga", 0)).unwrap();
    db_phone.set_in_library(m1.id, true, cat_id).unwrap();
    db_phone.sync_chapters(m1.id, &[sample_chapter("/c/1", "Ch 1", 1.0)], 1000).unwrap();
    let c1 = &db_phone.list_chapters(m1.id).unwrap()[0];
    db_phone.update_chapter_progress(c1.id, m1.id, 10, 20, true, 1_700_000_050_000, true).unwrap();
    let a1 = db_phone.upsert_manga(&sample_manga(202, "/a/1", "Beta Anime", 1)).unwrap();
    db_phone.set_in_library(a1.id, true, 0).unwrap();
    let p1 = db_phone.upsert_manga(&sample_manga(101, "/m/priv", "Hidden Title", 0)).unwrap();
    db_phone.set_manga_private(p1.id, true, true).unwrap();

    let snapshot = db_phone.export_sync_snapshot(true, Vec::new()).unwrap();

    // Receiver handheld (Linux/iOS) starts fresh in Setup on converted extensions mode.
    let db_rx = MangaDb::open_in_memory().unwrap();
    let mut st_rx = AppState::new(1.0);
    st_rx.converted_extensions = true;
    st_rx.load_from_db(&db_rx);
    st_rx.screen = Screen::Setup(SetupPage::Welcome);
    st_rx.open_lan_qr_receive();
    st_rx.take_cmds();

    st_rx.on_sync_event(
        Event::LanReceived {
            payload: LanTransferPayload {
                version: 1,
                created_ms: 1_700_000_099_000,
                device_name: "Pixel Fold".into(),
                include_private: true,
                snapshot,
                needed_source_ids: vec![101, 202],
                sync_settings: Some(LanSyncSettings {
                    sync_url: "http://192.168.1.1:8787".into(),
                    passphrase: Some("strong-lan-passphrase".into()),
                    access_key: Some("router-key".into()),
                    include_private: true,
                    auto_sync: true,
                }),
            },
        },
        &db_rx,
    );

    assert_eq!(db_rx.list_library(None, "", 0).unwrap().len(), 1);
    assert_eq!(db_rx.list_library(None, "", 1).unwrap().len(), 1);
    assert_eq!(db_rx.count_private_library(0), 1);
    assert_eq!(db_rx.count_history(None).unwrap(), 1);
    assert_eq!(st_rx.settings.sync_url, "http://192.168.1.1:8787");
    assert!(st_rx.sync_passphrase_set);
    assert!(st_rx.sync_access_key_set);
    assert!(st_rx.settings.setup_done);
    assert!(st_rx.repos.iter().any(|r| r.url == OFFICIAL_LIST), "must auto-add OFFICIAL_LIST on converted_extensions devices");

    let cmds = st_rx.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::Sync(Job::SetPassphrase(_)))));
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::Sync(Job::SetAccessKey(_)))));
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url == OFFICIAL_LIST)));
    assert_eq!(st_rx.lan_pending_sources, vec![101, 202]);

    // When OFFICIAL_LIST index arrives, missing Manga AND Anime extensions install automatically!
    st_rx.on_repo_list_loaded(
        OFFICIAL_LIST,
        vec![
            RepoExtension {
                name: "Manga Ext".into(),
                pkg: "org.holo.manga.ext1".into(),
                apk: "ext1.js".into(),
                lang: "en".into(),
                code: 1,
                version: "1.0.1".into(),
                nsfw: 0,
                cloudflare: false,
                repo_base_url: "https://raw.githubusercontent.com/holo-collab/holo-ext-convert-js/repo".into(),
                repo_url: OFFICIAL_LIST.into(),
                installed_code: 0,
                installed_version: String::new(),
                unpacked_sha256: None,
                installed_sha256: None,
                source_ids: vec![101],
                kind: 0,
                stand_in: false,
            },
            RepoExtension {
                name: "Anime Ext".into(),
                pkg: "org.holo.anime.ext2".into(),
                apk: "ext2.js".into(),
                lang: "en".into(),
                code: 1,
                version: "1.0.1".into(),
                nsfw: 0,
                cloudflare: false,
                repo_base_url: "https://raw.githubusercontent.com/holo-collab/holo-ext-convert-js/repo".into(),
                repo_url: OFFICIAL_LIST.into(),
                installed_code: 0,
                installed_version: String::new(),
                unpacked_sha256: None,
                installed_sha256: None,
                source_ids: vec![202],
                kind: 1,
                stand_in: false,
            },
        ],
        &db_rx,
        2_000,
    );

    let mut install_pkgs: Vec<String> = st_rx
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::InstallExtension { pkg_name, .. } => Some(pkg_name),
            _ => None,
        })
        .collect();
    install_pkgs.sort();
    assert_eq!(install_pkgs, vec!["org.holo.anime.ext2", "org.holo.manga.ext1"]);
    assert!(st_rx.lan_pending_sources.is_empty());

    // Closing Done dialog transitions Setup -> Main(Library).
    st_rx.close_lan_qr_receive(&db_rx);
    assert!(st_rx.lan_qr.is_none());
    assert_eq!(st_rx.screen, Screen::Main(MainTab::Library));
}

#[test]
fn export_snapshot_persists_installed_source_names() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    st.on_sources_loaded(vec![
        SourceInfo { id: 101, name: "MangaDex (EN)".into(), lang: "en".into(), pkg_name: "eu.md".into(), ..Default::default() },
        SourceInfo { id: 202, name: "AniZone".into(), lang: "en".into(), pkg_name: "eu.az".into(), kind: 1, ..Default::default() },
    ]);
    st.settings.sync_url = "https://sync.example".into();
    st.sync_passphrase_set = true;
    st.trigger_sync(&db, true, true);
    let snap = db.export_sync_snapshot(false, Vec::new()).unwrap();
    assert!(snap.backup_sources.iter().any(|s| s.source_id == 101 && s.name == "MangaDex (EN)"));
    assert!(snap.backup_sources.iter().any(|s| s.source_id == 202 && s.name == "AniZone"));

    // Also persists when preparing a LAN QR snapshot.
    let db2 = MangaDb::open_in_memory().unwrap();
    let mut st2 = AppState::new(1.0);
    st2.load_from_db(&db2);
    st2.on_sources_loaded(vec![
        SourceInfo { id: 303, name: "Bato (All)".into(), lang: "all".into(), pkg_name: "eu.bt".into(), ..Default::default() },
    ]);
    st2.on_qr_scanned("192.168.1.50:48213-ABCD1234".into(), &db2);
    assert_eq!(db2.list_source_names().get(&303).map(String::as_str), Some("Bato (All)"));
}

#[test]
fn holo_sync_restore_auto_adds_official_js_and_adult_repos_and_installs_missing() {
    let db_android = MangaDb::open_in_memory().unwrap();
    db_android.add_repo("https://keiyoushi.example/index.min.json", "Keiyoushi").unwrap();
    db_android.upsert_source_name(101, "Alpha Scans").unwrap();
    db_android.upsert_source_name(202, "Beta Anime").unwrap();
    db_android.upsert_source_name(303, "NSFW Site").unwrap();
    db_android.upsert_source_name(404, "Android Only Site").unwrap();
    let m1 = db_android.upsert_manga(&sample_manga(101, "/m/1", "Alpha", 0)).unwrap();
    db_android.set_in_library(m1.id, true, 0).unwrap();
    let a1 = db_android.upsert_manga(&sample_manga(202, "/a/1", "Beta", 1)).unwrap();
    db_android.set_in_library(a1.id, true, 0).unwrap();
    let p1 = db_android.upsert_manga(&sample_manga(303, "/m/priv", "Secret", 0)).unwrap();
    db_android.set_manga_private(p1.id, true, true).unwrap();
    let u1 = db_android.upsert_manga(&sample_manga(404, "/m/only", "Unconverted", 0)).unwrap();
    db_android.set_in_library(u1.id, true, 0).unwrap();

    let snapshot = db_android.export_sync_snapshot(true, Vec::new()).unwrap();

    // Fresh iOS/Desktop receiver restores via Holo Sync with private vault enabled.
    let db_rx = MangaDb::open_in_memory().unwrap();
    let mut st_rx = AppState::new(1.0);
    st_rx.converted_extensions = true;
    st_rx.load_from_db(&db_rx);
    st_rx.settings.sync_url = "https://sync.example".into();
    st_rx.settings.sync_include_private = true;
    st_rx.sync_passphrase_set = true;

    st_rx.on_sync_event(
        Event::Synced {
            ok: true,
            manual: true,
            is_restore: true,
            head_seq: 1,
            acked_outbox_ids: Vec::new(),
            uploaded_snapshot: false,
            snapshot: Some((1, snapshot)),
            deltas: Vec::new(),
            synced_at_ms: 1_700_000_100_000,
            error: None,
            long_poll: false,
        },
        &db_rx,
    );

    assert!(st_rx.repos.iter().any(|r| r.url == crate::ui::OFFICIAL_LIST));
    assert!(st_rx.repos.iter().any(|r| r.url == crate::ui::OFFICIAL_ADULT_LIST));
    assert_eq!(st_rx.backup_source_names.get(&404).map(String::as_str), Some("Android Only Site"));
    assert_eq!(st_rx.lan_pending_sources, vec![101, 202, 303, 404]);

    let cmds = st_rx.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url == crate::ui::OFFICIAL_LIST)));
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { repo_url } if repo_url == crate::ui::OFFICIAL_ADULT_LIST)));

    // 1. Android Keiyoushi repo comes back incompatible on iOS/Desktop.
    st_rx.on_repo_incompatible("https://keiyoushi.example/index.min.json", Some(&db_rx));
    // Other JS repos are still loading, so no premature missing toast yet.
    assert!(st_rx.any_repo_loading());

    // 2. Main JS list loads and installs manga (101) and anime (202).
    st_rx.on_repo_list_loaded(
        crate::ui::OFFICIAL_LIST,
        vec![
            RepoExtension {
                name: "Alpha Scans".into(),
                pkg: "org.holo.alpha".into(),
                apk: "alpha.js.gz".into(),
                lang: "en".into(),
                code: 1,
                version: "1.0.1".into(),
                repo_base_url: "https://raw.githubusercontent.com/holo-collab/holo-ext-convert-js/repo".into(),
                repo_url: crate::ui::OFFICIAL_LIST.into(),
                source_ids: vec![101],
                kind: 0,
                ..Default::default()
            },
            RepoExtension {
                name: "Beta Anime".into(),
                pkg: "org.holo.beta".into(),
                apk: "beta.js.gz".into(),
                lang: "en".into(),
                code: 1,
                version: "1.0.1".into(),
                repo_base_url: "https://raw.githubusercontent.com/holo-collab/holo-ext-convert-js/repo".into(),
                repo_url: crate::ui::OFFICIAL_LIST.into(),
                source_ids: vec![202],
                kind: 1,
                ..Default::default()
            },
        ],
        &db_rx,
        2_000,
    );
    let mut pkgs1: Vec<String> = st_rx
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::InstallExtension { pkg_name, .. } => Some(pkg_name),
            _ => None,
        })
        .collect();
    pkgs1.sort();
    assert_eq!(pkgs1, vec!["org.holo.alpha", "org.holo.beta"]);
    assert_eq!(st_rx.lan_pending_sources, vec![303, 404]);

    // 3. Adult JS list loads and installs NSFW source (303).
    st_rx.on_repo_list_loaded(
        crate::ui::OFFICIAL_ADULT_LIST,
        vec![RepoExtension {
            name: "NSFW Site".into(),
            pkg: "org.holo.nsfw".into(),
            apk: "nsfw.js.gz".into(),
            lang: "en".into(),
            code: 1,
            version: "1.0.1".into(),
            nsfw: 1,
            repo_base_url: "https://raw.githubusercontent.com/holo-collab/holo-ext-convert-js/repo".into(),
            repo_url: crate::ui::OFFICIAL_ADULT_LIST.into(),
            source_ids: vec![303],
            kind: 0,
            ..Default::default()
        }],
        &db_rx,
        2_001,
    );
    let pkgs2: Vec<String> = st_rx
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::InstallExtension { pkg_name, .. } => Some(pkg_name),
            _ => None,
        })
        .collect();
    assert_eq!(pkgs2, vec!["org.holo.nsfw"]);
    assert!(!st_rx.any_repo_loading());
    assert!(st_rx.lan_pending_sources.is_empty());
    assert_eq!(st_rx.toast_action(), Some(crate::ui::ToastAction::ExtensionRepos));
    let toast = st_rx.active_toast().unwrap();
    assert!(toast.contains("Installing 1") && toast.contains("Android Only Site"), "{toast}");
}

#[test]
fn unmatched_source_reports_name_when_repos_settle_with_zero_installs() {
    let db_android = MangaDb::open_in_memory().unwrap();
    db_android.upsert_source_name(404, "Android Only Site").unwrap();
    let u1 = db_android.upsert_manga(&sample_manga(404, "/m/only", "Unconverted", 0)).unwrap();
    db_android.set_in_library(u1.id, true, 0).unwrap();
    let snapshot = db_android.export_sync_snapshot(false, Vec::new()).unwrap();

    let db_rx = MangaDb::open_in_memory().unwrap();
    let mut st_rx = AppState::new(1.0);
    st_rx.converted_extensions = true;
    st_rx.load_from_db(&db_rx);
    st_rx.on_sync_event(
        Event::Synced {
            ok: true,
            manual: true,
            is_restore: true,
            head_seq: 1,
            acked_outbox_ids: Vec::new(),
            uploaded_snapshot: false,
            snapshot: Some((1, snapshot)),
            deltas: Vec::new(),
            synced_at_ms: 1_700_000_100_000,
            error: None,
            long_poll: false,
        },
        &db_rx,
    );
    st_rx.take_cmds();

    st_rx.on_repo_list_loaded(
        crate::ui::OFFICIAL_LIST,
        vec![RepoExtension {
            name: "Other".into(),
            pkg: "org.holo.other".into(),
            apk: "other.js.gz".into(),
            repo_base_url: "https://raw.githubusercontent.com/holo-collab/holo-ext-convert-js/repo".into(),
            repo_url: crate::ui::OFFICIAL_LIST.into(),
            source_ids: vec![999],
            ..Default::default()
        }],
        &db_rx,
        2_000,
    );
    st_rx.on_repo_list_loaded(crate::ui::OFFICIAL_ADULT_LIST, Vec::new(), &db_rx, 2_000);
    assert_eq!(st_rx.toast_action(), Some(crate::ui::ToastAction::ExtensionRepos));
    assert!(st_rx.active_toast().unwrap().contains("Android Only Site"));
    assert!(st_rx.lan_pending_sources.is_empty());
}

#[test]
fn ios_to_android_sync_marks_js_repo_incompatible_prompts_add_repo_and_auto_installs_when_apk_repo_added() {
    let db_ios = MangaDb::open_in_memory().unwrap();
    db_ios.add_repo(crate::ui::OFFICIAL_LIST, "Official Holo JS").unwrap();
    db_ios.upsert_source_name(101, "MangaDex").unwrap();
    let m1 = db_ios.upsert_manga(&sample_manga(101, "/m/1", "Alpha", 0)).unwrap();
    db_ios.set_in_library(m1.id, true, 0).unwrap();
    let snapshot = db_ios.export_sync_snapshot(false, Vec::new()).unwrap();

    // Fresh Android receiver (converted_extensions = false) receives iOS snapshot.
    let db_rx = MangaDb::open_in_memory().unwrap();
    let mut st_rx = AppState::new(1.0);
    st_rx.converted_extensions = false;
    st_rx.load_from_db(&db_rx);

    st_rx.on_sync_event(
        Event::LanReceived {
            payload: LanTransferPayload {
                version: 1,
                created_ms: 1_700_000_099_000,
                device_name: "iPhone 13 Pro".into(),
                include_private: false,
                snapshot,
                needed_source_ids: vec![101],
                sync_settings: None,
            },
        },
        &db_rx,
    );

    // JS repo was synced for round-trip compatibility and FetchRepoIndex queued; Android has no JS auto-add.
    assert_eq!(st_rx.repos.len(), 1);
    assert_eq!(st_rx.repos[0].url, crate::ui::OFFICIAL_LIST);
    assert_eq!(st_rx.lan_pending_sources, vec![101]);
    assert!(st_rx.any_repo_loading());
    st_rx.take_cmds();

    // Android host reports Official Holo JS as incompatible -> kept disabled, pending source preserved, actionable prompt shown.
    st_rx.on_repo_incompatible(crate::ui::OFFICIAL_LIST, Some(&db_rx));
    assert!(!st_rx.any_repo_loading());
    assert!(!st_rx.has_compatible_repo());
    assert!(!st_rx.side_has_repo());
    assert_eq!(st_rx.lan_pending_sources, vec![101]);
    assert_eq!(st_rx.toast_action(), Some(crate::ui::ToastAction::ExtensionRepos));
    assert_eq!(
        st_rx.active_toast(),
        Some("Extensions needed — add an APK repo to install them")
    );

    // Unmatched source shows cleanly on Browse -> Extensions banner with "Add repo" intent.
    assert_eq!(st_rx.unmatched_library_sources(), vec![(101, "MangaDex".to_string(), 1)]);
    assert!(st_rx.ext_top_rows().iter().any(|(_, _, r)| *r == crate::ui::ExtRow::Missing));

    // User adds an APK repo; once its index arrives, source 101 installs automatically!
    let apk_repo = "https://keiyoushi.example/index.min.json";
    st_rx.on_prompt_result(crate::ui::PROMPT_ADD_REPO, apk_repo.into(), &db_rx);
    st_rx.take_cmds();
    st_rx.on_repo_list_loaded(
        apk_repo,
        vec![RepoExtension {
            name: "MangaDex".into(),
            pkg: "eu.kanade.tachiyomi.extension.all.mangadex".into(),
            apk: "mangadex.apk".into(),
            lang: "all".into(),
            code: 200,
            version: "1.4.200".into(),
            repo_base_url: "https://keiyoushi.example".into(),
            repo_url: apk_repo.into(),
            source_ids: vec![101],
            kind: 0,
            ..Default::default()
        }],
        &db_rx,
        3_000,
    );
    let installs: Vec<String> = st_rx
        .take_cmds()
        .into_iter()
        .filter_map(|c| match c {
            AppCmd::InstallExtension { pkg_name, .. } => Some(pkg_name),
            _ => None,
        })
        .collect();
    assert_eq!(installs, vec!["eu.kanade.tachiyomi.extension.all.mangadex"]);
    assert!(st_rx.lan_pending_sources.is_empty());
}

#[test]
fn close_lan_qr_if_listening_closes_waiting_modal_and_keeps_done_modal() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    st.take_cmds();

    assert!(!st.close_lan_qr_if_listening(&db));

    st.open_lan_qr_receive();
    assert!(st.lan_qr.is_some());
    assert!(st.close_lan_qr_if_listening(&db));
    assert!(st.lan_qr.is_none());
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Sync(holo_sync_client::Job::LanReceiveStop))));

    st.open_lan_qr_receive();
    if let Some(q) = st.lan_qr.as_mut() {
        q.phase = ui_sync::LanQrPhase::Done {
            titles: 3,
            history: 1,
            repos: 0,
            installing: 0,
        };
    }
    st.take_cmds();
    assert!(!st.close_lan_qr_if_listening(&db));
    assert!(st.lan_qr.is_some());
}

#[test]
fn offline_qr_fountain_backup_roundtrips_compact_and_animates() {
    use holo_sync_client::qr_fountain::{QrDecodeStatus, QrFountainDecoder};

    let db_tx = MangaDb::open_in_memory().unwrap();
    let mut m = sample_manga(777, "/m/frieren", "Sousou no Frieren", 0);
    m.description = "Long description text ".repeat(40);
    m.genre = "Adventure, Drama, Fantasy".into();
    let mid = db_tx.upsert_manga(&m).unwrap().id;
    db_tx.set_in_library(mid, true, 0).unwrap();
    let ch1 = sample_chapter("/c/1", "Chapter 1", 1.0);
    let ch2 = sample_chapter("/c/2", "Chapter 2", 2.0);
    db_tx.sync_chapters(mid, &[ch1, ch2], 1000).unwrap();
    let chs_tx = db_tx.list_chapters(mid).unwrap();
    let ch1_id = chs_tx.iter().find(|c| c.url == "/c/1").unwrap().id;
    db_tx.set_chapter_read(ch1_id, true).unwrap();

    let mut st_tx = AppState::new(1.0);
    st_tx.width = 400.0;
    st_tx.height = 800.0;
    st_tx.load_from_db(&db_tx);

    // Compact mode should be smaller than Full mode when there are descriptions + unread chapters.
    st_tx.on_lan_transfer_row(ui_sync::LAN_OFFLINE_QR_SEND_ROW, &db_tx);
    let compact_bytes = st_tx.offline_qr.as_ref().expect("offline_qr open").encoder.total_bytes();
    assert!(st_tx.needs_scroll_frame(), "animated QR must request scroll frames while unpaused");

    let first_seq = st_tx.offline_qr.as_ref().unwrap().seq;
    st_tx.step_scroll_by(0.25); // 6 fps => 0.167s per frame
    let second_seq = st_tx.offline_qr.as_ref().unwrap().seq;
    assert_ne!(first_seq, second_seq, "step_scroll_by must advance the QR fountain frame");

    // Toggle to Full via tap on mode button and confirm payload grows.
    let rects = st_tx.offline_qr_rects().unwrap();
    st_tx.offline_qr_tap(rects.mode_btn.x + 2.0, rects.mode_btn.y + 2.0, &db_tx);
    let full_bytes = st_tx.offline_qr.as_ref().unwrap().encoder.total_bytes();
    assert!(!st_tx.offline_qr.as_ref().unwrap().compact);
    assert!(full_bytes > compact_bytes, "full ({full_bytes}) should exceed compact ({compact_bytes})");

    // Simulate scanning fountain frames (dropping every 3rd frame) and restoring on a fresh device.
    let enc = st_tx.offline_qr.as_ref().unwrap().encoder.clone();
    let mut dec = QrFountainDecoder::new();
    let mut assembled = None;
    for i in 0u32..64 {
        let frame = enc.frame_text(i);
        if i % 3 == 1 {
            continue;
        }
        if let Ok(QrDecodeStatus::Complete { bytes, .. }) = dec.feed(&frame) {
            assembled = Some(bytes);
            break;
        }
    }
    let raw = assembled.expect("decoder should reassemble full backup despite 33% drops");

    let mut db_rx = MangaDb::open_in_memory().unwrap();
    let mut st_rx = AppState::new(1.0);
    st_rx.load_from_db(&db_rx);
    st_rx.on_offline_qr_received(&raw, &mut db_rx);

    let restored = db_rx.list_library(None, "", 0).unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].title, "Sousou no Frieren");
    let chs = db_rx.list_chapters(restored[0].id).unwrap();
    assert_eq!(chs.len(), 2);
    assert!(chs.iter().any(|c| c.name == "Chapter 1" && c.read));
}

#[test]
fn offline_qr_titles_mode_keeps_titles_trackers_repos_categories_and_slashes_shards() {
    use holo_sync_client::qr_fountain::{QrDecodeStatus, QrFountainDecoder, QrFountainEncoder};

    let db_tx = MangaDb::open_in_memory().unwrap();
    let cat_id = db_tx.add_category("Action").unwrap();
    db_tx.add_repo("https://example.com/repo/index.min.json", "Main Repo").unwrap();
    db_tx.upsert_source_name(777, "MangaDex").unwrap();

    // Seed 150 library titles with 40 chapters each (= 6,000 chapters), tracker links, and history.
    for i in 0..150 {
        let mut m = sample_manga(777, &format!("/m/title-{i}"), &format!("Manga Title Number {i}"), 0);
        m.description = "Long synopsis text for benchmark ".repeat(10);
        let mid = db_tx.upsert_manga(&m).unwrap().id;
        db_tx.set_in_library(mid, true, cat_id).unwrap();
        let chs: Vec<ChapterItem> = (1..=40)
            .map(|c| sample_chapter(&format!("/m/{i}/c/{c}"), &format!("Chapter {c}"), c as f32))
            .collect();
        db_tx.sync_chapters(mid, &chs, 1000).unwrap();
        let inserted = db_tx.list_chapters(mid).unwrap();
        db_tx.set_chapter_read(inserted[0].id, true).unwrap();
        if i < 50 {
            db_tx.set_tracks(mid, &[TrackLink {
                tracker_id: 1,
                remote_id: 10000 + i as i64,
                library_id: 0,
                title: m.title.clone(),
                last_chapter_read: 12.0,
                total_chapters: 40,
                score: 8.5,
                status: 1,
                tracking_url: format!("https://anilist.co/manga/{}", 10000 + i),
                episode_offset: 0,
                ..Default::default()
            }]).unwrap();
        }
    }

    let (titles_raw, _) = crate::backup::create_tachibk_bytes_with(&db_tx, false, &[], true).unwrap();
    let (full_raw, _) = crate::backup::create_tachibk_bytes_with(&db_tx, false, &[], false).unwrap();
    let titles_blocks = QrFountainEncoder::new(&titles_raw).unwrap().num_blocks();
    let full_blocks = QrFountainEncoder::new(&full_raw).unwrap().num_blocks();
    eprintln!(
        "150-title library (6000 chapters, 50 trackers, 1 repo): Titles={} B ({} shards) vs Full={} B ({} shards)",
        titles_raw.len(), titles_blocks, full_raw.len(), full_blocks
    );
    assert!(
        titles_blocks <= 15,
        "150 titles + 50 trackers + repos should fit in <= 15 shards, got {titles_blocks} ({} B)",
        titles_raw.len()
    );
    assert!(full_blocks > titles_blocks * 5, "titles mode should be >5x smaller than full");

    // Verify Titles mode restores all 150 titles, categories, repos, and 50 trackers (with 0 chapters).
    let enc = QrFountainEncoder::new(&titles_raw).unwrap();
    let mut dec = QrFountainDecoder::new();
    let mut out = None;
    for seq in 0..enc.num_blocks() as u32 {
        if let QrDecodeStatus::Complete { bytes, .. } = dec.feed(&enc.frame_text(seq)).unwrap() {
            out = Some(bytes);
            break;
        }
    }
    let mut db_rx = MangaDb::open_in_memory().unwrap();
    let mut st_rx = AppState::new(1.0);
    st_rx.width = 400.0;
    st_rx.height = 800.0;
    st_rx.load_from_db(&db_rx);
    st_rx.begin_offline_qr_restore(out.unwrap());
    assert!(matches!(
        st_rx.offline_qr_restore.as_ref().map(|s| &s.phase),
        Some(ui_sync::OfflineQrRestorePhase::Restoring { .. })
    ));
    assert!(st_rx.needs_scroll_frame());
    st_rx.run_offline_qr_restore(&mut db_rx);
    assert!(matches!(
        st_rx.offline_qr_restore.as_ref().map(|s| &s.phase),
        Some(ui_sync::OfflineQrRestorePhase::Done { manga: 150, repos: 1, .. })
    ));
    st_rx.close_offline_qr_restore(&db_rx);
    assert!(st_rx.offline_qr_restore.is_none());
    assert_eq!(st_rx.screen, Screen::Main(MainTab::Library));

    let restored = db_rx.list_library(None, "", 0).unwrap();
    assert_eq!(restored.len(), 150);
    assert_eq!(db_rx.list_repos().unwrap().len(), 1);
    assert!(db_rx.list_categories().unwrap().iter().any(|c| c.name == "Action"));
    let tracked = restored.iter().filter(|m| !db_rx.list_tracks(m.id).unwrap_or_default().is_empty()).count();
    assert_eq!(tracked, 50);
    assert_eq!(db_rx.list_chapters(restored[0].id).unwrap().len(), 0);
}

#[test]
fn ble_nearby_full_appstate_send_verify_accept_and_merge() {
    let db_tx = MangaDb::open_in_memory().unwrap();
    let m = sample_manga(42, "/manga/ble-title", "Bluetooth Transfer Manga", 0);
    let mid = db_tx.upsert_manga(&m).unwrap().id;
    db_tx.set_in_library(mid, true, 0).unwrap();
    let ch = sample_chapter("/ch/1", "Chapter 1", 1.0);
    db_tx.sync_chapters(mid, &[ch], 1000).unwrap();
    let ch_id = db_tx.list_chapters(mid).unwrap()[0].id;
    db_tx.set_chapter_read(ch_id, true).unwrap();
    db_tx.add_repo("https://repo.example/index.min.json", "Example Repo").unwrap();

    let mut st_tx = AppState::new(1.0);
    st_tx.width = 400.0;
    st_tx.height = 800.0;
    st_tx.load_from_db(&db_tx);
    st_tx.take_cmds();

    let db_rx = MangaDb::open_in_memory().unwrap();
    let mut st_rx = AppState::new(1.0);
    st_rx.width = 400.0;
    st_rx.height = 800.0;
    st_rx.load_from_db(&db_rx);
    st_rx.take_cmds();

    // 1. Receiver opens Nearby Bluetooth (Receive)
    st_rx.on_lan_transfer_row(ui_sync::LAN_BLE_RECV_ROW, &db_rx);
    assert!(st_rx.take_cmds().iter().any(|c| matches!(c, AppCmd::BleStartReceive { .. })));

    // 2. Sender opens Nearby Bluetooth (Send) and discovers Receiver
    st_tx.on_lan_transfer_row(ui_sync::LAN_BLE_SEND_ROW, &db_tx);
    assert!(st_tx.take_cmds().iter().any(|c| matches!(c, AppCmd::BleStartScan)));
    st_tx.on_ble_peer_found("peer-1".into(), "iPhone 13 Pro".into(), -52);

    // 3. Sender taps the discovered peer row
    let rects = st_tx.ble_nearby_rects().unwrap();
    assert_eq!(rects.peer_rows.len(), 1);
    let pr = rects.peer_rows[0];
    st_tx.ble_nearby_tap(pr.x + 10.0, pr.y + 10.0, &db_tx);
    assert!(st_tx.take_cmds().iter().any(|c| matches!(c, AppCmd::BleConnectPeer { peer_id } if peer_id == "peer-1")));

    // 4. Platform connects both sides at iOS MTU 185
    st_rx.on_ble_connected(185);
    st_tx.on_ble_connected(185);

    // Helper to pump queued BleSendPackets between Sender and Receiver
    let pump = |a: &mut AppState, db_a: &MangaDb, b: &mut AppState, db_b: &MangaDb, now_ms: &mut u64| {
        for _ in 0..64 {
            let mut moved = false;
            for cmd in a.take_cmds() {
                if let AppCmd::BleSendPackets { packets } = cmd {
                    for p in packets {
                        *now_ms += 5;
                        b.on_ble_rx(&p, *now_ms, db_b);
                        moved = true;
                    }
                }
            }
            for cmd in b.take_cmds() {
                if let AppCmd::BleSendPackets { packets } = cmd {
                    for p in packets {
                        *now_ms += 5;
                        a.on_ble_rx(&p, *now_ms, db_a);
                        moved = true;
                    }
                }
            }
            if !moved {
                break;
            }
        }
    };

    let mut now = 1000u64;
    pump(&mut st_tx, &db_tx, &mut st_rx, &db_rx, &mut now);

    // 5. Both sides must be in Verify with identical 6-digit SAS code and 0 titles imported yet
    let sas_tx = match st_tx.ble_nearby.as_ref().map(|b| &b.phase) {
        Some(BleNearbyPhase::Verify { sas, title_count: 1, .. }) => sas.clone(),
        other => panic!("expected sender Verify, got {other:?}"),
    };
    let sas_rx = match st_rx.ble_nearby.as_ref().map(|b| &b.phase) {
        Some(BleNearbyPhase::Verify { sas, title_count: 1, .. }) => sas.clone(),
        other => panic!("expected receiver Verify, got {other:?}"),
    };
    assert_eq!(sas_tx, sas_rx);
    assert_eq!(db_rx.list_library(None, "", 0).unwrap().len(), 0);

    // 6. Receiver taps Accept button (starts Wi-Fi upgrade listener + sends encrypted ACCEPT over BLE)
    let rx_rects = st_rx.ble_nearby_rects().unwrap();
    let accept_btn = rx_rects.primary_btn.expect("receiver Accept button");
    st_rx.ble_nearby_tap(accept_btn.x + 10.0, accept_btn.y + 10.0, &db_rx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        pump(&mut st_tx, &db_tx, &mut st_rx, &db_rx, &mut now);
        now += 15;
        st_tx.on_ble_tick(now, &db_tx);
        st_rx.on_ble_tick(now, &db_rx);
        let tx_done = matches!(st_tx.ble_nearby.as_ref().map(|b| &b.phase), Some(BleNearbyPhase::DoneSend { .. }));
        let rx_done = matches!(st_rx.ble_nearby.as_ref().map(|b| &b.phase), Some(BleNearbyPhase::DoneReceive { .. }));
        if tx_done && rx_done {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    assert!(matches!(
        st_tx.ble_nearby.as_ref().map(|b| &b.phase),
        Some(BleNearbyPhase::DoneSend { titles: 1, .. })
    ));
    assert!(matches!(
        st_rx.ble_nearby.as_ref().map(|b| &b.phase),
        Some(BleNearbyPhase::DoneReceive { titles: 1, .. })
    ));

    // 7. Receiver taps Open Library -> closes modal and shows received title
    let done_rects = st_rx.ble_nearby_rects().unwrap();
    let open_btn = done_rects.primary_btn.expect("Open Library button");
    st_rx.ble_nearby_tap(open_btn.x + 10.0, open_btn.y + 10.0, &db_rx);
    assert!(st_rx.ble_nearby.is_none());
    assert_eq!(st_rx.screen, Screen::Main(MainTab::Library));
    let imported = db_rx.list_library(None, "", 0).unwrap();
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].title, "Bluetooth Transfer Manga");
    assert_eq!(db_rx.list_repos().unwrap().len(), 1);
}

#[test]
fn desktop_without_bluetooth_transfers_via_lan_nearby_discovery() {
    let db_tx = MangaDb::open_in_memory().unwrap();
    let m = sample_manga(77, "/manga/lan-desktop", "Desktop LAN Nearby Manga", 0);
    let mid = db_tx.upsert_manga(&m).unwrap().id;
    db_tx.set_in_library(mid, true, 0).unwrap();

    let mut st_tx = AppState::new(1.0);
    st_tx.width = 900.0;
    st_tx.height = 700.0;
    st_tx.desktop = true;
    st_tx.load_from_db(&db_tx);

    let db_rx = MangaDb::open_in_memory().unwrap();
    let mut st_rx = AppState::new(1.0);
    st_rx.width = 900.0;
    st_rx.height = 700.0;
    st_rx.desktop = true;
    st_rx.load_from_db(&db_rx);

    // 1. Both open Nearby Transfer; simulate "No Bluetooth adapter found" on both PCs!
    st_rx.open_ble_nearby_receive(&db_rx);
    st_rx.on_ble_error("No Bluetooth adapter found".into());
    assert!(matches!(st_rx.ble_nearby.as_ref().map(|b| &b.phase), Some(BleNearbyPhase::Advertising)));

    st_tx.open_ble_nearby_send(&db_tx);
    st_tx.on_ble_error("No Bluetooth adapter found".into());
    assert!(matches!(st_tx.ble_nearby.as_ref().map(|b| &b.phase), Some(BleNearbyPhase::Scanning)));

    // 2. Wait for automatic UDP LAN discovery to find the receiver (zero Bluetooth!)
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    let mut now = 1000u64;
    while std::time::Instant::now() < deadline {
        now += 20;
        st_tx.on_ble_tick(now, &db_tx);
        st_rx.on_ble_tick(now, &db_rx);
        if st_tx.ble_nearby.as_ref().is_some_and(|b| b.peers.iter().any(|p| p.id.starts_with("lan:"))) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let rects = st_tx.ble_nearby_rects().unwrap();
    assert!(!rects.peer_rows.is_empty(), "LAN scanner must discover receiver even without Bluetooth");

    // 3. Sender taps the discovered Wi-Fi peer -> connects over TCP & runs Ed25519 DH + SAS
    let pr = rects.peer_rows[0];
    st_tx.ble_nearby_tap(pr.x + 10.0, pr.y + 10.0, &db_tx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    while std::time::Instant::now() < deadline {
        now += 20;
        st_tx.on_ble_tick(now, &db_tx);
        st_rx.on_ble_tick(now, &db_rx);
        let tx_v = matches!(st_tx.ble_nearby.as_ref().map(|b| &b.phase), Some(BleNearbyPhase::Verify { .. }));
        let rx_v = matches!(st_rx.ble_nearby.as_ref().map(|b| &b.phase), Some(BleNearbyPhase::Verify { .. }));
        if tx_v && rx_v {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let sas_tx = match st_tx.ble_nearby.as_ref().map(|b| &b.phase) {
        Some(BleNearbyPhase::Verify { sas, .. }) => sas.clone(),
        other => panic!("expected sender Verify, got {other:?}"),
    };
    let sas_rx = match st_rx.ble_nearby.as_ref().map(|b| &b.phase) {
        Some(BleNearbyPhase::Verify { sas, .. }) => sas.clone(),
        other => panic!("expected receiver Verify, got {other:?}"),
    };
    assert_eq!(sas_tx, sas_rx);

    // 4. Receiver taps Accept -> fast encrypted Wi-Fi transfer completes!
    let accept_btn = st_rx.ble_nearby_rects().unwrap().primary_btn.unwrap();
    st_rx.ble_nearby_tap(accept_btn.x + 10.0, accept_btn.y + 10.0, &db_rx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        now += 20;
        st_tx.on_ble_tick(now, &db_tx);
        st_rx.on_ble_tick(now, &db_rx);
        let tx_done = matches!(st_tx.ble_nearby.as_ref().map(|b| &b.phase), Some(BleNearbyPhase::DoneSend { transport: BleTransport::Wifi, .. }));
        let rx_done = matches!(st_rx.ble_nearby.as_ref().map(|b| &b.phase), Some(BleNearbyPhase::DoneReceive { transport: BleTransport::Wifi, .. }));
        if tx_done && rx_done {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(matches!(st_tx.ble_nearby.as_ref().map(|b| &b.phase), Some(BleNearbyPhase::DoneSend { titles: 1, transport: BleTransport::Wifi, .. })));
    assert!(matches!(st_rx.ble_nearby.as_ref().map(|b| &b.phase), Some(BleNearbyPhase::DoneReceive { titles: 1, transport: BleTransport::Wifi, .. })));
    assert_eq!(db_rx.list_library(None, "", 0).unwrap()[0].title, "Desktop LAN Nearby Manga");
}

#[test]
fn cache_pool_and_lan_cache_settings_reject_cloudflare_and_persist() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    st.take_cmds();

    // Default cache policy: 512 MB / 30 days, LAN reuse on, LAN share opt-in off.
    assert_eq!(st.settings.cache_pool_mb, 512);
    assert_eq!(st.settings.cache_ttl_days, 30);
    assert!(!st.settings.lan_cache_share);
    assert!(st.settings.lan_cache_use);

    // Update pool cap & TTL via Settings helpers -> persisted in SQLite & emits UpdateCachePolicy.
    st.set_cache_pool_mb(1024, &db);
    st.set_cache_ttl_days(14, &db);
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::UpdateCachePolicy { pool_mb: 1024, ttl_days: 14 })));

    let reloaded = db.load_settings();
    assert_eq!(reloaded.cache_pool_mb, 1024);
    assert_eq!(reloaded.cache_ttl_days, 14);

    // Navigate to unified Sync & cache from DataStorage -> DiySync row.
    st.settings_row_tap(SettingsSection::DataStorage, DataRow::DiySync.index(), &db);
    assert_eq!(st.screen, Screen::SettingsSub(SettingsSection::DiySync));
    assert_eq!(st.settings_rows(SettingsSection::DiySync).len(), crate::ui::ui_sync::SYNC_ROW_COUNT);
    st.take_cmds();

    // Reject public internet / Cloudflare URLs for LAN cache peer!
    st.on_prompt_result(
        crate::ui::PROMPT_LAN_CACHE_PEER,
        "https://holo-sync.example.workers.dev".into(),
        &db,
    );
    assert!(st.settings.lan_cache_peer.is_empty());
    st.on_prompt_result(crate::ui::PROMPT_LAN_CACHE_PEER, "1.1.1.1:48221".into(), &db);
    assert!(st.settings.lan_cache_peer.is_empty());

    // Accept local LAN & Tailscale private IPs and persist cleanly.
    st.on_prompt_result(crate::ui::PROMPT_LAN_CACHE_PEER, "192.168.1.50".into(), &db);
    assert_eq!(st.settings.lan_cache_peer, "192.168.1.50:48221");
    st.on_prompt_result(crate::ui::PROMPT_LAN_CACHE_PEER, "100.64.2.9:48221".into(), &db);
    assert_eq!(st.settings.lan_cache_peer, "100.64.2.9:48221");
    assert_eq!(db.load_settings().lan_cache_peer, "100.64.2.9:48221");

    // Toggle Share ON + set standalone LAN key (>= 6 chars).
    st.settings_row_tap(SettingsSection::DiySync, crate::ui::ui_sync::SYNC_LAN_SHARE_ROW, &db);
    assert!(st.settings.lan_cache_share);
    st.on_prompt_result(crate::ui::PROMPT_LAN_CACHE_KEY, "12345".into(), &db);
    assert!(!st.lan_cache_key_set, "short key < 6 chars must be rejected");
    st.on_prompt_result(crate::ui::PROMPT_LAN_CACHE_KEY, "lan-key-ok".into(), &db);
    assert!(st.lan_cache_key_set);

    // Report host status -> summary reflects live sharing, peers, and bytes reused.
    st.on_cache_status(
        42 * 1024 * 1024,
        120,
        true,
        holo_sync_client::LanCacheStatus {
            sharing: true,
            listen_addr: "192.168.1.10:48221".into(),
            peer_count: 1,
            peer_names: vec!["Desktop (192.168.1.50)".into()],
            hits_served: 3,
            bytes_served: 2 * 1024 * 1024,
            hits_reused: 9,
            bytes_reused: 12 * 1024 * 1024,
        },
        holo_sync_client::CloudCacheStatus::default(),
    );
    let summary = st.lan_cache_summary();
    assert!(summary.contains("192.168.1.10:48221"), "{summary}");
    assert!(summary.contains("1 LAN peer"), "{summary}");
    assert!(summary.contains("9 reused"), "{summary}");

    // 1. Setup QR imports URL + LAN fast-path + access key (never passphrase) and auto-triggers VerifySetup once.
    st.take_cmds();
    let uri = holo_sync_client::SetupQrPayload {
        url: "https://sync.example.com".into(),
        lan_url: "http://192.168.1.10:8787".into(),
        access_key: Some("qr-access-key".into()),
    }
    .encode()
    .unwrap();
    st.on_qr_scanned(uri, &db);
    assert_eq!(st.settings.sync_url, "https://sync.example.com");
    assert_eq!(st.settings.sync_lan_url, "http://192.168.1.10:8787");
    assert!(st.sync_access_key_set);
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(c, AppCmd::Sync(holo_sync_client::Job::VerifySetup { manual: false, .. }))));

    // Re-entering Sync & cache without credential changes does NOT spam VerifySetup.
    st.sync_checking = false;
    st.maybe_auto_verify_sync(&db);
    assert!(st.take_cmds().is_empty(), "auto-verify must dedup identical credentials");

    // 2. While unverified or on a cacheless server, Server Media Cache toggle is LOCKED OFF & tapping shows toast!
    st.sync_passphrase_set = true;
    assert!(st.sync_row_disabled(crate::ui::ui_sync::SYNC_CLOUD_CACHE_ROW));
    st.settings_row_tap(SettingsSection::DiySync, crate::ui::ui_sync::SYNC_CLOUD_CACHE_ROW, &db);
    assert!(!st.settings.cloud_cache_enabled, "unverified server must keep cache toggle locked OFF");

    // Server verifies with cache=none -> stays disabled + auto-disables if previously enabled!
    st.settings.cloud_cache_enabled = true;
    st.on_sync_event(
        holo_sync_client::Event::SetupVerified(holo_sync_client::SetupVerifyReport {
            ok: true,
            manual: false,
            backend: "sqlite-rust".into(),
            vault_status: "ready".into(),
            access_key_ok: true,
            cache: holo_sync_client::CacheCapabilitiesWire::default(),
            cache_status: "disabled".into(),
            message: "Setup complete (sqlite-rust) · sync only".into(),
            ..Default::default()
        }),
        &db,
    );
    assert!(!st.settings.cloud_cache_enabled, "switching to cacheless server must auto-disable cloud_cache_enabled");
    assert!(!db.load_settings().cloud_cache_enabled);
    assert!(st.sync_row_disabled(crate::ui::ui_sync::SYNC_CLOUD_CACHE_ROW));
    st.settings_row_tap(SettingsSection::DiySync, crate::ui::ui_sync::SYNC_CLOUD_CACHE_ROW, &db);
    assert!(!st.settings.cloud_cache_enabled, "cacheless server toggle tap must stay OFF");
    assert!(st.active_toast().is_some());

    // 3. Server verifies with NAS Local Disk + HLS enabled -> unlocks both toggles!
    st.on_sync_event(
        holo_sync_client::Event::SetupVerified(holo_sync_client::SetupVerifyReport {
            ok: true,
            manual: true,
            via_lan: true,
            backend: "holo-server-sqlite".into(),
            vault_status: "ready".into(),
            access_key_ok: true,
            cache: holo_sync_client::CacheCapabilitiesWire {
                enabled: true,
                backend: "disk".into(),
                tee_fetch: true,
                hls_enabled: true,
                max_object_bytes: 16 * 1024 * 1024,
                cap_mb: 5120,
                hls_cap_mb: 20480,
            },
            cache_status: "ready".into(),
            episodes_remote: true,
            message: "Setup complete (holo-server-sqlite · LAN) · NAS disk cache ready".into(),
            ..Default::default()
        }),
        &db,
    );
    assert!(!st.sync_row_disabled(crate::ui::ui_sync::SYNC_CLOUD_CACHE_ROW));
    assert!(st.sync_row_disabled(crate::ui::ui_sync::SYNC_HLS_CACHE_ROW), "HLS locked until server cache is ON");
    st.take_cmds();
    st.settings_row_tap(SettingsSection::DiySync, crate::ui::ui_sync::SYNC_CLOUD_CACHE_ROW, &db);
    assert!(st.settings.cloud_cache_enabled);
    assert!(db.load_settings().cloud_cache_enabled);
    assert!(!st.sync_row_disabled(crate::ui::ui_sync::SYNC_HLS_CACHE_ROW));
    st.settings_row_tap(SettingsSection::DiySync, crate::ui::ui_sync::SYNC_HLS_CACHE_ROW, &db);
    assert!(st.settings.hls_cache_enabled);
    assert!(db.load_settings().hls_cache_enabled);
    let cmds = st.take_cmds();
    assert!(cmds.iter().any(|c| matches!(
        c,
        AppCmd::ConfigureLanCache {
            cloud_cache: true,
            hls_cache: true,
            server_episodes_remote: true,
            sync_url,
            sync_lan_url,
            ..
        } if sync_url == "https://sync.example.com" && sync_lan_url == "http://192.168.1.10:8787"
    )));
    st.on_cache_status(
        42 * 1024 * 1024,
        120,
        true,
        holo_sync_client::LanCacheStatus::default(),
        holo_sync_client::CloudCacheStatus {
            enabled: true,
            ready: true,
            backend: "disk".into(),
            via_lan: true,
            hls_active: true,
            hits: 4,
            uploads: 7,
            bytes_fetched: 3 * 1024 * 1024,
            bytes_uploaded: 5 * 1024 * 1024,
            hls_hits: 12,
            hls_cached: 5,
            hls_bytes_fetched: 24 * 1024 * 1024,
            ..Default::default()
        },
    );
    let summary = st.lan_cache_summary();
    assert!(summary.contains("Cloud 4 hits"), "{summary}");
}

#[test]
fn desktop_host_server_rows_auto_connect_and_qr_modal() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.load_from_db(&db);
    assert!(!st.can_host_server);
    assert_eq!(st.sync_rows().len(), ui_sync::SYNC_ROW_COUNT);

    st.desktop = true;
    st.can_host_server = true;
    assert_eq!(st.sync_rows().len(), ui_sync::SYNC_DESKTOP_ROW_COUNT);
    assert!(!st.settings_row_acts(SettingsSection::DiySync, ui_sync::SYNC_HEAD_HOST_ROW));
    assert!(st.sync_row_disabled(ui_sync::SYNC_HOST_QR_ROW));
    assert!(st.sync_row_disabled(ui_sync::SYNC_HOST_COPY_ROW));
    assert!(st.sync_row_disabled(ui_sync::SYNC_HOST_WEB_ROW));
    assert!(st.sync_row_disabled(ui_sync::SYNC_HOST_HLS_ROW));
    st.take_cmds();

    // Tapping enable emits Start and persists desktop_server_enabled.
    st.on_sync_row(ui_sync::SYNC_HOST_ENABLE_ROW, &db);
    assert!(st.settings.desktop_server_enabled);
    assert!(db.load_settings().desktop_server_enabled);
    assert!(st.desktop_server.starting);
    assert!(st.take_cmds().iter().any(|c| matches!(
        c,
        AppCmd::DesktopServer(DesktopServerCmd::Start { .. })
    )));

    // Reporting running auto-connects the desktop app to its own server when sync_url is empty.
    st.on_desktop_server_status(
        DesktopServerStatus {
            running: true,
            starting: false,
            autostart: false,
            dashboard_url: "http://127.0.0.1:48222".into(),
            lan_url: "http://192.168.1.50:48222".into(),
            setup_uri: "holosync://setup?url=http%3A%2F%2F192.168.1.50%3A48222".into(),
            cache_backend: "disk".into(),
            cache_cap_mb: 5120,
            hls_cache_enabled: false,
            error: String::new(),
        },
        &db,
    );
    assert_eq!(st.settings.sync_url, "http://127.0.0.1:48222");
    assert_eq!(db.load_settings().sync_url, "http://127.0.0.1:48222");
    assert!(!st.sync_row_disabled(ui_sync::SYNC_HOST_QR_ROW));
    assert!(!st.sync_row_disabled(ui_sync::SYNC_HOST_HLS_ROW));
    st.take_cmds();

    // Show QR opens LanQrPhase::Setup and closing it does NOT emit LanReceiveStop.
    st.on_sync_row(ui_sync::SYNC_HOST_QR_ROW, &db);
    assert!(matches!(
        st.lan_qr.as_ref().map(|q| &q.phase),
        Some(ui_sync::LanQrPhase::Setup { .. })
    ));
    st.close_lan_qr_receive(&db);
    assert!(st.lan_qr.is_none());
    assert!(!st.take_cmds().iter().any(|c| matches!(
        c,
        AppCmd::Sync(holo_sync_client::Job::LanReceiveStop)
    )));
}

#[test]
fn changing_sync_passphrase_resets_cursor_and_avoids_cache_race() {
    let dir = temp_dir_for("passphrase-change");
    let srv = FakeSyncServer::new(Some("gate-key"));
    let mut w = WorkerStateRef::default();
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.desktop = true;
    st.can_host_server = true;
    st.desktop_server.running = true;
    st.desktop_server.cache_backend = "disk".into();
    st.desktop_server.cache_cap_mb = 5120;
    st.load_from_db(&db);

    let m = db.upsert_manga(&sample_manga(11, "/m/one", "Title One", 0)).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();

    // Initial sync on Vault A
    st.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db);
    st.on_sync_prompt(PROMPT_SYNC_ACCESS_KEY, "gate-key".into(), &db);
    st.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "first-strong-passphrase".into(), &db);
    pump_cmds(&mut st, &db, &dir, &mut w, &srv);
    st.on_sync_row(ui_sync::SYNC_NOW_ROW, &db);
    pump_cmds(&mut st, &db, &dir, &mut w, &srv);
    assert!(st.settings.sync_last_err.is_empty(), "err: {}", st.settings.sync_last_err);
    assert!(db.sync_head_seq() > 0);
    assert!(db.sync_snapshot_uploaded());
    assert!(st.settings.sync_last_ok_ms > 0);

    // Change passphrase to Vault B: must reset local sync cursor, pass the new passphrase directly
    // to DesktopServerCmd::Configure, and NOT emit ConfigureLanCache ahead of SetPassphrase.
    st.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "second-strong-passphrase".into(), &db);
    assert_eq!(db.sync_head_seq(), 0);
    assert!(!db.sync_snapshot_uploaded());
    assert_eq!(st.settings.sync_last_ok_ms, 0);
    assert!(!st.sync_verified);
    let cmds = st.take_cmds();
    assert!(
        !cmds.iter().any(|c| matches!(c, AppCmd::ConfigureLanCache { .. })),
        "ConfigureLanCache must wait for Event::SecretsStatus after SetPassphrase persists"
    );
    assert!(cmds.iter().any(|c| matches!(
        c,
        AppCmd::DesktopServer(DesktopServerCmd::Configure {
            sync_passphrase: Some(p),
            ..
        }) if p == "second-strong-passphrase"
    )));

    // Re-queue the sync jobs so the worker persists the new secret and verifies Vault B cleanly.
    for cmd in cmds {
        if let AppCmd::Sync(job) = cmd {
            let evs = std::cell::RefCell::new(Vec::new());
            handle_job(&dir, &mut w, job, &srv, &|ev| evs.borrow_mut().push(ev));
            for ev in evs.into_inner() {
                st.on_sync_event(ev, &db);
            }
        }
    }
    assert!(st.sync_verified);
    assert!(st.sync_verify_report.as_ref().is_some_and(|r| r.ok));
    assert!(
        st.take_cmds().iter().any(|c| matches!(c, AppCmd::ConfigureLanCache { .. })),
        "Event::SecretsStatus must reconfigure LAN/cloud cache after SetPassphrase"
    );

    // Syncing now seeds Vault B cleanly with zero error.
    st.on_sync_row(ui_sync::SYNC_NOW_ROW, &db);
    pump_cmds(&mut st, &db, &dir, &mut w, &srv);
    assert!(st.settings.sync_last_err.is_empty(), "Vault B err: {}", st.settings.sync_last_err);
    assert!(db.sync_head_seq() > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bulk_migrated_source_never_resurrects_across_compacted_snapshots_and_stale_devices() {
    let srv = FakeSyncServer::new(None);
    let dir_a = temp_dir_for("mig_resurrect_a");
    let dir_b = temp_dir_for("mig_resurrect_b");
    let mut w_a = WorkerStateRef::default();
    let mut w_b = WorkerStateRef::default();

    let db_a = MangaDb::open_in_memory().unwrap();
    let mut st_a = AppState::new(1.0);
    st_a.load_from_db(&db_a);

    let db_b = MangaDb::open_in_memory().unwrap();
    let mut st_b = AppState::new(1.0);
    st_b.load_from_db(&db_b);

    // Seed 20 titles on Weeb Central (source 777) on Device A and sync both A and B.
    let mut wc_ids = Vec::new();
    for i in 0..20 {
        let m = db_a
            .upsert_manga(&sample_manga(777, &format!("/wc/{i}"), &format!("WC Title {i}"), 0))
            .unwrap();
        db_a.set_in_library(m.id, true, 0).unwrap();
        db_a.sync_chapters(m.id, &[sample_chapter(&format!("/wc/{i}/1"), "Ch 1", 1.0)], 1_000)
            .unwrap();
        wc_ids.push(m.id);
    }

    st_a.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db_a);
    st_a.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "shared-strong-pass-123".into(), &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);
    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);

    st_b.on_sync_prompt(PROMPT_SYNC_URL, "https://sync.local".into(), &db_b);
    st_b.on_sync_prompt(PROMPT_SYNC_PASSPHRASE, "shared-strong-pass-123".into(), &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    st_b.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);
    assert_eq!(db_b.list_library(None, "", 0).unwrap().len(), 20);

    // Ensure migration timestamp is strictly newer than initial add timestamp.
    std::thread::sleep(std::time::Duration::from_millis(5));

    // Device A bulk-migrates all 20 Weeb Central titles to MangaDex (source 888), creating
    // 40+ dirty ops -> compacted snapshot upload on server (pruning older deltas!).
    for (i, old_id) in wc_ids.iter().enumerate() {
        let new_m = sample_manga(888, &format!("/md/{i}"), &format!("WC Title {i}"), 0);
        let new_ch = [sample_chapter(&format!("/md/{i}/1"), "Ch 1", 1.0)];
        db_a.migrate_manga(*old_id, &new_m, &new_ch, true, true, true, 5_000).unwrap();
    }
    assert_eq!(
        db_a.list_library(None, "", 0).unwrap().iter().filter(|m| m.source_id == 777).count(),
        0,
        "Device A has zero Weeb Central titles after migration"
    );
    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);

    // Meanwhile on Device B (BEFORE syncing A's migration):
    // 1. Background library check bumps `last_updated` far into the future on every Weeb Central row.
    // 2. Device B accumulates >= 25 dirty ops so it wants to upload a compacted snapshot too!
    let future_ms = crate::db_sync::now_ms() + 300_000;
    let b_lib = db_b.list_library(None, "", 0).unwrap();
    for m in &b_lib {
        db_b.touch_last_updated(m.id, future_ms).unwrap();
        let chs = db_b.list_chapters(m.id).unwrap();
        if let Some(c) = chs.first() {
            db_b.update_chapter_progress(c.id, m.id, 5, 20, false, future_ms, true).unwrap();
        }
    }
    let extra = db_b.upsert_manga(&sample_manga(999, "/extra/1", "Extra Kept", 0)).unwrap();
    db_b.set_in_library(extra.id, true, 0).unwrap();
    for i in 0..26 {
        db_b.sync_chapters(extra.id, &[sample_chapter(&format!("/extra/ch/{i}"), "Ch", i as f32)], 1_000)
            .unwrap();
        if let Some(c) = db_b.list_chapters(extra.id).unwrap().into_iter().find(|c| c.url == format!("/extra/ch/{i}")) {
            db_b.update_chapter_progress(c.id, extra.id, 10, 10, true, future_ms + i as i64, true)
                .unwrap();
        }
    }
    assert!(db_b.sync_dirty_ops() >= 25, "Device B is poised to push a compacted snapshot");

    // Device B syncs: MUST pull/apply Device A's snapshot + tombstones FIRST (removing all 20
    // Weeb Central titles on B), merge Extra Kept, and push a clean merged snapshot!
    st_b.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_b);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut w_b, &srv);

    // Device A syncs again: MUST receive Extra Kept and NEVER resurrect any Weeb Central title!
    st_a.on_sync_row(ui_sync::SYNC_NOW_ROW, &db_a);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut w_a, &srv);

    let lib_a = db_a.list_library(None, "", 0).unwrap();
    let lib_b = db_b.list_library(None, "", 0).unwrap();
    assert_eq!(lib_a.iter().filter(|m| m.source_id == 777).count(), 0, "Device A must have 0 Weeb Central titles");
    assert_eq!(lib_b.iter().filter(|m| m.source_id == 777).count(), 0, "Device B must have 0 Weeb Central titles");
    assert_eq!(lib_a.iter().filter(|m| m.source_id == 888).count(), 20, "Device A keeps all 20 migrated MangaDex titles");
    assert_eq!(lib_b.iter().filter(|m| m.source_id == 888).count(), 20, "Device B receives all 20 migrated MangaDex titles");
    assert_eq!(lib_a.iter().filter(|m| m.source_id == 999).count(), 1, "Device A receives Device B's new title");
    assert_eq!(lib_b.iter().filter(|m| m.source_id == 999).count(), 1, "Device B keeps its new title");

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}

#[test]
fn stale_unpatched_snapshot_cannot_resurrect_tombstones_but_genuine_readd_wins() {
    let db_a = MangaDb::open_in_memory().unwrap();
    db_a.set_sync_active(true);

    let cat = db_a.add_category("Old Cat").unwrap();
    db_a.add_repo("https://old-repo.example/index.min.json", "Old Repo").unwrap();
    let repo_id = db_a.list_repos().unwrap()[0].id;
    let wc = db_a.upsert_manga(&sample_manga(777, "/wc/solo", "Solo WC", 0)).unwrap();
    db_a.set_in_library(wc.id, true, cat).unwrap();
    let stale_before_delete = db_a.export_sync_snapshot(false, vec![]).unwrap();

    std::thread::sleep(std::time::Duration::from_millis(5));

    // Delete/migrate title, delete category and repo on Device A.
    let md = sample_manga(888, "/md/solo", "Solo WC", 0);
    db_a.migrate_manga(wc.id, &md, &[sample_chapter("/md/1", "Ch 1", 1.0)], true, true, true, 10_000)
        .unwrap();
    db_a.delete_category(cat).unwrap();
    db_a.remove_repo(repo_id).unwrap();

    // Simulate an older unpatched device exporting a stale snapshot MUCH later (`created_ms`
    // and `last_updated` far in the future, `library_updated_ms = 0`) still containing the
    // deleted Weeb Central title, deleted category, and deleted repo.
    let mut poisoned = stale_before_delete.clone();
    poisoned.created_ms = crate::db_sync::now_ms() + 600_000;
    for m in &mut poisoned.manga {
        m.last_updated = poisoned.created_ms;
        m.library_updated_ms = 0;
    }

    db_a.apply_sync_result(Some(&poisoned), &[], false, &[], 5, false).unwrap();

    let lib_a = db_a.list_library(None, "", 0).unwrap();
    assert_eq!(lib_a.iter().filter(|m| m.source_id == 777).count(), 0, "poisoned snapshot must NOT resurrect tombstoned Weeb Central title");
    assert_eq!(lib_a.iter().filter(|m| m.source_id == 888).count(), 1, "migrated MangaDex title stays in library");
    assert!(db_a.list_categories().unwrap().is_empty(), "deleted category must NOT resurrect");
    assert!(db_a.list_repos().unwrap().is_empty(), "deleted repo must NOT resurrect");

    // Now genuinely re-add the previously tombstoned title at a later timestamp: MUST win
    // even when synced to another device that still holds the older tombstone!
    std::thread::sleep(std::time::Duration::from_millis(5));
    let db_b = MangaDb::open_in_memory().unwrap();
    db_b.set_sync_active(true);
    let snap_with_tombstone = db_a.export_sync_snapshot(false, vec![]).unwrap();
    db_b.apply_sync_result(Some(&snap_with_tombstone), &[], false, &[], 6, false).unwrap();
    assert_eq!(db_b.list_library(None, "", 0).unwrap().iter().filter(|m| m.source_id == 777).count(), 0);

    std::thread::sleep(std::time::Duration::from_millis(5));
    db_a.set_in_library(wc.id, true, 0).unwrap();
    let readd_snap = db_a.export_sync_snapshot(false, vec![]).unwrap();
    db_b.apply_sync_result(Some(&readd_snap), &[], false, &[], 7, false).unwrap();
    assert_eq!(
        db_b.list_library(None, "", 0).unwrap().iter().filter(|m| m.source_id == 777).count(),
        1,
        "genuine re-add after deletion must supersede older tombstone"
    );
}

#[test]
fn background_auto_sync_never_spams_missing_repo_toast_over_player_or_repeats() {
    let db = MangaDb::open_in_memory().unwrap();
    db.add_repo(crate::ui::OFFICIAL_LIST, "Official Holo JS").unwrap();
    db.upsert_source_name(666, "E-Hentai").unwrap();
    let m = db.upsert_manga(&sample_manga(666, "/eh/1", "Missing Site Title", 0)).unwrap();
    db.set_in_library(m.id, true, 0).unwrap();

    let mut st = AppState::new(1.0);
    st.converted_extensions = true;
    st.load_from_db(&db);
    st.on_repo_list_loaded(crate::ui::OFFICIAL_LIST, Vec::new(), &db, 100);
    st.take_cmds();
    st.screen = Screen::Player;

    // 1. Background auto-sync touching a title must NOT force repo refresh or pop "Not in your repos".
    let snap = db.export_sync_snapshot(false, Vec::new()).unwrap();
    st.on_sync_event(
        Event::Synced {
            ok: true,
            manual: false,
            is_restore: false,
            head_seq: 1,
            acked_outbox_ids: Vec::new(),
            uploaded_snapshot: false,
            snapshot: Some((1, snap.clone())),
            deltas: Vec::new(),
            synced_at_ms: 2_000,
            error: None,
            long_poll: false,
        },
        &db,
    );
    assert!(st.active_toast().is_none(), "background auto-sync must never spam toast over Player: {:?}", st.active_toast());
    assert!(
        !st.take_cmds().iter().any(|c| matches!(c, AppCmd::FetchRepoIndex { .. })),
        "background auto-sync must not force repo index refetch"
    );

    // 2. Even if pending sources settle while watching video, never interrupt Screen::Player.
    st.lan_pending_sources = vec![666];
    assert!(!st.maybe_report_pending_sources_done());
    assert!(st.active_toast().is_none());

    // 3. Back on Library, reporting happens at most ONCE per session for the same missing source.
    st.screen = Screen::Main(MainTab::Library);
    assert!(st.maybe_report_pending_sources_done());
    assert!(st.active_toast().unwrap().contains("E-Hentai"));
    assert!(st.sync_warned_missing_sources.contains(&666));

    // A second manual sync does NOT repeat the same "Not in your repos: E-Hentai" toast.
    st.toast_until = None;
    st.toast_msg.clear();
    st.on_sync_event(
        Event::Synced {
            ok: true,
            manual: true,
            is_restore: false,
            head_seq: 2,
            acked_outbox_ids: Vec::new(),
            uploaded_snapshot: false,
            snapshot: Some((2, snap)),
            deltas: Vec::new(),
            synced_at_ms: 3_000,
            error: None,
            long_poll: false,
        },
        &db,
    );
    assert!(
        !st.active_toast().unwrap_or("").contains("E-Hentai"),
        "already-warned missing source must not repeat on subsequent manual syncs"
    );
}

#[test]
fn offline_deletions_record_tombstones_and_migrated_read_chapters_upsert_on_peer() {
    // 1. Offline deletion (sync_active == false) still records tombstone so a later snapshot cannot resurrect it.
    let db_a = MangaDb::open_in_memory().unwrap();
    let m = db_a.upsert_manga(&sample_manga(777, "/wc/off", "Offline Removed", 0)).unwrap();
    db_a.set_in_library(m.id, true, 0).unwrap();
    let stale = db_a.export_sync_snapshot(false, vec![]).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    db_a.set_in_library(m.id, false, 0).unwrap(); // sync_active is FALSE!
    db_a.apply_sync_result(Some(&stale), &[], false, &[], 1, false).unwrap();
    assert!(
        db_a.list_library(None, "", 0).unwrap().is_empty(),
        "offline deletion must record tombstone so later sync does not resurrect title"
    );

    // 2. Migration batches read chapters into 1 MarkChapters op and upserts missing chapter rows on peer.
    db_a.set_sync_active(true);
    let old = db_a.upsert_manga(&sample_manga(100, "/old/1", "Migrated Series", 0)).unwrap();
    db_a.set_in_library(old.id, true, 0).unwrap();
    let old_chs: Vec<ChapterItem> = (1..=10)
        .map(|i| sample_chapter(&format!("/old/c{i}"), &format!("Chapter {i}"), i as f32))
        .collect();
    db_a.sync_chapters(old.id, &old_chs, 1000).unwrap();
    let old_ids: Vec<i64> = db_a.list_chapters(old.id).unwrap().into_iter().map(|c| c.id).collect();
    db_a.set_chapters_read(&old_ids, true).unwrap();
    let mk_cfg = |d: &MangaDb| holo_sync_client::SyncConfig {
        url: "https://sync.example".into(),
        lan_url: String::new(),
        device_id: d.sync_device_id(),
        include_private: false,
    };
    let _ = db_a.prepare_sync_push(mk_cfg(&db_a), false, Vec::new, false);
    // Clear pre-migration outbox to count ONLY migration ops.
    let pre_ids: Vec<i64> = db_a.prepare_sync_push(mk_cfg(&db_a), false, Vec::new, false).2.into_iter().map(|r| r.id).collect();
    db_a.apply_sync_result(None, &[], false, &pre_ids, 2, false).unwrap();

    let new_m = sample_manga(200, "/new/1", "Migrated Series", 0);
    let new_chs: Vec<ChapterItem> = (1..=10)
        .map(|i| sample_chapter(&format!("/new/c{i}"), &format!("Chapter {i}"), i as f32))
        .collect();
    db_a.migrate_manga(old.id, &new_m, &new_chs, true, true, true, 2000).unwrap();

    let (_, _, outbox, _) = db_a.prepare_sync_push(mk_cfg(&db_a), false, Vec::new, false);
    let mark_ops: Vec<_> = outbox
        .iter()
        .filter(|r| matches!(r.op, holo_sync_client::SyncOp::MarkChapters { .. }))
        .collect();
    assert_eq!(mark_ops.len(), 1, "10 migrated read chapters must batch into 1 MarkChapters op, not 10");

    // Peer B applies ONLY the migration deltas without ever fetching /new/1 chapters locally.
    let db_b = MangaDb::open_in_memory().unwrap();
    db_b.set_sync_active(true);
    let deltas: Vec<_> = outbox.into_iter().map(|r| r.op).collect();
    db_b.apply_sync_result(None, &deltas, false, &[], 3, false).unwrap();
    let peer_lib = db_b.list_library(None, "", 0).unwrap();
    assert_eq!(peer_lib.len(), 1);
    assert_eq!(peer_lib[0].source_id, 200);
    let peer_chs = db_b.list_chapters(peer_lib[0].id).unwrap();
    assert_eq!(peer_chs.iter().filter(|c| c.read).count(), 10, "Peer B must upsert all 10 migrated read chapter marks");
}

#[test]
fn live_sync_coalesces_progress_flushes_during_busy_sync_and_mirrors_updates_and_migrations() {
    let dir_a = temp_dir_for("live_a");
    let dir_b = temp_dir_for("live_b");
    let srv = FakeSyncServer::new(None);
    let mut worker_a = WorkerStateRef::default();
    let mut worker_b = WorkerStateRef::default();

    let configure = |dir: &PathBuf, worker: &mut WorkerStateRef| -> (MangaDb, AppState) {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        st.load_from_db(&db);
        st.on_prompt_result(PROMPT_SYNC_URL, "https://sync.example.com".into(), &db);
        st.on_prompt_result(PROMPT_SYNC_PASSPHRASE, "super-secret-passphrase-123".into(), &db);
        pump_cmds(&mut st, &db, dir, worker, &srv);
        st.sync_startup_done = true;
        (db, st)
    };
    let (db_a, mut st_a) = configure(&dir_a, &mut worker_a);
    let (db_b, mut st_b) = configure(&dir_b, &mut worker_b);

    // 1. Seed a title on Device A and sync both devices.
    let m = db_a.upsert_manga(&sample_manga(100, "/hd/s1", "Hiperdex Series", 0)).unwrap();
    db_a.set_in_library(m.id, true, 0).unwrap();
    let init_chs = vec![sample_chapter("/hd/s1/c1", "Chapter 1", 1.0)];
    db_a.refresh_chapters(m.id, &init_chs, 100_000).unwrap();
    st_a.trigger_sync(&db_a, false, false);
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut worker_a, &srv);
    st_b.trigger_sync(&db_b, false, false);
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut worker_b, &srv);
    assert_eq!(st_b.migrate_sources().len(), 1);
    assert_eq!(st_b.migrate_sources()[0].source_id, 100);

    // 2. Coalescing: 15 rapid page turns on the same chapter produce ONLY 1 outbox op.
    let ch1 = db_a.list_chapters(m.id).unwrap()[0].id;
    for page in 1..=15 {
        db_a.update_chapter_progress(ch1, m.id, page, 20, page == 15, 200_000 + page as i64, true).unwrap();
    }
    assert_eq!(db_a.sync_pending_count(), 1, "15 rapid progress ticks on one chapter must coalesce to 1 outbox op");

    // 3. Library Update discovers 2 genuinely new chapters -> queued with date_fetch > 0.
    let now_upd = crate::db_sync::now_ms();
    let mut c3 = sample_chapter("/hd/s1/c3", "Chapter 3", 3.0);
    c3.date_upload = now_upd;
    let mut c2 = sample_chapter("/hd/s1/c2", "Chapter 2", 2.0);
    c2.date_upload = now_upd;
    let refreshed_chs = vec![c3, c2, sample_chapter("/hd/s1/c1", "Chapter 1", 1.0)];
    let added = db_a.refresh_chapters(m.id, &refreshed_chs, now_upd).unwrap();
    assert_eq!(added, 2);

    // 4. Simulate an in-flight pull-only sync (`sync_busy = true`, `acked_outbox_ids = []`) while
    //    `maybe_auto_sync` is called: finishing the in-flight pull MUST auto-rerun and flush all queued ops!
    st_a.sync_busy = true;
    st_a.maybe_auto_sync(&db_a);
    assert!(st_a.sync_rerun_after, "maybe_auto_sync during sync_busy must arm sync_rerun_after");
    st_a.on_sync_event(
        Event::Synced {
            ok: true,
            manual: false,
            is_restore: false,
            head_seq: db_a.sync_head_seq(),
            acked_outbox_ids: vec![],
            uploaded_snapshot: false,
            snapshot: None,
            deltas: vec![],
            synced_at_ms: now_upd,
            error: None,
            long_poll: false,
        },
        &db_a,
    );
    assert!(st_a.sync_busy, "completion of in-flight pull must immediately launch follow-up push");
    pump_cmds(&mut st_a, &db_a, &dir_a, &mut worker_a, &srv);
    assert_eq!(db_a.sync_pending_count(), 0, "all queued progress + update ops must be flushed");

    // 5. Device B foreground resume pulls updates + history live and refreshes Updates tab + needs_redraw!
    st_b.sync_last_auto_ms = 0;
    st_b.needs_redraw = false;
    assert!(st_b.on_app_foreground(now_upd as u64 + 10_000, &db_b));
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut worker_b, &srv);
    assert!(st_b.needs_redraw, "Device B must redraw when remote updates & history arrive");
    assert_eq!(st_b.updates.len(), 2, "Device B Updates tab must immediately show the 2 newly discovered chapters");
    assert_eq!(st_b.history.len(), 1, "Device B History tab must immediately show the synced reading history");

    // 6. No-op foreground live poll leaves needs_redraw = false (zero GPU redraws when nothing changed).
    st_b.needs_redraw = false;
    st_b.sync_last_auto_ms = now_upd as u64;
    assert!(st_b.tick_auto_sync(now_upd as u64 + 20_000, &db_b));
    pump_cmds(&mut st_b, &db_b, &dir_b, &mut worker_b, &srv);
    assert!(!st_b.needs_redraw, "no-op foreground sync poll must NOT trigger GPU redraw");

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}

#[test]
fn sync_background_stops_watch_adaptive_intervals_and_cf_index_parity() {
    let db = MangaDb::open_in_memory().unwrap();
    let mut st = AppState::new(1.0);
    st.settings.sync_url = "https://sync.example".into();
    st.settings.sync_auto = true;
    st.sync_passphrase_set = true;
    st.sync_startup_done = true;
    st.sync_long_poll = true;

    // 1. Long-poll watcher suppresses UI timer wakeups completely.
    st.sync_update_watch(&db);
    assert!(st.sync_watching);
    assert!(st.auto_sync_wake_ms().is_none(), "active long-poll must not wake UI timer");
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Sync(holo_sync_client::Job::WatchStart { .. }))));

    // 2. Backgrounding clears wake timer and emits WatchStop immediately.
    st.on_app_background();
    assert!(!st.sync_foreground);
    assert!(!st.sync_watching);
    assert!(st.auto_sync_wake_ms().is_none());
    assert!(st.take_cmds().iter().any(|c| matches!(c, AppCmd::Sync(holo_sync_client::Job::WatchStop))));

    // 3. Stateless server adaptive polling: 5s -> 15s -> 30s.
    st.sync_foreground = true;
    st.sync_long_poll = false;
    st.sync_last_change_ms = 100_000;
    assert_eq!(st.foreground_sync_interval_ms(110_000), 5_000);
    assert_eq!(st.foreground_sync_interval_ms(200_000), 15_000);
    assert_eq!(st.foreground_sync_interval_ms(500_000), 30_000);

    // 4. upsert_source_names_batch is idempotent.
    db.upsert_source_names_batch(&[(10, "MangaDex"), (20, "Weeb Central")]).unwrap();
    db.upsert_source_names_batch(&[(10, "MangaDex"), (20, "Weeb Central"), (30, "Toonily")]).unwrap();
    let names = db.list_source_names();
    assert_eq!(names.get(&10).map(String::as_str), Some("MangaDex"));
    assert_eq!(names.get(&30).map(String::as_str), Some("Toonily"));

    // 5. O(1) Cloudflare repo index matches full scan behavior.
    st.sources.push(SourceInfo { id: 55, name: "CF Site".into(), pkg_name: "pkg.cf".into(), base_url: "https://cf.example".into(), ..Default::default() });
    st.repo_extensions.push(RepoExtension { name: "CF Site".into(), pkg: "pkg.cf".into(), source_ids: vec![55], cloudflare: true, ..Default::default() });
    assert!(st.source_is_cloudflare_at(&st.sources[0], 0)); // fallback before rebuild
    st.rebuild_cf_repo_index();
    assert_eq!(st.cf_repo_indexed_len, st.repo_extensions.len());
    assert!(st.source_is_cloudflare_at(&st.sources[0], 0)); // O(1) hit
    assert!(st.ext_is_cloudflare_at(&st.repo_extensions[0], 0));
}
