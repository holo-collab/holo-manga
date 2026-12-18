//! Safe Rust wrapper over Apple CoreBluetooth (`holo_ble_apple.m`) shared by iOS and macOS.

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum BleAppleEvent {
    PeerFound { id: String, name: String, rssi: i32 },
    Connected { mtu: usize },
    Rx(Vec<u8>),
    Error(String),
    Disconnected,
}

type Callback = Arc<dyn Fn(BleAppleEvent) + Send + Sync>;

unsafe extern "C" {
    fn holo_ble_apple_create(
        ctx: *mut c_void,
        on_peer: extern "C" fn(*mut c_void, *const c_char, *const c_char, i32),
        on_connected: extern "C" fn(*mut c_void, i32),
        on_rx: extern "C" fn(*mut c_void, *const u8, usize),
        on_error: extern "C" fn(*mut c_void, *const c_char),
        on_disconnected: extern "C" fn(*mut c_void),
    ) -> *mut c_void;
    fn holo_ble_apple_start_receive(handle: *mut c_void, device_name: *const c_char);
    fn holo_ble_apple_start_scan(handle: *mut c_void);
    fn holo_ble_apple_connect(handle: *mut c_void, peer_id: *const c_char);
    fn holo_ble_apple_send(handle: *mut c_void, data: *const u8, len: usize);
    fn holo_ble_apple_stop(handle: *mut c_void);
    fn holo_ble_apple_destroy(handle: *mut c_void);
}

extern "C" fn cb_peer(ctx: *mut c_void, id: *const c_char, name: *const c_char, rssi: i32) {
    if ctx.is_null() || id.is_null() {
        return;
    }
    let cb = unsafe { &*(ctx as *const Callback) };
    let id = unsafe { CStr::from_ptr(id) }.to_string_lossy().into_owned();
    let name = if name.is_null() {
        "Holo Manga".into()
    } else {
        unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()
    };
    cb(BleAppleEvent::PeerFound { id, name, rssi });
}

extern "C" fn cb_connected(ctx: *mut c_void, mtu: i32) {
    if ctx.is_null() {
        return;
    }
    let cb = unsafe { &*(ctx as *const Callback) };
    cb(BleAppleEvent::Connected { mtu: mtu.max(23) as usize });
}

extern "C" fn cb_rx(ctx: *mut c_void, data: *const u8, len: usize) {
    if ctx.is_null() || data.is_null() || len == 0 {
        return;
    }
    let cb = unsafe { &*(ctx as *const Callback) };
    let bytes = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
    cb(BleAppleEvent::Rx(bytes));
}

extern "C" fn cb_error(ctx: *mut c_void, msg: *const c_char) {
    if ctx.is_null() {
        return;
    }
    let cb = unsafe { &*(ctx as *const Callback) };
    let s = if msg.is_null() {
        "Bluetooth error".into()
    } else {
        unsafe { CStr::from_ptr(msg) }.to_string_lossy().into_owned()
    };
    cb(BleAppleEvent::Error(s));
}

extern "C" fn cb_disconnected(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let cb = unsafe { &*(ctx as *const Callback) };
    cb(BleAppleEvent::Disconnected);
}

pub struct BleAppleClient {
    handle: *mut c_void,
    ctx: *mut Callback,
}

unsafe impl Send for BleAppleClient {}
unsafe impl Sync for BleAppleClient {}

impl BleAppleClient {
    pub fn new<F>(on_event: F) -> Self
    where
        F: Fn(BleAppleEvent) + Send + Sync + 'static,
    {
        let cb: Callback = Arc::new(on_event);
        let ctx = Box::into_raw(Box::new(cb));
        let handle = unsafe {
            holo_ble_apple_create(
                ctx as *mut c_void,
                cb_peer,
                cb_connected,
                cb_rx,
                cb_error,
                cb_disconnected,
            )
        };
        Self { handle, ctx }
    }

    pub fn start_receive(&self, device_name: &str) {
        let c = CString::new(device_name.replace('\0', "")).unwrap_or_else(|_| CString::new("Holo Manga").unwrap());
        unsafe { holo_ble_apple_start_receive(self.handle, c.as_ptr()) };
    }

    pub fn start_scan(&self) {
        unsafe { holo_ble_apple_start_scan(self.handle) };
    }

    pub fn connect(&self, peer_id: &str) {
        if let Ok(c) = CString::new(peer_id) {
            unsafe { holo_ble_apple_connect(self.handle, c.as_ptr()) };
        }
    }

    pub fn send_packets(&self, packets: &[Vec<u8>]) {
        for pkt in packets {
            if !pkt.is_empty() {
                unsafe { holo_ble_apple_send(self.handle, pkt.as_ptr(), pkt.len()) };
            }
        }
    }

    pub fn stop(&self) {
        unsafe { holo_ble_apple_stop(self.handle) };
    }
}

impl Drop for BleAppleClient {
    fn drop(&mut self) {
        unsafe {
            holo_ble_apple_destroy(self.handle);
            drop(Box::from_raw(self.ctx));
        }
    }
}
