//! Keeps the screen on while a chapter is open, as the phone does. Windows and the Mac
//! have a call for it. On Linux the app asks the desktop (through its portal, which KDE and GNOME both
//! answer) not to blank the screen; the request lasts while the app keeps its line to the
//! desktop open, so closing that line ends it.

#[cfg(target_os = "linux")]
use std::sync::{Arc, Mutex};

pub struct Awake {
    on: bool,
    /// The Mac's power request that keeps the screen on, while held.
    #[cfg(target_os = "macos")]
    held_mac: Option<u32>,
    /// Which request is current, and the open line that holds it.
    #[cfg(target_os = "linux")]
    held: Arc<Mutex<(u64, Option<std::os::unix::net::UnixStream>)>>,
}

impl Awake {
    pub fn new() -> Self {
        Self {
            on: false,
            #[cfg(target_os = "macos")]
            held_mac: None,
            #[cfg(target_os = "linux")]
            held: Arc::new(Mutex::new((0, None))),
        }
    }

    pub fn set(&mut self, on: bool) {
        if on == self.on {
            return;
        }
        self.on = on;
        #[cfg(windows)]
        windows::set(on);
        #[cfg(target_os = "macos")]
        {
            if let Some(id) = self.held_mac.take() {
                mac::release(id);
            }
            if on {
                self.held_mac = mac::hold();
            }
        }
        #[cfg(target_os = "linux")]
        {
            let mut held = self.held.lock().unwrap();
            held.0 += 1;
            held.1 = None; // closing the line lets the screen blank again
            if on {
                let (mine, held) = (held.0, self.held.clone());
                std::thread::spawn(move || match linux::inhibit() {
                    Ok(line) => {
                        let mut h = held.lock().unwrap();
                        if h.0 == mine {
                            h.1 = Some(line);
                        }
                    }
                    Err(e) => log::info!("couldn't keep the screen on: {e}"),
                });
            }
        }
    }
}

/// The Mac: a power request, as video players make, that the screen stays on.
#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void};
    type CFStringRef = *const c_void;
    const UTF8: u32 = 0x0800_0100;
    const LEVEL_ON: u32 = 255;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, encoding: u32) -> CFStringRef;
        fn CFRelease(p: *const c_void);
    }
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(kind: CFStringRef, level: u32, name: CFStringRef, id: *mut u32) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }
    pub fn hold() -> Option<u32> {
        unsafe {
            let kind = CFStringCreateWithCString(std::ptr::null(), c"PreventUserIdleDisplaySleep".as_ptr(), UTF8);
            let name = CFStringCreateWithCString(std::ptr::null(), c"Reading in Holo Manga".as_ptr(), UTF8);
            let mut id = 0u32;
            let ok = IOPMAssertionCreateWithName(kind, LEVEL_ON, name, &mut id) == 0;
            CFRelease(kind);
            CFRelease(name);
            if !ok {
                log::info!("couldn't keep the screen on");
            }
            ok.then_some(id)
        }
    }
    pub fn release(id: u32) {
        unsafe { IOPMAssertionRelease(id) };
    }
}

#[cfg(windows)]
mod windows {
    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }
    /// Holds for the window's thread, which is the one that calls this.
    pub fn set(on: bool) {
        let flags = if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
        unsafe { SetThreadExecutionState(flags) };
    }
}

