//! Test aid (`--serve=@docs/folder:PORT`): serves a folder of the app's Documents on this device's own
//! loopback address, so an extension list can be added the way the app's rule allows ("one on this very
//! device"): `http://127.0.0.1:PORT/index.json`. Nothing here is reachable from other devices.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};

pub fn start(dir: PathBuf, port: u16) {
    let Ok(l) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)) else {
        log::info!("serve: port {port} is taken");
        return;
    };
    log::info!("serve: {} on 127.0.0.1:{port}", dir.display());
    let _ = std::thread::Builder::new().name("test-serve".into()).spawn(move || {
        for c in l.incoming().flatten() {
            let dir = dir.clone();
            let _ = std::thread::spawn(move || one(c, &dir));
        }
    });
}

fn one(mut c: TcpStream, dir: &Path) {
    let mut buf = [0u8; 2048];
    let n = c.read(&mut buf).unwrap_or(0);
    let head = String::from_utf8_lossy(&buf[..n]);
    let path = head.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').split('?').next().unwrap_or("").replace("%20", " ");
    if path.contains("..") {
        let _ = c.write_all(b"HTTP/1.1 400 Bad\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    match std::fs::read(dir.join(&path)) {
        Ok(b) => {
            let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len()).as_bytes());
            let _ = c.write_all(&b);
        }
        Err(_) => {
            let _ = c.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    }
}
