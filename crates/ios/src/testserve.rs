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
            // A player asks for pieces of a file (and seeks) with Range: answered as a real server does.
            let range = head
                .lines()
                .find_map(|l| l.to_ascii_lowercase().strip_prefix("range: bytes=").map(str::to_string))
                .and_then(|r| {
                    let (a, z) = r.trim().split_once('-')?;
                    let start: usize = a.parse().ok()?;
                    let end: usize = z.parse().ok().unwrap_or(b.len().saturating_sub(1)).min(b.len().saturating_sub(1));
                    (start <= end).then_some((start, end))
                });
            match range {
                Some((start, end)) => {
                    let _ = c.write_all(format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n", end - start + 1, b.len()).as_bytes());
                    let _ = c.write_all(&b[start..=end]);
                }
                None => {
                    let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n", b.len()).as_bytes());
                    let _ = c.write_all(&b);
                }
            }
        }
        Err(_) => {
            let _ = c.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(dir: &Path, request: &str) -> Vec<u8> {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = l.local_addr().unwrap();
        let d = dir.to_path_buf();
        let t = std::thread::spawn(move || one(l.accept().unwrap().0, &d));
        let mut c = TcpStream::connect(addr).unwrap();
        c.write_all(request.as_bytes()).unwrap();
        let mut out = Vec::new();
        c.read_to_end(&mut out).unwrap();
        t.join().unwrap();
        out
    }

    #[test]
    fn a_range_is_answered_with_that_piece_and_a_plain_get_with_the_whole_file() {
        let d = std::env::temp_dir().join(format!("holo-serve-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("f.bin"), b"0123456789").unwrap();
        let whole = ask(&d, "GET /f.bin HTTP/1.1\r\n\r\n");
        assert!(whole.starts_with(b"HTTP/1.1 200") && whole.ends_with(b"0123456789"));
        let piece = ask(&d, "GET /f.bin HTTP/1.1\r\nRange: bytes=2-4\r\n\r\n");
        let text = String::from_utf8_lossy(&piece).to_string();
        assert!(text.starts_with("HTTP/1.1 206") && text.contains("Content-Range: bytes 2-4/10") && text.ends_with("234"), "{text}");
        let open = ask(&d, "GET /f.bin HTTP/1.1\r\nRange: bytes=7-\r\n\r\n");
        assert!(String::from_utf8_lossy(&open).ends_with("789"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
