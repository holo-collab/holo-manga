//! Lazy non-blocking background worker for E2EE crypto + HTTP sync.
//! Spawns a thread only when a sync job is first dispatched; when sync is unconfigured it does zero work.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::crypto::{
    VaultKeys, access_key_path, derive_vault_keys, open_delta_json, open_snapshot_json,
    passphrase_path, read_secret, save_secret, seal_delta_json, seal_snapshot_json, secret_exists,
};
use crate::http::{EffectiveEndpoint, Transport, UreqTransport};
use crate::lan::{LanReceiver, LanSyncSettings, LanTransferPayload, send_lan_transfer};
use crate::proto::{
    CacheCapabilitiesWire, Event, Job, OutboxRow, PushDeltaWire, PushSnapshotWire, PushSyncRequest,
    SetupVerifyReport, SnapshotPayload, SyncConfig, SyncOp, SyncResponseWire,
};

struct WatchControl {
    active: AtomicBool,
    running: AtomicBool,
    target: Mutex<Option<(SyncConfig, i64)>>,
}

impl WatchControl {
    fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            running: AtomicBool::new(false),
            target: Mutex::new(None),
        }
    }
}

fn set_bg_thread_qos() {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        unsafe extern "C" { fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32; }
        unsafe { let _ = pthread_set_qos_class_self_np(0x09, 0); }
    }
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" { fn setpriority(which: i32, who: u32, prio: i32) -> i32; }
        unsafe { let _ = setpriority(0, 0, 10); }
    }
    #[cfg(windows)]
    {
        unsafe extern "system" { fn GetCurrentThread() -> isize; fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32; }
        unsafe { let _ = SetThreadPriority(GetCurrentThread(), -1); }
    }
}

pub struct Lazy {
    data_dir: PathBuf,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
    tx: Mutex<Option<Sender<Job>>>,
    lan_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    watch: Arc<WatchControl>,
}

impl Drop for Lazy {
    fn drop(&mut self) {
        self.watch.active.store(false, Ordering::Release);
        if let Some(cancel) = self.lan_cancel.lock().unwrap_or_else(|p| p.into_inner()).take() {
            cancel.store(true, Ordering::SeqCst);
        }
    }
}

impl Lazy {
    pub fn new(data_dir: PathBuf, emit: Arc<dyn Fn(Event) + Send + Sync>) -> Self {
        Self {
            data_dir,
            emit,
            tx: Mutex::new(None),
            lan_cancel: Arc::new(Mutex::new(None)),
            watch: Arc::new(WatchControl::new()),
        }
    }

    pub fn send(&self, job: Job) {
        match job {
            Job::WatchStop => {
                self.watch.active.store(false, Ordering::Release);
                return;
            }
            Job::WatchStart { config, since } => {
                {
                    let mut t = self.watch.target.lock().unwrap_or_else(|p| p.into_inner());
                    *t = Some((config, since));
                }
                self.watch.active.store(true, Ordering::Release);
                if self.watch.running.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                    let data_dir = self.data_dir.clone();
                    let emit = Arc::clone(&self.emit);
                    let watch = Arc::clone(&self.watch);
                    if std::thread::Builder::new()
                        .name("holo-sync-watch".into())
                        .spawn(move || {
                            set_bg_thread_qos();
                            run_watch_loop(data_dir, emit, watch);
                        })
                        .is_err()
                    {
                        self.watch.running.store(false, Ordering::Release);
                    }
                }
                return;
            }
            Job::SetPassphrase(_) | Job::SetAccessKey(_) => {
                // Force watcher to stop so next WatchStart picks up fresh credentials.
                self.watch.active.store(false, Ordering::Release);
            }
            _ => {}
        }
        let mut guard = self.tx.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(tx) = guard.as_ref()
            && tx.send(job.clone()).is_ok()
        {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let data_dir = self.data_dir.clone();
        let emit = Arc::clone(&self.emit);
        let lan_cancel = Arc::clone(&self.lan_cancel);
        if std::thread::Builder::new()
            .name("holo-sync".into())
            .spawn(move || {
                set_bg_thread_qos();
                run_worker(data_dir, rx, emit, Arc::new(UreqTransport::new()), lan_cancel)
            })
            .is_ok()
        {
            let _ = tx.send(job);
            *guard = Some(tx);
        }
    }
}

