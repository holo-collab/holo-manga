//! iOS wrapper around the shared Apple CoreBluetooth bridge (`holo_sync_client::ble_apple`).
//! Lazy: creates no CoreBluetooth manager (and never triggers the iOS Bluetooth prompt)
//! until the user explicitly opens Nearby Bluetooth Send or Receive.

#[cfg(target_os = "ios")]
mod imp {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, OnceLock};

    use holo_sync_client::ble_apple::{BleAppleClient, BleAppleEvent};
    use manga_core::ui::AppCmd;

    static WAKE: OnceLock<Arc<dyn Fn() + Send + Sync>> = OnceLock::new();
    static CLIENT: OnceLock<Mutex<BleAppleClient>> = OnceLock::new();
    static REPORTS: Mutex<VecDeque<BleAppleEvent>> = Mutex::new(VecDeque::new());

    pub fn init(wake: Arc<dyn Fn() + Send + Sync>) {
        let _ = WAKE.set(wake);
    }

    fn client() -> &'static Mutex<BleAppleClient> {
        CLIENT.get_or_init(|| {
            Mutex::new(BleAppleClient::new(|ev| {
                if let Ok(mut q) = REPORTS.lock() {
                    q.push_back(ev);
                }
                if let Some(w) = WAKE.get() {
                    w();
                }
            }))
        })
    }

    pub fn handle(cmd: &AppCmd) -> bool {
        match cmd {
            AppCmd::BleStartReceive { device_name } => {
                if let Ok(c) = client().lock() {
                    c.start_receive(device_name);
                }
                true
            }
            AppCmd::BleStartScan => {
                if let Ok(c) = client().lock() {
                    c.start_scan();
                }
                true
            }
            AppCmd::BleConnectPeer { peer_id } => {
                if let Ok(c) = client().lock() {
                    c.connect(peer_id);
                }
                true
            }
            AppCmd::BleSendPackets { packets } => {
                if let Some(m) = CLIENT.get()
                    && let Ok(c) = m.lock()
                {
                    c.send_packets(packets);
                }
                true
            }
            AppCmd::BleStop => {
                if let Some(m) = CLIENT.get()
                    && let Ok(c) = m.lock()
                {
                    c.stop();
                }
                true
            }
            _ => false,
        }
    }

    pub fn reports() -> Vec<BleAppleEvent> {
        REPORTS.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
    }
}

#[cfg(not(target_os = "ios"))]
mod imp {
    use std::sync::Arc;
    use manga_core::ui::AppCmd;

    pub fn init(_wake: Arc<dyn Fn() + Send + Sync>) {}
    pub fn handle(_cmd: &AppCmd) -> bool { false }
}

pub use imp::*;