#[cfg(target_os = "linux")]
pub(crate) mod linux {
    //! Just enough of the desktop's message bus to make one request: sign in, say hello,
    //! ask, and read the answer.
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    /// Asks the desktop not to blank the screen; the returned line holds the request.
    pub fn inhibit() -> Result<UnixStream, String> {
        let mut bus = connect(&address()?)?;
        call(&mut bus, 1, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", "", &[])?;
        let body = portal_body("Reading");
        let portal = call(
            &mut bus,
            2,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Inhibit",
            "Inhibit",
            "sua{sv}",
            &body,
        );
        if portal.is_ok() {
            return Ok(bus);
        }
        // Desktops without the portal often answer the older screensaver request.
        let mut body = Vec::new();
        put_str(&mut body, "Holo Manga");
        put_str(&mut body, "Reading");
        call(&mut bus, 3, "org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver", "org.freedesktop.ScreenSaver", "Inhibit", "ss", &body)
            .map_err(|e| format!("{} / {e}", portal.unwrap_err()))?;
        Ok(bus)
    }

    /// The portal's request: no window, flag 8 (don't go idle), and a reason. GNOME quietly
    /// ignores a request without a reason, though the portal still says yes.
    pub(crate) fn portal_body(reason: &str) -> Vec<u8> {
        let mut body = Vec::new();
        put_str(&mut body, "");
        put_u32(&mut body, 8);
        put_u32(&mut body, 0); // the options' length, filled in below
        let len_at = body.len() - 4;
        pad(&mut body, 8);
        let start = body.len();
        put_str(&mut body, "reason");
        body.extend([1, b's', 0]); // the value's type: a string
        put_str(&mut body, reason);
        let len = (body.len() - start) as u32;
        body[len_at..len_at + 4].copy_from_slice(&len.to_le_bytes());
        body
    }

    fn address() -> Result<String, String> {
        if let Ok(a) = std::env::var("DBUS_SESSION_BUS_ADDRESS") {
            return Ok(a);
        }
        let dir = std::env::var("XDG_RUNTIME_DIR").map_err(|_| "no session bus".to_string())?;
        Ok(format!("unix:path={dir}/bus"))
    }

    fn connect(address: &str) -> Result<UnixStream, String> {
        let mut last = "no usable bus address".to_string();
        for entry in address.split(';') {
            let Some(rest) = entry.strip_prefix("unix:") else { continue };
            let kv = |k: &str| rest.split(',').find_map(|p| p.strip_prefix(k).map(str::to_string));
            let stream = if let Some(path) = kv("path=") {
                UnixStream::connect(path)
            } else if let Some(name) = kv("abstract=") {
                use std::os::linux::net::SocketAddrExt;
                std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes()).and_then(|a| UnixStream::connect_addr(&a))
            } else {
                continue;
            };
            match stream {
                Ok(s) => return sign_in(s),
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    }

    fn sign_in(mut s: UnixStream) -> Result<UnixStream, String> {
        s.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e| e.to_string())?;
        let uid = unsafe { libc::getuid() }.to_string();
        let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
        s.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes()).map_err(|e| e.to_string())?;
        let mut line = String::new();
        BufReader::new(&s).read_line(&mut line).map_err(|e| e.to_string())?;
        if !line.starts_with("OK ") {
            return Err(format!("the bus refused: {}", line.trim()));
        }
        s.write_all(b"BEGIN\r\n").map_err(|e| e.to_string())?;
        Ok(s)
    }

    /// Sends a call and waits for its answer, passing over the bus's own announcements.
    #[allow(clippy::too_many_arguments)]
    fn call(s: &mut UnixStream, serial: u32, dest: &str, path: &str, iface: &str, member: &str, sig: &str, body: &[u8]) -> Result<(), String> {
        s.write_all(&message(serial, dest, path, iface, member, sig, body)).map_err(|e| e.to_string())?;
        loop {
            let mut head = [0u8; 16];
            s.read_exact(&mut head).map_err(|e| e.to_string())?;
            let body_len = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
            let fields_len = u32::from_le_bytes(head[12..16].try_into().unwrap()) as usize;
            let rest = fields_len.div_ceil(8) * 8 + body_len;
            let mut buf = vec![0u8; rest];
            s.read_exact(&mut buf).map_err(|e| e.to_string())?;
            match head[1] {
                2 => return Ok(()),
                3 => return Err(format!("{member} was refused")),
                _ => {} // a signal, such as the name the bus gave us
            }
        }
    }

