//! Desktop BLE Nearby Transfer bridge:
//! - macOS: shared Apple CoreBluetooth (`holo_sync_client::ble_apple::BleAppleClient`)
//! - Windows: native WinRT `Windows.Devices.Bluetooth` Central + Peripheral GATT
//! - Linux: checks `/sys/class/bluetooth` adapter availability

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub enum BleEvent {
    PeerFound { id: String, name: String, rssi: i32 },
    Connected { mtu: usize },
    MtuChanged { mtu: usize },
    Rx(Vec<u8>),
    Error(String),
    Disconnected,
}

#[cfg(target_os = "macos")]
mod imp {
    use holo_sync_client::ble_apple::{BleAppleClient, BleAppleEvent};
    use manga_core::ui::AppCmd;

    use super::BleEvent;
    use crate::host::{Msg, Sender};

    pub struct BleWorker {
        send: Sender,
        client: Option<BleAppleClient>,
    }

    impl BleWorker {
        pub fn new(send: Sender) -> Self {
            Self { send, client: None }
        }

        fn ensure_client(&mut self) -> &BleAppleClient {
            let send = self.send.clone();
            self.client.get_or_insert_with(move || {
                BleAppleClient::new(move |ev| {
                    let mapped = match ev {
                        BleAppleEvent::PeerFound { id, name, rssi } => BleEvent::PeerFound { id, name, rssi },
                        BleAppleEvent::Connected { mtu } => BleEvent::Connected { mtu },
                        BleAppleEvent::Rx(data) => BleEvent::Rx(data),
                        BleAppleEvent::Error(msg) => BleEvent::Error(msg),
                        BleAppleEvent::Disconnected => BleEvent::Disconnected,
                    };
                    send(Msg::Ble(mapped));
                })
            })
        }