struct RunningGuard(Arc<WatchControl>);
impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Release);
    }
}

fn run_watch_loop(
    data_dir: PathBuf,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
    watch: Arc<WatchControl>,
) {
    let _guard = RunningGuard(Arc::clone(&watch));
    let transport = UreqTransport::new();
    let mut state = WorkerState::default();
    while watch.active.load(Ordering::Acquire) {
        let Some((config, since)) = watch.target.lock().unwrap_or_else(|p| p.into_inner()).clone() else {
            break;
        };
        let primary = config.normalized_url();
        let lan = config.normalized_lan_url();
        state.endpoint.update(&primary, &lan);
        let candidates = state.endpoint.candidates();
        if candidates.is_empty() {
            break;
        }
        let Ok(keys) = state.keys_for(&data_dir) else {
            break;
        };
        let access_key = state.access_key_for(&data_dir);
        let mut got = None;
        let t0 = Instant::now();
        for (url, is_lan) in candidates {
            if !watch.active.load(Ordering::Acquire) {
                return;
            }
            match transport.pull_wait_on(&url, &keys, access_key.as_deref(), since, &config.device_id, 25, is_lan) {
                Ok(w) => {
                    if is_lan {
                        state.endpoint.mark_lan_up();
                    }
                    got = Some(w);
                    break;
                }
                Err(e) => {
                    if is_lan && (e.contains("reach") || e.contains("timed out")) {
                        state.endpoint.mark_lan_down();
                        continue;
                    }
                    break;
                }
            }
        }
        if !watch.active.load(Ordering::Acquire) {
            return;
        }
        let Some(wire) = got else {
            // Back off cleanly for 15 s in 500 ms slices so WatchStop exits promptly.
            for _ in 0..30 {
                if !watch.active.load(Ordering::Acquire) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            continue;
        };
        let wire_long_poll = wire.long_poll;
        let has_changes = wire.head_seq > since || wire.snapshot.is_some() || !wire.deltas.is_empty();
        if has_changes {
            if let Ok((snap, deltas, head_seq)) = decode_wire(&keys, wire) {
                {
                    let mut t = watch.target.lock().unwrap_or_else(|p| p.into_inner());
                    if let Some((_, cur_since)) = t.as_mut() {
                        *cur_since = (*cur_since).max(head_seq);
                    }
                }
                emit(Event::Synced {
                    ok: true,
                    manual: false,
                    is_restore: false,
                    head_seq,
                    acked_outbox_ids: Vec::new(),
                    uploaded_snapshot: false,
                    snapshot: snap,
                    deltas,
                    synced_at_ms: now_ms(),
                    error: None,
                    long_poll: wire_long_poll,
                });
            }
            if !wire_long_poll {
                break;
            }
        } else if !wire_long_poll || t0.elapsed() < Duration::from_secs(2) {
            // Server does not hold long-poll requests open: exit cleanly so adaptive polling takes over.
            break;
        }
    }
}

#[derive(Default)]
struct WorkerState {
    cached_passphrase: Option<(String, VaultKeys)>,
    cached_access_key: Option<Option<String>>,
    endpoint: EffectiveEndpoint,
}

impl WorkerState {
    fn keys_for(&mut self, data_dir: &PathBuf) -> Result<VaultKeys, String> {
        let pass = read_secret(&passphrase_path(data_dir))
            .ok_or_else(|| "Sync passphrase is not set".to_string())?;
        if let Some((prev, keys)) = &self.cached_passphrase
            && prev == &pass
        {
            return Ok(keys.clone());
        }
        let derived = derive_vault_keys(&pass)?;
        self.cached_passphrase = Some((pass, derived.clone()));
        Ok(derived)
    }

    fn access_key_for(&mut self, data_dir: &PathBuf) -> Option<String> {
        if let Some(ref cached) = self.cached_access_key {
            return cached.clone();
        }
        let loaded = read_secret(&access_key_path(data_dir));
        self.cached_access_key = Some(loaded.clone());
        loaded
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn stop_lan_receiver(lan_cancel: &Mutex<Option<Arc<AtomicBool>>>) {
    if let Some(cancel) = lan_cancel.lock().unwrap_or_else(|p| p.into_inner()).take() {
        cancel.store(true, Ordering::SeqCst);
    }
}

fn run_worker(
    data_dir: PathBuf,
    rx: mpsc::Receiver<Job>,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
    transport: Arc<dyn Transport>,
    lan_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
) {
    let mut state = WorkerStateRef::default();
    loop {
        match rx.recv_timeout(Duration::from_secs(120)) {
            Ok(Job::LanReceiveStart) => {
                stop_lan_receiver(&lan_cancel);
                match LanReceiver::start(Arc::clone(&emit)) {
                    Ok((info, recv)) => {
                        *lan_cancel.lock().unwrap_or_else(|p| p.into_inner()) = Some(recv.cancel_handle());
                        emit(Event::LanReceiveReady(info));
                    }
                    Err(e) => emit(Event::LanReceiveError(e)),
                }
            }
            Ok(Job::LanReceiveStop) => {
                stop_lan_receiver(&lan_cancel);
                emit(Event::LanReceiveStopped);
            }
            Ok(job) => handle_job(&data_dir, &mut state, job, transport.as_ref(), &*emit),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

pub fn handle_job(
    data_dir: &PathBuf,
    state: &mut WorkerStateRef,
    job: Job,
    transport: &dyn Transport,
    emit: &dyn Fn(Event),
) {
    match job {
        Job::SetPassphrase(secret) => {
            let _ = save_secret(&passphrase_path(data_dir), &secret.0);
            state.0.cached_passphrase = None;
            emit(secrets_status(data_dir));
        }
        Job::SetAccessKey(secret) => {
            let _ = save_secret(&access_key_path(data_dir), &secret.0);
            state.0.cached_access_key = None;
            emit(secrets_status(data_dir));
        }
        Job::ProbeSecrets => emit(secrets_status(data_dir)),
        Job::CheckHealth { config, manual } => {
            let report = run_verify(data_dir, &mut state.0, transport, &config, manual);
            let ok = report.ok;
            let message = report.message.clone();
            emit(Event::SetupVerified(report));
            emit(Event::HealthChecked { ok, manual, message });
        }
        Job::VerifySetup { config, manual } => {
            let report = run_verify(data_dir, &mut state.0, transport, &config, manual);
            emit(Event::SetupVerified(report));
        }
        Job::Sync { config, since, outbox, snapshot, manual } => {
            let ev = run_sync(data_dir, &mut state.0, transport, &config, since, outbox, snapshot, manual, false);
            emit(ev);
        }
        Job::Restore { config } => {
            let ev = run_sync(data_dir, &mut state.0, transport, &config, 0, Vec::new(), None, true, true);
            emit(ev);
        }
        Job::WatchStart { .. } | Job::WatchStop => {}
        Job::LanReceiveStart => emit(Event::LanReceiveError("Pairing listener must start on worker".into())),
        Job::LanReceiveStop => emit(Event::LanReceiveStopped),
        Job::LanSend {
            code,
            include_private,
            include_sync_config,
            sync_url,
            sync_auto,
            sync_include_private,
            device_name,
            snapshot,
            needed_source_ids,
        } => {
            let sync_settings = if include_sync_config && !sync_url.trim().is_empty() {
                Some(LanSyncSettings {
                    sync_url: sync_url.trim().trim_end_matches('/').to_string(),
                    passphrase: read_secret(&passphrase_path(data_dir)),
                    access_key: read_secret(&access_key_path(data_dir)),
                    include_private: sync_include_private,
                    auto_sync: sync_auto,
                })
            } else {
                None
            };
            let payload = LanTransferPayload {
                version: 1,
                created_ms: now_ms(),
                device_name,
                include_private,
                snapshot,
                needed_source_ids,
                sync_settings,
            };
            let ev = match send_lan_transfer(&code, &payload) {
                Ok(message) => Event::LanSent { ok: true, message },
                Err(message) => Event::LanSent { ok: false, message },
            };
            emit(ev);
        }
    }
}

/// Public wrapper so tests can drive `handle_job` synchronously without spawning threads.
#[derive(Default)]
pub struct WorkerStateRef(WorkerState);

fn secrets_status(data_dir: &PathBuf) -> Event {
    Event::SecretsStatus {
        passphrase_set: secret_exists(&passphrase_path(data_dir)),
        access_key_set: secret_exists(&access_key_path(data_dir)),
    }
}

fn decode_wire(keys: &VaultKeys, wire: SyncResponseWire) -> Result<(Option<(i64, SnapshotPayload)>, Vec<SyncOp>, i64), String> {
    let snapshot = match wire.snapshot {
        Some(s) => {
            let payload: SnapshotPayload = open_snapshot_json(keys, &s.cipher_b64)?;
            Some((s.seq, payload))
        }
        None => None,
    };
    let mut deltas = Vec::with_capacity(wire.deltas.len());
    for d in wire.deltas {
        let op: SyncOp = open_delta_json(keys, &d.cipher_b64)?;
        deltas.push(op);
    }
    Ok((snapshot, deltas, wire.head_seq))
}

fn run_verify(
    data_dir: &PathBuf,
    state: &mut WorkerState,
    transport: &dyn Transport,
    config: &SyncConfig,
    manual: bool,
) -> SetupVerifyReport {
    let primary = config.normalized_url();
    let lan = config.normalized_lan_url();
    state.endpoint.update(&primary, &lan);
    if manual {
        state.endpoint.reset_lan_cooldown();
    }
    let candidates = state.endpoint.candidates();
    if candidates.is_empty() {
        return SetupVerifyReport {
            manual,
            message: "Enter a server address first".into(),
            ..SetupVerifyReport::default()
        };
    }

    let mut chosen: Option<(String, bool, crate::proto::HealthResponseWire)> = None;
    let mut last_err = String::new();
    for (url, is_lan) in candidates {
        match transport.health_on(&url, is_lan) {
            Ok(h) => {
                if is_lan {
                    state.endpoint.mark_lan_up();
                }
                chosen = Some((url, is_lan, h));
                break;
            }
            Err(e) => {
                if is_lan {
                    state.endpoint.mark_lan_down();
                }
                last_err = e;
            }
        }
    }
    let Some((active_url, via_lan, health)) = chosen else {
        return SetupVerifyReport {
            manual,
            message: if last_err.is_empty() {
                "Could not reach sync server".into()
            } else {
                last_err
            },
            ..SetupVerifyReport::default()
        };
    };

    let eff_cache = health.effective_cache();
    let access_key = state.access_key_for(data_dir);
    let keys = if secret_exists(&passphrase_path(data_dir)) {
        state.keys_for(data_dir).ok()
    } else {
        None
    };

    // Call authenticated /v1/verify when available, falling back cleanly for older servers.
    let v_res = transport.verify_on(&active_url, keys.as_ref(), access_key.as_deref(), via_lan);
    match v_res {
        Ok(v) => {
            let eff_enabled = eff_cache.enabled;
            let cache = if v.cache.enabled || v.cache.backend != "none" {
                v.cache
            } else {
                eff_cache
            };
            let vault_status = if v.vault_status.is_empty() {
                if keys.is_none() { "missing_passphrase".into() } else { "ready".into() }
            } else {
                v.vault_status
            };
            let ok = v.ok
                && v.access_key_ok
                && matches!(vault_status.as_str(), "ready" | "new_vault");
            let msg = if !v.access_key_ok && v.access_key_required {
                if access_key.is_none() {
                    "Server access key required".into()
                } else {
                    "Invalid server access key".into()
                }
            } else {
                match vault_status.as_str() {
                    "missing_passphrase" => "Reachable — set Sync passphrase to finish setup".into(),
                    "wrong_passphrase" => "Wrong sync passphrase for this vault".into(),
                    "new_vault_disabled" => "Server disabled new vault creation".into(),
                    "new_vault" | "ready" => {
                        let via = if via_lan { " · LAN" } else { "" };
                        let cache_note = if cache.enabled {
                            if v.cache_status == "error" {
                                format!(" · {} cache error", cache_label(&cache.backend))
                            } else {
                                format!(" · {} cache ready", cache_label(&cache.backend))
                            }
                        } else {
                            " · sync only".into()
                        };
                        format!("Setup complete ({}{via}){cache_note}", v.backend)
                    }
                    _ => format!("Connected ({})", health.backend),
                }
            };
            SetupVerifyReport {
                ok,
                manual,
                via_lan,
                active_url,
                backend: if v.backend.is_empty() { health.backend } else { v.backend },
                access_key_required: v.access_key_required || health.access_key_required,
                access_key_ok: v.access_key_ok,
                vault_status,
                head_seq: v.head_seq,
                cache,
                cache_status: if v.cache_status.is_empty() {
                    if eff_enabled { "ready".into() } else { "disabled".into() }
                } else {
                    v.cache_status
                },
                cache_error: v.cache_error,
                episodes_remote: v.episodes_remote || health.episodes_remote,
                long_poll: v.long_poll || health.long_poll,
                message: msg,
            }
        }
        Err(ref e) if e == "VERIFY_UNSUPPORTED" => {
            // Older server without /v1/verify: probe auth via GET /v1/sync?since=0 when passphrase exists.
            let mut access_key_ok = !health.access_key_required || access_key.is_some();
            let mut vault_status = if keys.is_none() {
                "missing_passphrase".to_string()
            } else {
                "ready".to_string()
            };
            let mut head_seq = 0i64;
            let mut ok = keys.is_some();
            let mut msg = if health.backend.is_empty() {
                "Connected to holo-sync".into()
            } else {
                format!("Connected ({})", health.backend)
            };
            if let Some(ref k) = keys {
                match transport.pull_on(&active_url, k, access_key.as_deref(), 0, &config.device_id, via_lan) {
                    Ok(w) => {
                        head_seq = w.head_seq;
                        vault_status = if w.head_seq > 0 || w.snapshot.is_some() {
                            "ready".into()
                        } else {
                            "new_vault".into()
                        };
                        access_key_ok = true;
                        ok = true;
                    }
                    Err(err) => {
                        ok = false;
                        if err.contains("access key") {
                            access_key_ok = false;
                            vault_status = "access_key_invalid".into();
                        } else if err.contains("passphrase") || err.contains("unauthorized") {
                            vault_status = "wrong_passphrase".into();
                        }
                        msg = err;
                    }
                }
            }
            SetupVerifyReport {
                ok,
                manual,
                via_lan,
                active_url,
                backend: health.backend,
                access_key_required: health.access_key_required,
                access_key_ok,
                vault_status,
                head_seq,
                cache_status: if eff_cache.enabled { "ready".into() } else { "disabled".into() },
                cache_error: String::new(),
                cache: eff_cache,
                episodes_remote: health.episodes_remote,
                long_poll: health.long_poll,
                message: msg,
            }
        }
        Err(e) => SetupVerifyReport {
            ok: false,
            manual,
            via_lan,
            active_url,
            backend: health.backend,
            access_key_required: health.access_key_required,
            cache: CacheCapabilitiesWire::default(),
            message: e,
            ..SetupVerifyReport::default()
        },
    }
}

fn cache_label(backend: &str) -> &'static str {
    match backend {
        "r2" => "R2",
        "s3" => "S3",
        "disk" => "NAS disk",
        _ => "no",
    }
}

#[allow(clippy::too_many_arguments)]
fn run_sync(
    data_dir: &PathBuf,
    state: &mut WorkerState,
    transport: &dyn Transport,
    config: &SyncConfig,
    since: i64,
    outbox: Vec<OutboxRow>,
    snapshot: Option<SnapshotPayload>,
    manual: bool,
    is_restore: bool,
) -> Event {
    let fail = |err: String| Event::Synced {
        ok: false,
        manual,
        is_restore,
        head_seq: since,
        acked_outbox_ids: Vec::new(),
        uploaded_snapshot: false,
        snapshot: None,
        deltas: Vec::new(),
        synced_at_ms: now_ms(),
        error: Some(err),
        long_poll: false,
    };

    let primary = config.normalized_url();
    let lan = config.normalized_lan_url();
    state.endpoint.update(&primary, &lan);
    let candidates = state.endpoint.candidates();
    if candidates.is_empty() {
        return fail("Sync server address is not set".into());
    }
    let keys = match state.keys_for(data_dir) {
        Ok(k) => k,
        Err(e) => return fail(e),
    };
    let access_key = state.access_key_for(data_dir);

    if is_restore || (outbox.is_empty() && snapshot.is_none()) {
        let mut last_err = String::new();
        let mut got = None;
        for (url, is_lan) in candidates {
            match transport.pull_on(&url, &keys, access_key.as_deref(), since, &config.device_id, is_lan) {
                Ok(w) => {
                    if is_lan {
                        state.endpoint.mark_lan_up();
                    }
                    got = Some(w);
                    break;
                }
                Err(e) => {
                    if is_lan && (e.contains("reach") || e.contains("timed out")) {
                        state.endpoint.mark_lan_down();
                        last_err = e;
                        continue;
                    }
                    return fail(e);
                }
            }
        }
        let wire = match got {
            Some(w) => w,
            None => return fail(last_err),
        };
        if is_restore && wire.snapshot.is_none() && wire.deltas.is_empty() {
            return fail("Remote vault has no backup yet".into());
        }
        let wire_long_poll = wire.long_poll;
        return match decode_wire(&keys, wire) {
            Ok((snap, deltas, head_seq)) => Event::Synced {
                ok: true,
                manual,
                is_restore,
                head_seq,
                acked_outbox_ids: Vec::new(),
                uploaded_snapshot: false,
                snapshot: snap,
                deltas,
                synced_at_ms: now_ms(),
                error: None,
                long_poll: wire_long_poll,
            },
            Err(e) => fail(e),
        };
    }

    let mut wire_deltas = Vec::with_capacity(outbox.len());
    let mut acked_ids = Vec::with_capacity(outbox.len());
    for row in &outbox {
        match seal_delta_json(&keys, &row.op) {
            Ok(cipher_b64) => {
                wire_deltas.push(PushDeltaWire {
                    client_id: row.client_id.clone(),
                    created_ms: row.created_ms,
                    cipher_b64,
                });
                acked_ids.push(row.id);
            }
            Err(e) => return fail(e),
        }
    }

    let uploaded_snapshot = snapshot.is_some();
    let wire_snap = match snapshot {
        Some(snap) => match seal_snapshot_json(&keys, &snap) {
            Ok(cipher_b64) => Some(PushSnapshotWire {
                created_ms: snap.created_ms,
                cipher_b64,
            }),
            Err(e) => return fail(e),
        },
        None => None,
    };

    // Never push a compacted snapshot blindly: another device may have already pushed
    // migrations/deletions or a newer snapshot we haven't merged yet (even when `since == 0`
    // on a fresh/relinked device). Check/push deltas first without a snapshot; only upload our
    // snapshot when the server confirms zero unseen remote changes. If remote changes exist,
    // return them first so the client merges before uploading a compacted snapshot on the
    // follow-up pass.
    if let Some(snap_to_send) = wire_snap {
        let mut last_err = String::new();
        let mut pre_got = None;
        let mut chosen_endpoint: Option<(String, bool)> = None;
        for (url, is_lan) in &candidates {
            let res = if wire_deltas.is_empty() {
                transport.pull_on(url, &keys, access_key.as_deref(), since, &config.device_id, *is_lan)
            } else {
                let pre_req = PushSyncRequest {
                    device_id: config.device_id.clone(),
                    since,
                    deltas: wire_deltas.clone(),
                    snapshot: None,
                };
                transport.push_on(url, &keys, access_key.as_deref(), &pre_req, *is_lan)
            };
            match res {
                Ok(w) => {
                    if *is_lan {
                        state.endpoint.mark_lan_up();
                    }
                    chosen_endpoint = Some((url.clone(), *is_lan));
                    pre_got = Some(w);
                    break;
                }
                Err(e) => {
                    if *is_lan && (e.contains("reach") || e.contains("timed out")) {
                        state.endpoint.mark_lan_down();
                        last_err = e;
                        continue;
                    }
                    return fail(e);
                }
            }
        }
        let pre_wire = match pre_got {
            Some(w) => w,
            None => return fail(last_err),
        };
        let pre_long_poll = pre_wire.long_poll;
        let (pre_snap, pre_deltas, mid_head_seq) = match decode_wire(&keys, pre_wire) {
            Ok(v) => v,
            Err(e) => return fail(e),
        };
        if pre_snap.is_some() || !pre_deltas.is_empty() {
            return Event::Synced {
                ok: true,
                manual,
                is_restore: false,
                head_seq: mid_head_seq,
                acked_outbox_ids: acked_ids,
                uploaded_snapshot: false,
                snapshot: pre_snap,
                deltas: pre_deltas,
                synced_at_ms: now_ms(),
                error: None,
                long_poll: pre_long_poll,
            };
        }
        let (url, is_lan) = chosen_endpoint.unwrap();
        let sent_cipher = snap_to_send.cipher_b64.clone();
        let snap_req = PushSyncRequest {
            device_id: config.device_id.clone(),
            since: mid_head_seq,
            deltas: Vec::new(),
            snapshot: Some(snap_to_send),
        };
        let wire = match transport.push_on(&url, &keys, access_key.as_deref(), &snap_req, is_lan) {
            Ok(w) => w,
            Err(e) => return fail(e),
        };
        // If another device raced our snapshot upload and the server returned its newer snapshot
        // instead of accepting ours, surface `uploaded_snapshot: false` so the client merges it.
        let server_returned_different_snap = wire
            .snapshot
            .as_ref()
            .is_some_and(|s| s.cipher_b64 != sent_cipher);
        let wire_long_poll = wire.long_poll;
        return match decode_wire(&keys, wire) {
            Ok((snap, deltas, head_seq)) => Event::Synced {
                ok: true,
                manual,
                is_restore: false,
                head_seq,
                acked_outbox_ids: acked_ids,
                uploaded_snapshot: !server_returned_different_snap,
                snapshot: snap,
                deltas,
                synced_at_ms: now_ms(),
                error: None,
                long_poll: wire_long_poll,
            },
            Err(e) => fail(e),
        };
    }

    let req = PushSyncRequest {
        device_id: config.device_id.clone(),
        since,
        deltas: wire_deltas,
        snapshot: None,
    };
    let mut last_err = String::new();
    let mut got = None;
    for (url, is_lan) in candidates {
        match transport.push_on(&url, &keys, access_key.as_deref(), &req, is_lan) {
            Ok(w) => {
                if is_lan {
                    state.endpoint.mark_lan_up();
                }
                got = Some(w);
                break;
            }
            Err(e) => {
                if is_lan && (e.contains("reach") || e.contains("timed out")) {
                    state.endpoint.mark_lan_down();
                    last_err = e;
                    continue;
                }
                return fail(e);
            }
        }
    }
    let wire = match got {
        Some(w) => w,
        None => return fail(last_err),
    };
    let wire_long_poll = wire.long_poll;
    match decode_wire(&keys, wire) {
        Ok((snap, deltas, head_seq)) => Event::Synced {
            ok: true,
            manual,
            is_restore: false,
            head_seq,
            acked_outbox_ids: acked_ids,
            uploaded_snapshot,
            snapshot: snap,
            deltas,
            synced_at_ms: now_ms(),
            error: None,
            long_poll: wire_long_poll,
        },
        Err(e) => fail(e),
    }
}