    pub(crate) fn message(serial: u32, dest: &str, path: &str, iface: &str, member: &str, sig: &str, body: &[u8]) -> Vec<u8> {
        let mut m = vec![b'l', 1, 0, 1];
        put_u32(&mut m, body.len() as u32);
        put_u32(&mut m, serial);
        let mut fields = Vec::new();
        let field = |f: &mut Vec<u8>, code: u8, kind: u8, value: &str| {
            pad_from(f, 8, 16);
            f.extend([code, 1, kind, 0]);
            if kind == b'g' {
                f.push(value.len() as u8);
                f.extend(value.as_bytes());
                f.push(0);
            } else {
                pad_from(f, 4, 16);
                put_u32(f, value.len() as u32);
                f.extend(value.as_bytes());
                f.push(0);
            }
        };
        field(&mut fields, 1, b'o', path);
        field(&mut fields, 2, b's', iface);
        field(&mut fields, 3, b's', member);
        field(&mut fields, 6, b's', dest);
        if !sig.is_empty() {
            field(&mut fields, 8, b'g', sig);
        }
        put_u32(&mut m, fields.len() as u32);
        m.extend(fields);
        pad(&mut m, 8);
        m.extend(body);
        m
    }

    fn pad(v: &mut Vec<u8>, to: usize) {
        while v.len() % to != 0 {
            v.push(0);
        }
    }

    /// Pads a part that will sit `offset` bytes into the message.
    fn pad_from(v: &mut Vec<u8>, to: usize, offset: usize) {
        while (v.len() + offset) % to != 0 {
            v.push(0);
        }
    }

    fn put_u32(v: &mut Vec<u8>, n: u32) {
        pad(v, 4);
        v.extend(n.to_le_bytes());
    }

    fn put_str(v: &mut Vec<u8>, s: &str) {
        put_u32(v, s.len() as u32);
        v.extend(s.as_bytes());
        v.push(0);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::linux::*;

    #[test]
    fn a_hello_is_laid_out_as_the_bus_expects() {
        let m = message(1, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", "", &[]);
        // Little-endian call, no body, serial 1, then 109 bytes of fields: path, interface,
        // member and destination, each starting on an 8-byte boundary.
        assert_eq!(&m[..16], &[b'l', 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 109, 0, 0, 0]);
        assert_eq!(m.len() % 8, 0);
        assert_eq!(&m[16..20], &[1, 1, b'o', 0]);
    }

    #[test]
    fn the_portal_request_carries_its_reason() {
        let b = portal_body("Reading");
        assert_eq!(&b[..5], &[0, 0, 0, 0, 0], "no window");
        assert_eq!(&b[8..12], &8u32.to_le_bytes(), "don't go idle");
        assert_eq!(&b[12..16], &28u32.to_le_bytes(), "one option, 28 bytes");
        assert_eq!(&b[16..27], b"\x06\0\0\0reason\0");
        assert_eq!(&b[27..30], &[1, b's', 0]);
        assert_eq!(&b[32..44], b"\x07\0\0\0Reading\0");
        assert_eq!(b.len(), 44);
    }

    /// Talks to the real session bus when there is one; the portal may be missing here, which
    /// still proves the bus understood the messages (it answered rather than hung up).
    #[test]
    fn the_session_bus_understands_the_request() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() && std::env::var_os("XDG_RUNTIME_DIR").is_none() {
            return;
        }
        let got = inhibit();
        eprintln!("session bus: {:?}", got.as_ref().map(|_| "held"));
        match got {
            Ok(_) => {}
            Err(e) => assert!(e.contains("refused"), "the bus should answer, not fail: {e}"),
        }
    }

    /// Run by hand on a desktop: holds the request for six seconds while something else
    /// asks the desktop whether the screen may blank.
    #[test]
    #[ignore]
    fn holds_the_screen_on_for_six_seconds() {
        let line = inhibit().expect("the desktop should take the request");
        std::thread::sleep(std::time::Duration::from_secs(6));
        drop(line);
    }
}