        pub fn handle(&mut self, cmd: &AppCmd) -> bool {
            match cmd {
                AppCmd::BleStartReceive { device_name } => {
                    self.ensure_client().start_receive(device_name);
                    true
                }
                AppCmd::BleStartScan => {
                    self.ensure_client().start_scan();
                    true
                }
                AppCmd::BleConnectPeer { peer_id } => {
                    self.ensure_client().connect(peer_id);
                    true
                }
                AppCmd::BleSendPackets { packets } => {
                    if let Some(c) = self.client.as_ref() {
                        c.send_packets(packets);
                    }
                    true
                }
                AppCmd::BleStop => {
                    if let Some(c) = self.client.as_ref() {
                        c.stop();
                    }
                    true
                }
                _ => false,
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::collections::HashMap;
    use std::sync::mpsc::{self, Sender as ChanTx};

    use manga_core::ui::AppCmd;
    use windows::Devices::Bluetooth::Advertisement::{
        BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
        BluetoothLEScanningMode,
    };
    use windows::Devices::Bluetooth::GenericAttributeProfile::{
        GattCharacteristic, GattCharacteristicProperties, GattClientCharacteristicConfigurationDescriptorValue,
        GattCommunicationStatus, GattLocalCharacteristic, GattLocalCharacteristicParameters,
        GattProtectionLevel, GattServiceProvider, GattServiceProviderAdvertisingParameters,
        GattSession, GattValueChangedEventArgs, GattWriteOption, GattWriteRequestedEventArgs,
    };
    use windows::Devices::Bluetooth::{BluetoothAdapter, BluetoothCacheMode, BluetoothLEDevice};
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::Streams::{DataReader, DataWriter};
    use windows::core::GUID;

    use super::BleEvent;
    use crate::host::{Msg, Sender};

    const SERVICE_GUID: GUID = GUID::from_u128(0x686f6c6f_6d61_6e67_612d_6e6561726279);
    const RX_CHAR_GUID: GUID = GUID::from_u128(0x686f6c6f_6d61_6e67_612d_6e6561727278);
    const TX_CHAR_GUID: GUID = GUID::from_u128(0x686f6c6f_6d61_6e67_612d_6e6561727478);

    enum WinBleCmd {
        StartReceive,
        StartScan,
        ConnectPeer(String),
        SendPackets(Vec<Vec<u8>>),
        Stop,
    }

    pub struct BleWorker {
        send: Sender,
        tx: Option<ChanTx<WinBleCmd>>,
    }

    impl BleWorker {
        pub fn new(send: Sender) -> Self {
            Self { send, tx: None }
        }

        fn ensure_thread(&mut self) -> &ChanTx<WinBleCmd> {
            let send = self.send.clone();
            self.tx.get_or_insert_with(move || {
                let (tx, rx) = mpsc::channel::<WinBleCmd>();
                let _ = std::thread::Builder::new().name("holo-ble-win".into()).spawn(move || {
                    run_win_ble(rx, send);
                });
                tx
            })
        }

        pub fn handle(&mut self, cmd: &AppCmd) -> bool {
            match cmd {
                AppCmd::BleStartReceive { .. } => {
                    let _ = self.ensure_thread().send(WinBleCmd::StartReceive);
                    true
                }
                AppCmd::BleStartScan => {
                    let _ = self.ensure_thread().send(WinBleCmd::StartScan);
                    true
                }
                AppCmd::BleConnectPeer { peer_id } => {
                    let _ = self.ensure_thread().send(WinBleCmd::ConnectPeer(peer_id.clone()));
                    true
                }
                AppCmd::BleSendPackets { packets } => {
                    if let Some(tx) = self.tx.as_ref() {
                        let _ = tx.send(WinBleCmd::SendPackets(packets.clone()));
                    }
                    true
                }
                AppCmd::BleStop => {
                    if let Some(tx) = self.tx.as_ref() {
                        let _ = tx.send(WinBleCmd::Stop);
                    }
                    true
                }
                _ => false,
            }
        }
    }

    struct ActiveState {
        watcher: Option<BluetoothLEAdvertisementWatcher>,
        discovered: HashMap<String, u64>,
        client_dev: Option<BluetoothLEDevice>,
        client_session: Option<GattSession>,
        client_rx: Option<GattCharacteristic>,
        client_tx: Option<GattCharacteristic>,
        provider: Option<GattServiceProvider>,
        server_tx: Option<GattLocalCharacteristic>,
        server_rx: Option<GattLocalCharacteristic>,
    }

    impl Default for ActiveState {
        fn default() -> Self {
            Self {
                watcher: None,
                discovered: HashMap::new(),
                client_dev: None,
                client_session: None,
                client_rx: None,
                client_tx: None,
                provider: None,
                server_tx: None,
                server_rx: None,
            }
        }
    }

    impl ActiveState {
        fn stop(&mut self) {
            if let Some(w) = self.watcher.take() {
                let _ = w.Stop();
            }
            self.discovered.clear();
            self.client_rx = None;
            self.client_tx = None;
            self.client_session = None;
            self.client_dev = None;
            if let Some(p) = self.provider.take() {
                let _ = p.StopAdvertising();
            }
            self.server_tx = None;
            self.server_rx = None;
        }
    }

    fn read_ibuffer(buf: &windows::Storage::Streams::IBuffer) -> Vec<u8> {
        let Ok(len) = buf.Length() else { return Vec::new() };
        if len == 0 {
            return Vec::new();
        }
        let Ok(reader) = DataReader::FromBuffer(buf) else { return Vec::new() };
        let mut out = vec![0u8; len as usize];
        if reader.ReadBytes(&mut out).is_ok() {
            out
        } else {
            Vec::new()
        }
    }

    fn make_ibuffer(bytes: &[u8]) -> windows::core::Result<windows::Storage::Streams::IBuffer> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(bytes)?;
        writer.DetachBuffer()
    }

    fn check_ble_adapter() -> Result<BluetoothAdapter, String> {
        let op = BluetoothAdapter::GetDefaultAsync().map_err(|e| format!("Bluetooth unavailable: {e}"))?;
        let adapter = op.join().map_err(|e| format!("Bluetooth unavailable: {e}"))?;
        if !adapter.IsLowEnergySupported().unwrap_or(false) {
            return Err("Bluetooth Low Energy is not supported on this PC".into());
        }
        Ok(adapter)
    }

    fn run_win_ble(rx: mpsc::Receiver<WinBleCmd>, send: Sender) {
        let mut active = ActiveState::default();
        while let Ok(cmd) = rx.recv() {
            match cmd {
                WinBleCmd::Stop => active.stop(),
                WinBleCmd::StartScan => {
                    active.stop();
                    if let Err(e) = check_ble_adapter() {
                        send(Msg::Ble(BleEvent::Error(e)));
                        continue;
                    }
                    let Ok(watcher) = BluetoothLEAdvertisementWatcher::new() else {
                        send(Msg::Ble(BleEvent::Error("Could not start Bluetooth scanner".into())));
                        continue;
                    };
                    let _ = watcher.SetScanningMode(BluetoothLEScanningMode::Active);
                    if let Ok(filter) = watcher.AdvertisementFilter()
                        && let Ok(adv) = filter.Advertisement()
                        && let Ok(uuids) = adv.ServiceUuids()
                    {
                        let _ = uuids.Append(SERVICE_GUID);
                    }
                    let send_cb = send.clone();
                    let handler = TypedEventHandler::<
                        BluetoothLEAdvertisementWatcher,
                        BluetoothLEAdvertisementReceivedEventArgs,
                    >::new(move |_, args| {
                        if let Some(a) = args.as_ref() {
                            let addr = a.BluetoothAddress().unwrap_or(0);
                            if addr == 0 {
                                return Ok(());
                            }
                            let rssi = a.RawSignalStrengthInDBm().unwrap_or(-70) as i32;
                            let name = a
                                .Advertisement()
                                .ok()
                                .and_then(|ad| ad.LocalName().ok())
                                .map(|s| s.to_string())
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| "Holo Manga".into());
                            let id = format!("{addr:012x}");
                            send_cb(Msg::Ble(BleEvent::PeerFound { id, name, rssi }));
                        }
                        Ok(())
                    });
                    if watcher.Received(&handler).is_ok() && watcher.Start().is_ok() {
                        active.watcher = Some(watcher);
                    } else {
                        send(Msg::Ble(BleEvent::Error("Failed to start Bluetooth scan".into())));
                    }
                }
                WinBleCmd::ConnectPeer(peer_id) => {
                    if let Some(w) = active.watcher.take() {
                        let _ = w.Stop();
                    }
                    let Ok(addr) = u64::from_str_radix(&peer_id, 16) else {
                        send(Msg::Ble(BleEvent::Error("Invalid Bluetooth peer address".into())));
                        continue;
                    };
                    let res: Result<(), String> = (|| {
                        let dev = BluetoothLEDevice::FromBluetoothAddressAsync(addr)
                            .map_err(|e| format!("Bluetooth connect failed: {e}"))?
                            .join()
                            .map_err(|e| format!("Bluetooth connect failed: {e}"))?;
                        let svc_res = dev
                            .GetGattServicesForUuidWithCacheModeAsync(SERVICE_GUID, BluetoothCacheMode::Uncached)
                            .map_err(|e| format!("Service discovery failed: {e}"))?
                            .join()
                            .map_err(|e| format!("Service discovery failed: {e}"))?;
                        if svc_res.Status().unwrap_or(GattCommunicationStatus::Unreachable)
                            != GattCommunicationStatus::Success
                        {
                            return Err("Could not reach Holo Manga service on peer".into());
                        }
                        let svcs = svc_res.Services().map_err(|e| format!("{e}"))?;
                        if svcs.Size().unwrap_or(0) == 0 {
                            return Err("Holo Manga Nearby service not found on peer".into());
                        }
                        let svc = svcs.GetAt(0).map_err(|e| format!("{e}"))?;
                        let rx_res = svc
                            .GetCharacteristicsForUuidWithCacheModeAsync(RX_CHAR_GUID, BluetoothCacheMode::Uncached)
                            .map_err(|e| format!("{e}"))?
                            .join()
                            .map_err(|e| format!("{e}"))?;
                        let tx_res = svc
                            .GetCharacteristicsForUuidWithCacheModeAsync(TX_CHAR_GUID, BluetoothCacheMode::Uncached)
                            .map_err(|e| format!("{e}"))?
                            .join()
                            .map_err(|e| format!("{e}"))?;
                        let rx_c = rx_res.Characteristics().map_err(|e| format!("{e}"))?.GetAt(0).map_err(|_| "Missing RX characteristic".to_string())?;
                        let tx_c = tx_res.Characteristics().map_err(|e| format!("{e}"))?.GetAt(0).map_err(|_| "Missing TX characteristic".to_string())?;

                        let send_rx = send.clone();
                        let val_handler = TypedEventHandler::<GattCharacteristic, GattValueChangedEventArgs>::new(
                            move |_, args| {
                                if let Some(a) = args.as_ref()
                                    && let Ok(buf) = a.CharacteristicValue()
                                {
                                    let bytes = read_ibuffer(&buf);
                                    if !bytes.is_empty() {
                                        send_rx(Msg::Ble(BleEvent::Rx(bytes)));
                                    }
                                }
                                Ok(())
                            },
                        );
                        tx_c.ValueChanged(&val_handler).map_err(|e| format!("{e}"))?;
                        let cccd_status = tx_c
                            .WriteClientCharacteristicConfigurationDescriptorAsync(
                                GattClientCharacteristicConfigurationDescriptorValue::Notify,
                            )
                            .map_err(|e| format!("{e}"))?
                            .join()
                            .map_err(|e| format!("{e}"))?;
                        if cccd_status != GattCommunicationStatus::Success {
                            return Err("Failed to enable Bluetooth notifications".into());
                        }

                        let mut mtu = 23usize;
                        let mut session_opt = None;
                        if let Ok(dev_id) = dev.BluetoothDeviceId()
                            && let Ok(op) = GattSession::FromDeviceIdAsync(&dev_id)
                            && let Ok(sess) = op.join()
                        {
                            mtu = (sess.MaxPduSize().unwrap_or(23) as usize).max(23);
                            session_opt = Some(sess);
                        }
                        active.client_dev = Some(dev);
                        active.client_session = session_opt;
                        active.client_rx = Some(rx_c);
                        active.client_tx = Some(tx_c);
                        send(Msg::Ble(BleEvent::Connected { mtu }));
                        Ok(())
                    })();
                    if let Err(e) = res {
                        active.stop();
                        send(Msg::Ble(BleEvent::Error(e)));
                    }
                }
                WinBleCmd::StartReceive => {
                    active.stop();
                    let res: Result<(), String> = (|| {
                        let adapter = check_ble_adapter()?;
                        if !adapter.IsPeripheralRoleSupported().unwrap_or(false) {
                            return Err("This PC's Bluetooth adapter does not support receiving (Peripheral role). Try sending from this PC instead.".into());
                        }
                        let prov_res = GattServiceProvider::CreateAsync(SERVICE_GUID)
                            .map_err(|e| format!("Bluetooth GATT server failed: {e}"))?
                            .join()
                            .map_err(|e| format!("Bluetooth GATT server failed: {e}"))?;
                        let provider = prov_res.ServiceProvider().map_err(|e| format!("{e}"))?;
                        let svc = provider.Service().map_err(|e| format!("{e}"))?;

                        let rx_params = GattLocalCharacteristicParameters::new().map_err(|e| format!("{e}"))?;
                        rx_params
                            .SetCharacteristicProperties(
                                GattCharacteristicProperties::Write | GattCharacteristicProperties::WriteWithoutResponse,
                            )
                            .map_err(|e| format!("{e}"))?;
                        rx_params.SetWriteProtectionLevel(GattProtectionLevel::Plain).map_err(|e| format!("{e}"))?;
                        let rx_char = svc
                            .CreateCharacteristicAsync(RX_CHAR_GUID, &rx_params)
                            .map_err(|e| format!("{e}"))?
                            .join()
                            .map_err(|e| format!("{e}"))?
                            .Characteristic()
                            .map_err(|e| format!("{e}"))?;

                        let send_rx = send.clone();
                        let write_handler = TypedEventHandler::<GattLocalCharacteristic, GattWriteRequestedEventArgs>::new(
                            move |_, args| {
                                if let Some(a) = args.as_ref() {
                                    let deferral = a.GetDeferral().ok();
                                    if let Ok(req_op) = a.GetRequestAsync()
                                        && let Ok(req) = req_op.join()
                                    {
                                        if let Ok(buf) = req.Value() {
                                            let bytes = read_ibuffer(&buf);
                                            if !bytes.is_empty() {
                                                send_rx(Msg::Ble(BleEvent::Rx(bytes)));
                                            }
                                        }
                                        let _ = req.Respond();
                                    }
                                    if let Some(d) = deferral {
                                        let _ = d.Complete();
                                    }
                                }
                                Ok(())
                            },
                        );
                        rx_char.WriteRequested(&write_handler).map_err(|e| format!("{e}"))?;

                        let tx_params = GattLocalCharacteristicParameters::new().map_err(|e| format!("{e}"))?;
                        tx_params
                            .SetCharacteristicProperties(GattCharacteristicProperties::Notify)
                            .map_err(|e| format!("{e}"))?;
                        tx_params.SetReadProtectionLevel(GattProtectionLevel::Plain).map_err(|e| format!("{e}"))?;
                        let tx_char = svc
                            .CreateCharacteristicAsync(TX_CHAR_GUID, &tx_params)
                            .map_err(|e| format!("{e}"))?
                            .join()
                            .map_err(|e| format!("{e}"))?
                            .Characteristic()
                            .map_err(|e| format!("{e}"))?;

                        let send_sub = send.clone();
                        let sub_handler = TypedEventHandler::<GattLocalCharacteristic, windows::core::IInspectable>::new(
                            move |sender, _| {
                                if let Some(c) = sender.as_ref()
                                    && let Ok(clients) = c.SubscribedClients()
                                {
                                    let n = clients.Size().unwrap_or(0);
                                    if n > 0 {
                                        let mut mtu = 23usize;
                                        if let Ok(first) = clients.GetAt(0)
                                            && let Ok(sess) = first.Session()
                                        {
                                            mtu = (sess.MaxPduSize().unwrap_or(23) as usize).max(23);
                                        }
                                        send_sub(Msg::Ble(BleEvent::Connected { mtu }));
                                    } else {
                                        send_sub(Msg::Ble(BleEvent::Disconnected));
                                    }
                                }
                                Ok(())
                            },
                        );
                        tx_char.SubscribedClientsChanged(&sub_handler).map_err(|e| format!("{e}"))?;

                        let adv_params = GattServiceProviderAdvertisingParameters::new().map_err(|e| format!("{e}"))?;
                        adv_params.SetIsConnectable(true).map_err(|e| format!("{e}"))?;
                        adv_params.SetIsDiscoverable(true).map_err(|e| format!("{e}"))?;
                        provider.StartAdvertisingWithParameters(&adv_params).map_err(|e| format!("Bluetooth advertising failed: {e}"))?;

                        active.provider = Some(provider);
                        active.server_rx = Some(rx_char);
                        active.server_tx = Some(tx_char);
                        Ok(())
                    })();
                    if let Err(e) = res {
                        active.stop();
                        send(Msg::Ble(BleEvent::Error(e)));
                    }
                }
                WinBleCmd::SendPackets(packets) => {
                    for pkt in packets {
                        if pkt.is_empty() {
                            continue;
                        }
                        let Ok(buf) = make_ibuffer(&pkt) else { continue };
                        if let Some(rx_c) = active.client_rx.as_ref() {
                            if let Ok(op) = rx_c.WriteValueWithOptionAsync(&buf, GattWriteOption::WriteWithoutResponse) {
                                let _ = op.join();
                            }
                        } else if let Some(tx_c) = active.server_tx.as_ref() {
                            if let Ok(op) = tx_c.NotifyValueAsync(&buf) {
                                let _ = op.join();
                            }
                        }
                    }
                }
            }
        }
        active.stop();
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    use manga_core::ui::AppCmd;

    use super::BleEvent;
    use crate::host::{Msg, Sender};

    pub struct BleWorker {
        send: Sender,
    }

    impl BleWorker {
        pub fn new(send: Sender) -> Self {
            Self { send }
        }

        fn has_linux_bluetooth_adapter() -> bool {
            std::fs::read_dir("/sys/class/bluetooth")
                .map(|mut d| d.next().is_some())
                .unwrap_or(false)
        }

        pub fn handle(&mut self, cmd: &AppCmd) -> bool {
            match cmd {
                AppCmd::BleStartReceive { .. } | AppCmd::BleStartScan => {
                    let msg = if Self::has_linux_bluetooth_adapter() {
                        "Bluetooth Nearby Transfer is not yet enabled on Linux — use Wi-Fi transfer or Offline QR"
                    } else {
                        "No Bluetooth adapter found on this PC — use Wi-Fi transfer or Offline QR"
                    };
                    (self.send)(Msg::Ble(BleEvent::Error(msg.into())));
                    true
                }
                AppCmd::BleConnectPeer { .. } | AppCmd::BleSendPackets { .. } | AppCmd::BleStop => true,
                _ => false,
            }
        }
    }
}

pub use imp::BleWorker;
