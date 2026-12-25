//! Single-instance deep-link IPC forwarding (Linux Unix socket, Windows named pipe),
//! CLI deep-link parsing, and Windows `HKCU\Software\Classes\holomanga` protocol registration.

use std::path::Path;

use crate::host::Sender;

/// Returns the first `holomanga://add-repo` or `holomanga://add-extension` argument on the CLI.
pub fn cli_deep_link() -> Option<String> {
    std::env::args()
        .skip(1)
        .find(|arg| manga_core::deeplink::is_deep_link_url(arg, false))
}

#[cfg(target_os = "linux")]
mod sys {
    use super::*;
    use crate::host::Msg;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::time::Duration;

    fn socket_path(data_dir: &Path) -> PathBuf {
        data_dir.join("ipc.sock")
    }

    pub fn try_forward(data_dir: &Path, url: &str) -> bool {
        let sock = socket_path(data_dir);
        let Ok(mut stream) = UnixStream::connect(&sock) else {
            return false;
        };
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
        if stream.write_all(format!("{url}\n").as_bytes()).is_err() {
            return false;
        }
        let _ = stream.flush();
        let mut buf = [0u8; 4];
        stream.read(&mut buf).is_ok_and(|n| n >= 2 && &buf[..2] == b"OK")
    }

    pub fn start_listener(data_dir: &Path, send: Sender) {
        let sock = socket_path(data_dir);
        // Only remove a stale socket if nothing answers on it.
        if sock.exists() {
            if UnixStream::connect(&sock).is_ok() {
                log::warn!("ipc: another instance already listens on {}", sock.display());
                return;
            }
            let _ = std::fs::remove_file(&sock);
        }
        let listener = match UnixListener::bind(&sock) {
            Ok(l) => l,
            Err(e) => {
                log::warn!("ipc: couldn't bind {}: {e}", sock.display());
                return;
            }
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600));
        }
        let _ = std::thread::Builder::new().name("ipc-listener".into()).spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut stream) = conn else { continue };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                let mut line = String::new();
                let ok = BufReader::new(&stream).read_line(&mut line).is_ok();
                let trimmed = line.trim().to_string();
                if ok && !trimmed.is_empty() && manga_core::deeplink::is_deep_link_url(&trimmed, false) {
                    send(Msg::DeepLink(trimmed));
                    let _ = stream.write_all(b"OK\n");
                    let _ = stream.flush();
                } else {
                    let _ = stream.write_all(b"NO\n");
                }
            }
        });
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn register_windows_protocol(_exe: &Path) {}
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::host::Msg;
    use sha2::{Digest, Sha256};
    use std::ffi::OsStr;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::time::Duration;

    type Handle = isize;
    type Hkey = isize;
    const INVALID_HANDLE_VALUE: Handle = -1;
    const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const PIPE_UNLIMITED_INSTANCES: u32 = 255;
    const ERROR_PIPE_CONNECTED: u32 = 535;
    const ASFW_ANY: u32 = 0xFFFF_FFFF;
    const HKEY_CURRENT_USER: Hkey = -2147483647; // 0x80000001
    const REG_SZ: u32 = 1;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: u32,
            pipe_mode: u32,
            max_instances: u32,
            out_buffer_size: u32,
            in_buffer_size: u32,
            default_timeout: u32,
            security_attributes: *mut core::ffi::c_void,
        ) -> Handle;
        fn ConnectNamedPipe(pipe: Handle, overlapped: *mut core::ffi::c_void) -> i32;
        fn DisconnectNamedPipe(pipe: Handle) -> i32;
        fn ReadFile(
            file: Handle,
            buffer: *mut u8,
            bytes_to_read: u32,
            bytes_read: *mut u32,
            overlapped: *mut core::ffi::c_void,
        ) -> i32;
        fn WriteFile(
            file: Handle,
            buffer: *const u8,
            bytes_to_write: u32,
            bytes_written: *mut u32,
            overlapped: *mut core::ffi::c_void,
        ) -> i32;
        fn FlushFileBuffers(file: Handle) -> i32;
        fn CloseHandle(object: Handle) -> i32;
        fn GetLastError() -> u32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn AllowSetForegroundWindow(process_id: u32) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegCreateKeyExW(
            key: Hkey,
            sub_key: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            desired: u32,
            security: *const core::ffi::c_void,
            result: *mut Hkey,
            disposition: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            key: Hkey,
            value_name: *const u16,
            reserved: u32,
            ty: u32,
            data: *const u8,
            cb_data: u32,
        ) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
    }

    fn wide_nul(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn pipe_name(data_dir: &Path) -> String {
        let mut h = Sha256::new();
        h.update(data_dir.to_string_lossy().to_lowercase().as_bytes());
        let d = h.finalize();
        let hex: String = d[..8].iter().map(|b| format!("{b:02x}")).collect();
        format!(r"\\.\pipe\holo-manga-{hex}")
    }

    pub fn try_forward(data_dir: &Path, url: &str) -> bool {
        let name = pipe_name(data_dir);
        let Ok(mut f) = std::fs::OpenOptions::new().read(true).write(true).open(&name) else {
            return false;
        };
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY);
        }
        if f.write_all(format!("{url}\n").as_bytes()).is_err() {
            return false;
        }
        let _ = f.flush();
        let mut buf = [0u8; 3];
        let _ = std::thread::sleep(Duration::from_millis(10));
        f.read(&mut buf).is_ok_and(|n| n >= 2 && &buf[..2] == b"OK")
    }

    pub fn start_listener(data_dir: &Path, send: Sender) {
        let name = pipe_name(data_dir);
        let wname = wide_nul(&name);
        let _ = std::thread::Builder::new().name("ipc-listener".into()).spawn(move || {
            loop {
                let pipe = unsafe {
                    CreateNamedPipeW(
                        wname.as_ptr(),
                        PIPE_ACCESS_DUPLEX,
                        PIPE_TYPE_BYTE | PIPE_WAIT,
                        PIPE_UNLIMITED_INSTANCES,
                        4096,
                        8192,
                        0,
                        std::ptr::null_mut(),
                    )
                };
                if pipe == INVALID_HANDLE_VALUE {
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
                let connected = unsafe { ConnectNamedPipe(pipe, std::ptr::null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED };
                if connected {
                    let mut buf = vec![0u8; 4096];
                    let mut read = 0u32;
                    let ok = unsafe { ReadFile(pipe, buf.as_mut_ptr(), buf.len() as u32, &mut read, std::ptr::null_mut()) != 0 };
                    let reply: &[u8] = if ok && read > 0 {
                        let s = String::from_utf8_lossy(&buf[..read as usize]).trim().to_string();
                        if manga_core::deeplink::is_deep_link_url(&s, false) {
                            send(Msg::DeepLink(s));
                            b"OK\n"
                        } else {
                            b"NO\n"
                        }
                    } else {
                        b"NO\n"
                    };
                    let mut written = 0u32;
                    unsafe {
                        WriteFile(pipe, reply.as_ptr(), reply.len() as u32, &mut written, std::ptr::null_mut());
                        FlushFileBuffers(pipe);
                        DisconnectNamedPipe(pipe);
                    }
                }
                unsafe {
                    CloseHandle(pipe);
                }
            }
        });
    }

    fn reg_set_sz(sub_key: &str, name: Option<&str>, value: &str) {
        const KEY_WRITE: u32 = 0x20006;
        let sk = wide_nul(sub_key);
        let mut hkey: Hkey = 0;
        let mut disp: u32 = 0;
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sk.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                &mut disp,
            )
        };
        if rc != 0 {
            return;
        }
        let wn = name.map(wide_nul);
        let wv = wide_nul(value);
        let cb = (wv.len() * 2) as u32;
        unsafe {
            RegSetValueExW(
                hkey,
                wn.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                0,
                REG_SZ,
                wv.as_ptr() as *const u8,
                cb,
            );
            RegCloseKey(hkey);
        }
    }

    pub fn register_windows_protocol(exe: &Path) {
        let exe_str = exe.to_string_lossy();
        reg_set_sz(r"Software\Classes\holomanga", None, "URL:Holo Manga Protocol");
        reg_set_sz(r"Software\Classes\holomanga", Some("URL Protocol"), "");
        reg_set_sz(r"Software\Classes\holomanga\DefaultIcon", None, &format!("{exe_str},0"));
        reg_set_sz(r"Software\Classes\holomanga\shell\open\command", None, &format!("\"{exe_str}\" \"%1\""));
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod sys {
    use super::*;
    pub fn try_forward(_data_dir: &Path, _url: &str) -> bool {
        false
    }
    pub fn start_listener(_data_dir: &Path, _send: Sender) {}
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn register_windows_protocol(_exe: &Path) {}
}

pub fn try_forward(data_dir: &Path, url: &str) -> bool {
    sys::try_forward(data_dir, url)
}

pub fn start_listener(data_dir: &Path, send: Sender) {
    sys::start_listener(data_dir, send);
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn register_windows_protocol(exe: &Path) {
    sys::register_windows_protocol(exe);
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::host::Msg;
    use std::sync::{Arc, Mutex};

    #[test]
    fn linux_unix_socket_forwards_deep_link() {
        let dir = std::env::temp_dir().join(format!("holo-ipc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let got: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let got_c = got.clone();
        start_listener(&dir, Arc::new(move |m| {
            if let Msg::DeepLink(u) = m {
                got_c.lock().unwrap().push(u);
            }
        }));
        std::thread::sleep(std::time::Duration::from_millis(50));
        let url = "holomanga://add-repo?url=https://example.com/index.json";
        assert!(try_forward(&dir, url));
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(*got.lock().unwrap(), vec![url.to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
