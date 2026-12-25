//! UI state, layout, touch handling, and end-to-end session orchestration for
//! secure Bluetooth Low Energy (BLE) Nearby Transfer.

pub use holo_sync_client::BleTransport;
use holo_sync_client::{
    BlePeer, BleReceiverSession, BleSenderSession, BleSignal, BleStep, BleWifiEvent,
    BleWifiHandle, LanTransferPayload, NearbyLanEvent, NearbyLanHandle,
};
use manga_draw::Rect;

use crate::db::MangaDb;
use crate::ui::{glass_parts as gp, AppCmd, AppState, MainTab, Screen};

const MAX_VISIBLE_BLE_PEERS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BleModalMode {
    Send,
    Receive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BleNearbyPhase {
    Scanning,
    Advertising,
    Connecting {
        peer_name: String,
    },
    Verify {
        sas: String,
        peer_name: String,
        title_count: u32,
    },
    Transferring {
        peer_name: String,
        done_bytes: usize,
        total_bytes: usize,
        kbps: u32,
        transport: BleTransport,
    },
    DoneSend {
        titles: usize,
        peer_name: String,
        transport: BleTransport,
    },
    DoneReceive {
        titles: usize,
        history: usize,
        installing: usize,
        transport: BleTransport,
    },
    Error(String),
}

pub struct BleNearbyUiState {
    pub mode: BleModalMode,
    pub phase: BleNearbyPhase,
    pub device_name: String,
    pub peers: Vec<BlePeer>,
    pub selected_peer_name: String,
    pub mtu: usize,
    pub transport: BleTransport,
    pub(crate) using_lan_ctrl: bool,
    pub(crate) ctrl_disconnected: bool,
    pub(crate) transfer_start_ms: u64,
    pub(crate) pending_payload: Option<LanTransferPayload>,
    pub(crate) sender: Option<BleSenderSession>,
    pub(crate) receiver: Option<BleReceiverSession>,
    pub(crate) wifi_handle: Option<BleWifiHandle>,
    pub(crate) lan_handle: Option<NearbyLanHandle>,
}

impl std::fmt::Debug for BleNearbyUiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BleNearbyUiState")
            .field("mode", &self.mode)
            .field("phase", &self.phase)
            .field("device_name", &self.device_name)
            .field("peers", &self.peers)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct BleNearbyRects {
    pub panel: Rect,
    pub peer_rows: Vec<Rect>,
    /// Left / single cancel-or-decline button.
    pub secondary_btn: Rect,
    /// Optional right primary button (Accept / Open Library / Done).
    pub primary_btn: Option<Rect>,
}

impl AppState {
    pub(crate) fn local_ble_device_name(&self, db: &MangaDb) -> String {
        let stored = db.local_device_name();
        if !stored.trim().is_empty() {
            return stored.trim().chars().take(24).collect();
        }
        std::env::var("HOSTNAME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().chars().take(24).collect())
            .unwrap_or_else(|| "Holo Manga".into())
    }

    /// Opens Nearby Transfer (Send): prepares snapshot and starts simultaneous LAN + BLE discovery.
    pub fn open_ble_nearby_send(&mut self, db: &MangaDb) {
        let Some(payload) = self.build_local_transfer_payload(db) else {
            return;
        };
        let device_name = self.local_ble_device_name(db);
        let lan_handle = NearbyLanHandle::start_scan();
        self.ble_nearby = Some(BleNearbyUiState {
            mode: BleModalMode::Send,
            phase: BleNearbyPhase::Scanning,
            device_name,
            peers: Vec::new(),
            selected_peer_name: String::new(),
            mtu: 185,
            transport: BleTransport::Bluetooth,
            using_lan_ctrl: false,
            ctrl_disconnected: false,
            transfer_start_ms: 0,
            pending_payload: Some(payload),
            sender: None,
            receiver: None,
            wifi_handle: None,
            lan_handle,
        });
        self.cmds.push(AppCmd::BleStartScan);
        self.needs_redraw = true;
    }

    /// Opens Nearby Transfer (Receive): starts simultaneous LAN discovery + BLE Peripheral advertising.
    pub fn open_ble_nearby_receive(&mut self, db: &MangaDb) {
        let device_name = self.local_ble_device_name(db);
        let receiver = BleReceiverSession::new(&device_name, 185);
        let lan_handle = NearbyLanHandle::start_receive(device_name.clone());
        self.ble_nearby = Some(BleNearbyUiState {
            mode: BleModalMode::Receive,
            phase: BleNearbyPhase::Advertising,
            device_name: device_name.clone(),
            peers: Vec::new(),
            selected_peer_name: String::new(),
            mtu: 185,
            transport: BleTransport::Bluetooth,
            using_lan_ctrl: false,
            ctrl_disconnected: false,
            transfer_start_ms: 0,
            pending_payload: None,
            sender: None,
            receiver: Some(receiver),
            wifi_handle: None,
            lan_handle,
        });
        self.cmds.push(AppCmd::BleStartReceive { device_name });
        self.needs_redraw = true;
    }

    fn send_nearby_packets(&mut self, packets: Vec<Vec<u8>>) {
        if packets.is_empty() {
            return;
        }
        if let Some(b) = self.ble_nearby.as_ref()
            && b.using_lan_ctrl
            && let Some(lan) = b.lan_handle.as_ref()
        {
            lan.send_packets(packets);
            return;
        }
        self.cmds.push(AppCmd::BleSendPackets { packets });
    }

    /// Closes the Nearby Bluetooth modal and stops BLE radio activity cleanly.
    pub fn close_ble_nearby(&mut self, db: &MangaDb) {
        let Some(mut prev) = self.ble_nearby.take() else { return };
        let open_library = matches!(prev.phase, BleNearbyPhase::DoneReceive { .. });
        if !matches!(prev.phase, BleNearbyPhase::DoneSend { .. } | BleNearbyPhase::DoneReceive { .. } | BleNearbyPhase::Error(_)) {
            let tx = if let Some(s) = prev.sender.as_mut() {
                s.cancel().tx
            } else if let Some(r) = prev.receiver.as_mut() {
                r.decline().tx
            } else {
                Vec::new()
            };
            if !tx.is_empty() {
                if prev.using_lan_ctrl {
                    if let Some(lan) = prev.lan_handle.as_ref() {
                        lan.send_packets(tx);
                    }
                } else {
                    self.cmds.push(AppCmd::BleSendPackets { packets: tx });
                }
            }
        }
        drop(prev.lan_handle);
        drop(prev.wifi_handle);
        self.cmds.push(AppCmd::BleStop);
        if open_library {
            if matches!(self.screen, Screen::Setup(_)) {
                self.settings.setup_done = true;
                let _ = db.save_settings(&self.settings);
            }
            self.screen = Screen::Main(MainTab::Library);
            self.back_stack.clear();
            self.big.menu_origin = None;
            self.reload_library_after_marks(db);
        }
        self.needs_redraw = true;
    }

    /// Computes dialog geometry for the Nearby Bluetooth modal.
    pub fn ble_nearby_rects(&self) -> Option<BleNearbyRects> {
        let b = self.ble_nearby.as_ref()?;
        let d = self.density;
        let (x0, ww) = self.question_window();
        let pad = gp::DIALOG_PAD_DP * d;
        let w = (ww - 36.0 * d).clamp(260.0 * d, 400.0 * d);
        let btn_h = 44.0 * d;

        let content_h = match &b.phase {
            BleNearbyPhase::Scanning => {
                let rows = b.peers.len().clamp(1, MAX_VISIBLE_BLE_PEERS) as f32;
                72.0 * d + rows * 52.0 * d
            }
            BleNearbyPhase::Verify { .. } => 172.0 * d,
            BleNearbyPhase::Transferring { .. } => 116.0 * d,
            _ => 110.0 * d,
        };
        let h = (gp::DIALOG_TOP_DP * d + 28.0 * d + content_h + btn_h + 24.0 * d)
            .min(self.height - self.top_ins - self.bot_ins - 32.0 * d);
        let px = x0 + (ww - w) * 0.5;
        let py = self.top_ins + ((self.height - self.top_ins - self.bot_ins) - h) * 0.5;
        let panel = Rect::new(px, py, w, h);

        let mut peer_rows = Vec::new();
        if matches!(b.phase, BleNearbyPhase::Scanning) {
            let list_top = panel.y + gp::DIALOG_TOP_DP * d + 62.0 * d;
            let row_w = w - 2.0 * pad;
            let row_h = 46.0 * d;
            for i in 0..b.peers.len().min(MAX_VISIBLE_BLE_PEERS) {
                let y = list_top + i as f32 * 52.0 * d;
                if y + row_h <= panel.y + panel.h - btn_h - 20.0 * d {
                    peer_rows.push(Rect::new(px + pad, y, row_w, row_h));
                }
            }
        }

        let btn_y = panel.y + panel.h - btn_h - 16.0 * d;
        let has_two = b.mode == BleModalMode::Receive && matches!(b.phase, BleNearbyPhase::Verify { .. });
        let (secondary_btn, primary_btn) = if has_two {
            let gap = 10.0 * d;
            let bw = (w - 2.0 * pad - gap) * 0.5;
            (
                Rect::new(px + pad, btn_y, bw, btn_h),
                Some(Rect::new(px + pad + bw + gap, btn_y, bw, btn_h)),
            )
        } else {
            let full = Rect::new(px + pad, btn_y, w - 2.0 * pad, btn_h);
            match b.phase {
                BleNearbyPhase::DoneReceive { .. } | BleNearbyPhase::DoneSend { .. } => {
                    (Rect::new(0.0, 0.0, 0.0, 0.0), Some(full))
                }
                _ => (full, None),
            }
        };

        Some(BleNearbyRects { panel, peer_rows, secondary_btn, primary_btn })
    }

    pub fn ble_nearby_tap(&mut self, x: f32, y: f32, db: &MangaDb) -> bool {
        let Some(geo) = self.ble_nearby_rects() else { return false };

        // Tap a discovered peer in Send -> Scanning mode.
        for (i, r) in geo.peer_rows.iter().enumerate() {
            if r.contains(x, y) {
                if let Some(b) = self.ble_nearby.as_mut()
                    && matches!(b.phase, BleNearbyPhase::Scanning)
                    && let Some(peer) = b.peers.get(i).cloned()
                {
                    b.selected_peer_name = peer.name.clone();
                    b.phase = BleNearbyPhase::Connecting { peer_name: peer.name };
                    if peer.id.starts_with("lan:") {
                        b.using_lan_ctrl = true;
                        b.transport = BleTransport::Wifi;
                        b.lan_handle = NearbyLanHandle::connect(&peer.id);
                        if b.lan_handle.is_none() {
                            b.phase = BleNearbyPhase::Error("Invalid Wi-Fi peer address".into());
                        }
                        self.cmds.push(AppCmd::BleStop);
                    } else {
                        b.using_lan_ctrl = false;
                        b.lan_handle = None;
                        self.cmds.push(AppCmd::BleConnectPeer { peer_id: peer.id });
                    }
                    self.needs_redraw = true;
                }
                return true;
            }
        }

        if let Some(prim) = geo.primary_btn
            && prim.contains(x, y)
        {
            let is_verify_recv = self.ble_nearby.as_ref().is_some_and(|b| {
                b.mode == BleModalMode::Receive && matches!(b.phase, BleNearbyPhase::Verify { .. })
            });
            if is_verify_recv {
                self.ble_accept_receive();
            } else {
                self.close_ble_nearby(db);
            }
            return true;
        }

        if geo.secondary_btn.w > 0.0 && geo.secondary_btn.contains(x, y) {
            self.close_ble_nearby(db);
            return true;
        }

        // Swallow backdrop taps during active verification/transfer so users don't accidentally cancel.
        true
    }

    pub fn ble_accept_receive(&mut self) {
        let step = {
            let Some(b) = self.ble_nearby.as_mut() else { return };
            let Some(r) = b.receiver.as_mut() else { return };
            let peer_name = match &b.phase {
                BleNearbyPhase::Verify { peer_name, .. } => peer_name.clone(),
                _ => b.selected_peer_name.clone(),
            };
            let (step, wifi_handle) = r.accept_with_wifi();
            let transport = if wifi_handle.is_some() {
                BleTransport::Wifi
            } else {
                BleTransport::Bluetooth
            };
            b.transport = transport;
            b.wifi_handle = wifi_handle;
            b.phase = BleNearbyPhase::Transferring {
                peer_name,
                done_bytes: 0,
                total_bytes: 0,
                kbps: 0,
                transport,
            };
            b.transfer_start_ms = 0;
            step
        };
        if !step.tx.is_empty() {
            self.send_nearby_packets(step.tx);
        }
        self.needs_redraw = true;
    }

    pub fn on_ble_peer_found(&mut self, id: String, name: String, rssi: i32) {
        let Some(b) = self.ble_nearby.as_mut() else { return };
        if b.mode != BleModalMode::Send || !matches!(b.phase, BleNearbyPhase::Scanning) {
            return;
        }
        let clean_name = if name.trim().is_empty() { "Holo Manga".into() } else { name.trim().to_string() };
        if let Some(existing) = b.peers.iter_mut().find(|p| p.id == id) {
            existing.rssi = rssi;
            if existing.name == "Holo Manga" && clean_name != "Holo Manga" {
                existing.name = clean_name;
            }
        } else {
            b.peers.push(BlePeer { id, name: clean_name, rssi });
        }
        b.peers.sort_by(|a, b| b.rssi.cmp(&a.rssi));
        self.needs_redraw = true;
    }

    /// Called by the platform BLE shim (or LAN TCP connect) once the link is ready for HELLO_A/B.
    pub fn on_ble_connected(&mut self, mtu: usize) {
        let send_tx = {
            let Some(b) = self.ble_nearby.as_mut() else { return };
            b.mtu = mtu.max(23);
            if b.mode == BleModalMode::Send {
                let Some(payload) = b.pending_payload.take() else {
                    b.phase = BleNearbyPhase::Error("Transfer payload unavailable".into());
                    self.needs_redraw = true;
                    return;
                };
                match BleSenderSession::start(&b.device_name, payload, b.mtu) {
                    Ok((sess, step)) => {
                        b.sender = Some(sess);
                        step.tx
                    }
                    Err(e) => {
                        b.phase = BleNearbyPhase::Error(e);
                        self.cmds.push(AppCmd::BleStop);
                        self.needs_redraw = true;
                        return;
                    }
                }
            } else {
                if let Some(r) = b.receiver.as_mut() {
                    r.update_mtu(b.mtu);
                }
                Vec::new()
            }
        };
        if !send_tx.is_empty() {
            self.send_nearby_packets(send_tx);
        }
        self.needs_redraw = true;
    }

    pub fn on_ble_mtu_changed(&mut self, mtu: usize) {
        let Some(b) = self.ble_nearby.as_mut() else { return };
        b.mtu = mtu.max(23);
        if let Some(s) = b.sender.as_mut() {
            s.update_mtu(b.mtu);
        }
        if let Some(r) = b.receiver.as_mut() {
            r.update_mtu(b.mtu);
        }
    }

    /// Feeds one incoming BLE GATT packet from the platform shim into the Rust protocol engine.
    pub fn on_ble_rx(&mut self, pkt: &[u8], now_ms: u64, db: &MangaDb) {
        let step: BleStep = {
            let Some(b) = self.ble_nearby.as_mut() else { return };
            match b.mode {
                BleModalMode::Send => match b.sender.as_mut() {
                    Some(s) => {
                        let st = s.on_rx(pkt, now_ms);
                        if let Some(handle) = s.start_wifi_upgrade() {
                            b.wifi_handle = Some(handle);
                            b.transport = BleTransport::Wifi;
                            b.transfer_start_ms = now_ms;
                        }
                        st
                    }
                    None => return,
                },
                BleModalMode::Receive => match b.receiver.as_mut() {
                    Some(r) => {
                        let st = r.on_rx(pkt);
                        // If sender fell back to BLE data, switch transport indicator to Bluetooth and close Wi-Fi listener.
                        if matches!(st.signal, Some(BleSignal::Progress { .. } | BleSignal::Received(_)))
                            && b.wifi_handle.is_some()
                        {
                            b.wifi_handle = None;
                            b.transport = BleTransport::Bluetooth;
                            b.transfer_start_ms = now_ms;
                        }
                        st
                    }
                    None => return,
                },
            }
        };
        self.apply_ble_step(step, db);
    }

    pub fn on_ble_tick(&mut self, now_ms: u64, db: &MangaDb) {
        // 0. Drain encrypted Wi-Fi fast-path events FIRST so SentOverWifi / ReceivedOverWifi
        // always win if the peer closes the BLE/LAN control channel in the same tick.
        let mut wifi_events = Vec::new();
        if let Some(b) = self.ble_nearby.as_ref()
            && let Some(h) = b.wifi_handle.as_ref()
        {
            while let Some(ev) = h.try_recv() {
                wifi_events.push(ev);
            }
        }
        for ev in wifi_events {
            match ev {
                BleWifiEvent::Progress { done_bytes, total_bytes } => {
                    if let Some(b) = self.ble_nearby.as_mut() {
                        b.transport = BleTransport::Wifi;
                        if b.transfer_start_ms == 0 && now_ms > 0 {
                            b.transfer_start_ms = now_ms;
                        }
                        let elapsed_ms = now_ms.saturating_sub(b.transfer_start_ms).max(1);
                        let kbps = if done_bytes > 0 {
                            ((done_bytes as u64 * 1000) / (elapsed_ms * 1024)) as u32
                        } else {
                            0
                        };
                        let peer_name = b.selected_peer_name.clone();
                        b.phase = BleNearbyPhase::Transferring {
                            peer_name,
                            done_bytes,
                            total_bytes,
                            kbps,
                            transport: BleTransport::Wifi,
                        };
                        self.needs_redraw = true;
                    }
                }
                BleWifiEvent::SentOverWifi { titles, peer_name } => {
                    if let Some(b) = self.ble_nearby.as_mut() {
                        b.wifi_handle = None;
                        b.lan_handle = None;
                        b.transport = BleTransport::Wifi;
                        if let Some(s) = b.sender.as_mut() {
                            let _ = s.mark_sent_over_wifi();
                        }
                        b.phase = BleNearbyPhase::DoneSend {
                            titles,
                            peer_name: peer_name.clone(),
                            transport: BleTransport::Wifi,
                        };
                    }
                    self.toast(format!("Sent {titles} titles to {peer_name} over Wi-Fi"));
                    self.cmds.push(AppCmd::BleStop);
                    self.needs_redraw = true;
                }
                BleWifiEvent::ReceivedOverWifi(payload) => {
                    if let Some(b) = self.ble_nearby.as_mut() {
                        b.wifi_handle = None;
                        b.lan_handle = None;
                        b.transport = BleTransport::Wifi;
                        if let Some(r) = b.receiver.as_mut() {
                            r.mark_received_over_wifi();
                        }
                    }
                    match self.apply_incoming_transfer_payload(payload, db) {
                        Ok((titles, history, installing)) => {
                            if let Some(b) = self.ble_nearby.as_mut() {
                                b.phase = BleNearbyPhase::DoneReceive {
                                    titles,
                                    history,
                                    installing,
                                    transport: BleTransport::Wifi,
                                };
                            }
                        }
                        Err(e) => {
                            if let Some(b) = self.ble_nearby.as_mut() {
                                b.phase = BleNearbyPhase::Error(e);
                            }
                        }
                    }
                    self.cmds.push(AppCmd::BleStop);
                    self.needs_redraw = true;
                }
                BleWifiEvent::FallbackToBle => {
                    let ctrl_dead = self.ble_nearby.as_ref().is_some_and(|b| b.ctrl_disconnected);
                    if ctrl_dead {
                        if let Some(b) = self.ble_nearby.as_mut() {
                            b.wifi_handle = None;
                            b.lan_handle = None;
                            b.phase = BleNearbyPhase::Error("Nearby device disconnected".into());
                        }
                        self.cmds.push(AppCmd::BleStop);
                        self.needs_redraw = true;
                        continue;
                    }
                    let step = {
                        let Some(b) = self.ble_nearby.as_mut() else { continue };
                        b.wifi_handle = None;
                        b.transport = BleTransport::Bluetooth;
                        b.transfer_start_ms = now_ms;
                        b.sender.as_mut().map(|s| s.begin_ble_fallback(now_ms))
                    };
                    if let Some(st) = step {
                        self.apply_ble_step(st, db);
                    }
                }
            }
        }

        // 1. Drain zero-config LAN discovery / TCP control events (enables Desktop without Bluetooth!).
        let mut lan_events = Vec::new();
        if let Some(b) = self.ble_nearby.as_ref()
            && let Some(lan) = b.lan_handle.as_ref()
        {
            while let Some(ev) = lan.try_recv() {
                lan_events.push(ev);
            }
        }
        for ev in lan_events {
            match ev {
                NearbyLanEvent::PeerFound { id, name } => {
                    // RSSI = 0 places Wi-Fi LAN peers above BLE peers (negative dBm).
                    self.on_ble_peer_found(id, name, 0);
                }
                NearbyLanEvent::Connected => {
                    let is_recv_adv = self.ble_nearby.as_ref().is_some_and(|b| {
                        b.mode == BleModalMode::Receive && matches!(b.phase, BleNearbyPhase::Advertising)
                    });
                    if is_recv_adv {
                        if let Some(b) = self.ble_nearby.as_mut() {
                            b.using_lan_ctrl = true;
                            b.transport = BleTransport::Wifi;
                        }
                        self.cmds.push(AppCmd::BleStop);
                    }
                    self.on_ble_connected(512);
                }
                NearbyLanEvent::Rx(data) => {
                    self.on_ble_rx(&data, now_ms, db);
                }
                NearbyLanEvent::Error(msg) => {
                    if self.ble_nearby.as_ref().is_some_and(|b| b.using_lan_ctrl) {
                        self.on_ble_error(msg);
                    }
                }
                NearbyLanEvent::Disconnected => {
                    if self.ble_nearby.as_ref().is_some_and(|b| b.using_lan_ctrl) {
                        self.on_ble_disconnected();
                    }
                }
            }
        }

        // 2. Drive BLE retransmission timers when streaming over BLE GATT.
        let step = {
            let Some(b) = self.ble_nearby.as_mut() else { return };
            let Some(s) = b.sender.as_mut() else { return };
            s.tick(now_ms)
        };
        if !step.tx.is_empty() || step.signal.is_some() {
            self.apply_ble_step(step, db);
        }
    }

    pub fn on_ble_error(&mut self, msg: String) {
        if let Some(b) = self.ble_nearby.as_mut() {
            // On desktops without Bluetooth (or phones with BT off), keep running over Wi-Fi/LAN!
            if !b.using_lan_ctrl
                && b.lan_handle.is_some()
                && matches!(b.phase, BleNearbyPhase::Scanning | BleNearbyPhase::Advertising)
            {
                return;
            }
            // Once upgraded to the independent encrypted Wi-Fi fast-path socket, a control-channel
            // error (e.g. receiver closing BLE/LAN control after accepting/finishing) must NOT abort
            // the Wi-Fi transfer; let wifi_handle deliver SentOverWifi/ReceivedOverWifi or FallbackToBle.
            if b.wifi_handle.is_some() {
                b.lan_handle = None;
                b.ctrl_disconnected = true;
                return;
            }
            if !matches!(b.phase, BleNearbyPhase::DoneSend { .. } | BleNearbyPhase::DoneReceive { .. }) {
                b.lan_handle = None;
                b.wifi_handle = None;
                b.phase = BleNearbyPhase::Error(msg);
                self.cmds.push(AppCmd::BleStop);
                self.needs_redraw = true;
            }
        }
    }

    pub fn on_ble_disconnected(&mut self) {
        let Some(b) = self.ble_nearby.as_mut() else { return };
        match b.phase {
            BleNearbyPhase::DoneSend { .. }
            | BleNearbyPhase::DoneReceive { .. }
            | BleNearbyPhase::Error(_)
            | BleNearbyPhase::Scanning
            | BleNearbyPhase::Advertising => {}
            _ if b.wifi_handle.is_some() => {
                // Receiver drops the BLE/LAN control channel immediately upon receiving the payload
                // over Wi-Fi, which can race ahead of SentOverWifi arriving on the Wi-Fi data socket.
                // Keep wifi_handle alive so the cryptographic ACK completes cleanly.
                b.lan_handle = None;
                b.ctrl_disconnected = true;
            }
            _ => {
                b.lan_handle = None;
                b.wifi_handle = None;
                b.phase = BleNearbyPhase::Error("Nearby device disconnected".into());
                self.cmds.push(AppCmd::BleStop);
                self.needs_redraw = true;
            }
        }
    }

    fn apply_ble_step(&mut self, step: BleStep, db: &MangaDb) {
        if !step.tx.is_empty() {
            self.send_nearby_packets(step.tx);
        }
        let Some(sig) = step.signal else { return };
        match sig {
            BleSignal::VerifyCode { sas, peer_name, title_count } => {
                if let Some(b) = self.ble_nearby.as_mut() {
                    b.selected_peer_name = peer_name.clone();
                    b.phase = BleNearbyPhase::Verify { sas, peer_name, title_count };
                }
            }
            BleSignal::Progress { done_bytes, total_bytes } => {
                let now = self.clock_ms;
                if let Some(b) = self.ble_nearby.as_mut() {
                    if b.transfer_start_ms == 0 && now > 0 {
                        b.transfer_start_ms = now;
                    }
                    let elapsed_ms = now.saturating_sub(b.transfer_start_ms);
                    let kbps = if elapsed_ms >= 250 && done_bytes > 0 {
                        ((done_bytes as u64 * 1000) / (elapsed_ms * 1024)) as u32
                    } else {
                        0
                    };
                    let peer_name = b.selected_peer_name.clone();
                    let transport = b.transport;
                    b.phase = BleNearbyPhase::Transferring { peer_name, done_bytes, total_bytes, kbps, transport };
                }
            }
            BleSignal::Sent { titles, peer_name } => {
                let transport = self.ble_nearby.as_ref().map_or(BleTransport::Bluetooth, |b| b.transport);
                if let Some(b) = self.ble_nearby.as_mut() {
                    b.wifi_handle = None;
                    b.lan_handle = None;
                    b.phase = BleNearbyPhase::DoneSend { titles, peer_name: peer_name.clone(), transport };
                }
                let via = if transport == BleTransport::Wifi { "Wi-Fi" } else { "Bluetooth" };
                self.toast(format!("Sent {titles} titles to {peer_name} over {via}"));
                self.cmds.push(AppCmd::BleStop);
            }
            BleSignal::Received(payload) => {
                let transport = self.ble_nearby.as_ref().map_or(BleTransport::Bluetooth, |b| b.transport);
                if let Some(b) = self.ble_nearby.as_mut() {
                    b.wifi_handle = None;
                    b.lan_handle = None;
                }
                let res = self.apply_incoming_transfer_payload(payload, db);
                match res {
                    Ok((titles, history, installing)) => {
                        if let Some(b) = self.ble_nearby.as_mut() {
                            b.phase = BleNearbyPhase::DoneReceive { titles, history, installing, transport };
                        }
                    }
                    Err(e) => {
                        if let Some(b) = self.ble_nearby.as_mut() {
                            b.phase = BleNearbyPhase::Error(e);
                        }
                    }
                }
            }
            BleSignal::Failed(msg) => {
                if let Some(b) = self.ble_nearby.as_mut() {
                    b.phase = BleNearbyPhase::Error(msg);
                }
                self.cmds.push(AppCmd::BleStop);
            }
        }
        self.needs_redraw = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn transferring_sender_with_wifi() -> (MangaDb, AppState, mpsc::Sender<BleWifiEvent>) {
        let db = MangaDb::open_in_memory().unwrap();
        let mut st = AppState::new(1.0);
        let (tx, rx) = mpsc::channel();
        st.ble_nearby = Some(BleNearbyUiState {
            mode: BleModalMode::Send,
            phase: BleNearbyPhase::Transferring {
                peer_name: "Xperia XZ2 Compact".into(),
                done_bytes: 1024,
                total_bytes: 2048,
                kbps: 400,
                transport: BleTransport::Wifi,
            },
            device_name: "SH-04H".into(),
            peers: Vec::new(),
            selected_peer_name: "Xperia XZ2 Compact".into(),
            mtu: 247,
            transport: BleTransport::Wifi,
            using_lan_ctrl: true,
            ctrl_disconnected: false,
            transfer_start_ms: 1000,
            pending_payload: None,
            sender: None,
            receiver: None,
            wifi_handle: Some(BleWifiHandle::from_receiver(rx)),
            lan_handle: None,
        });
        (db, st, tx)
    }

    #[test]
    fn control_disconnect_during_wifi_transfer_does_not_fail_before_sent_ack() {
        let (db, mut st, tx) = transferring_sender_with_wifi();
        // Receiver drops the BLE/LAN control channel right after importing the Wi-Fi payload.
        st.on_ble_disconnected();
        let b = st.ble_nearby.as_ref().unwrap();
        assert!(b.ctrl_disconnected);
        assert!(b.wifi_handle.is_some());
        assert!(matches!(b.phase, BleNearbyPhase::Transferring { .. }), "must not fail while Wi-Fi ACK is in flight: {:?}", b.phase);

        // Sender's Wi-Fi socket then completes with SentOverWifi.
        tx.send(BleWifiEvent::SentOverWifi { titles: 396, peer_name: "Xperia XZ2 Compact".into() }).unwrap();
        st.on_ble_tick(2000, &db);
        assert_eq!(
            st.ble_nearby.as_ref().unwrap().phase,
            BleNearbyPhase::DoneSend {
                titles: 396,
                peer_name: "Xperia XZ2 Compact".into(),
                transport: BleTransport::Wifi,
            }
        );
    }

    #[test]
    fn wifi_fallback_after_control_disconnect_reports_clean_error() {
        let (db, mut st, tx) = transferring_sender_with_wifi();
        st.on_ble_disconnected();
        tx.send(BleWifiEvent::FallbackToBle).unwrap();
        st.on_ble_tick(2000, &db);
        assert_eq!(
            st.ble_nearby.as_ref().unwrap().phase,
            BleNearbyPhase::Error("Nearby device disconnected".into())
        );
    }
}
