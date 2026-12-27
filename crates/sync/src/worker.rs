//! Lazy non-blocking background worker for E2EE crypto + HTTP sync.
//! Spawns a thread only when a sync job is first dispatched; when sync is unconfigured it does zero work.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::crypto::{
    VaultKeys, access_key_path, derive_vault_keys, open_delta_json, open_snapshot_json,
    passphrase_path, read_secret, save_secret, seal_delta_json, seal_snapshot_json, secret_exists,
};
use crate::http::{Transport, UreqTransport};
use crate::lan::{LanReceiver, LanSyncSettings, LanTransferPayload, send_lan_transfer};
use crate::proto::{
    Event, Job, OutboxRow, PushDeltaWire, PushSnapshotWire, PushSyncRequest, SnapshotPayload,
    SyncConfig, SyncOp, SyncResponseWire,
};

pub struct Lazy {
    data_dir: PathBuf,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
    tx: Mutex<Option<Sender<Job>>>,
    lan_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl Drop for Lazy {
    fn drop(&mut self) {
        if let Some(cancel) = self.lan_cancel.lock().unwrap_or_else(|p| p.into_inner()).take() {
            cancel.store(true, Ordering::SeqCst);
        }
    }
}

impl Lazy {
    pub fn new(data_dir: PathBuf, emit: Arc<dyn Fn(Event) + Send + Sync>) -> Self {
        Self { data_dir, emit, tx: Mutex::new(None), lan_cancel: Arc::new(Mutex::new(None)) }
    }

    pub fn send(&self, job: Job) {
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
                run_worker(data_dir, rx, emit, Arc::new(UreqTransport::new()), lan_cancel)
            })
            .is_ok()
        {
            let _ = tx.send(job);
            *guard = Some(tx);
        }
    }
}

#[derive(Default)]
struct WorkerState {
    cached_passphrase: Option<(String, VaultKeys)>,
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
            emit(secrets_status(data_dir));
        }
        Job::ProbeSecrets => emit(secrets_status(data_dir)),
        Job::CheckHealth { config, manual } => {
            let url = config.normalized_url();
            let res = transport.health(&url);
            match res {
                Ok(h) => {
                    let msg = if h.backend.is_empty() {
                        "Connected to holo-sync".into()
                    } else {
                        format!("Connected ({})", h.backend)
                    };
                    emit(Event::HealthChecked { ok: true, manual, message: msg });
                }
                Err(err) => {
                    emit(Event::HealthChecked { ok: false, manual, message: err });
                }
            }
        }
        Job::Sync { config, since, outbox, snapshot, manual } => {
            let ev = run_sync(data_dir, &mut state.0, transport, &config, since, outbox, snapshot, manual, false);
            emit(ev);
        }
        Job::Restore { config } => {
            let ev = run_sync(data_dir, &mut state.0, transport, &config, 0, Vec::new(), None, true, true);
            emit(ev);
        }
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
    };

    let url = config.normalized_url();
    if url.is_empty() {
        return fail("Sync server address is not set".into());
    }
    let keys = match state.keys_for(data_dir) {
        Ok(k) => k,
        Err(e) => return fail(e),
    };
    let access_key = read_secret(&access_key_path(data_dir));

    if is_restore || (outbox.is_empty() && snapshot.is_none()) {
        let wire = match transport.pull(&url, &keys, access_key.as_deref(), since, &config.device_id) {
            Ok(w) => w,
            Err(e) => return fail(e),
        };
        if is_restore && wire.snapshot.is_none() && wire.deltas.is_empty() {
            return fail("Remote vault has no backup yet".into());
        }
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

    let req = PushSyncRequest {
        device_id: config.device_id.clone(),
        since,
        deltas: wire_deltas,
        snapshot: wire_snap,
    };
    let wire = match transport.push(&url, &keys, access_key.as_deref(), &req) {
        Ok(w) => w,
        Err(e) => return fail(e),
    };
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
        },
        Err(e) => fail(e),
    }
}
