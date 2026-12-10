//! A small CONNECT proxy on the loopback, for the app's web view: the system's web view looks host names up
//! itself, and on a network whose lookup answers wrongly every such page stays blank. The view is pointed at this
//! proxy (when the setting is not Off); it asks for `CONNECT host:port`, the host name is resolved through the same
//! lookup as the rest of the app, and the bytes are passed through untouched, so the page's encryption stays between
//! the view and the site: nothing is read, kept or changed here.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use crate::Fallback;

/// Starts the proxy for the app's shared lookup; returns the loopback port.
pub fn start() -> io::Result<u16> {
    serve(TcpListener::bind("127.0.0.1:0")?, crate::shared())
}

/// Serves on `listener` with `lookup`; returns the port. (The tests use their own lookup.)
pub fn serve(listener: TcpListener, lookup: &'static Fallback) -> io::Result<u16> {
    let port = listener.local_addr()?.port();
    std::thread::Builder::new().name("web-proxy".into()).spawn(move || {
        for c in listener.incoming().flatten() {
            let _ = std::thread::Builder::new().name("web-proxy-conn".into()).spawn(move || handle(c, lookup));
        }
    })?;
    Ok(port)
}

fn handle(mut client: TcpStream, lookup: &Fallback) {
    let _ = client.set_read_timeout(Some(Duration::from_secs(15)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 8192 {
            return;
        }
        match client.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if !method.eq_ignore_ascii_case("CONNECT") {
        let _ = client.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    let Some((host, port)) = target.rsplit_once(':').and_then(|(h, p)| Some((h.trim_matches(['[', ']']), p.parse::<u16>().ok()?))) else {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    let Some(upstream) = connect(host, port, lookup) else {
        log::info!("web proxy: could not reach {host}");
        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    if client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").is_err() {
        return;
    }
    let _ = client.set_read_timeout(None);
    // What the view sent after its request line (it may already have started the handshake).
    let mut up = upstream;
    if buf.len() > end && up.write_all(&buf[end..]).is_err() {
        return;
    }
    pipe(client, up);
}

/// Resolves `host` and connects; when every address is refused, the lookup is told to distrust its answer and asks again once.
fn connect(host: &str, port: u16, lookup: &Fallback) -> Option<TcpStream> {
    for attempt in 0..2 {
        let addrs: Vec<IpAddr> = match host.parse::<IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => lookup.lookup(host).ok()?,
        };
        for ip in addrs {
            if let Ok(s) = TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_secs(10)) {
                return Some(s);
            }
        }
        if attempt == 0 && !lookup.distrust(host) {
            return None;
        }
    }
    None
}

fn pipe(a: TcpStream, b: TcpStream) {
    let (Ok(a2), Ok(b2)) = (a.try_clone(), b.try_clone()) else { return };
    let t = std::thread::spawn(move || copy(a2, b2));
    copy(b, a);
    let _ = t.join();
}

fn copy(mut from: TcpStream, mut to: TcpStream) {
    let mut buf = [0u8; 16 * 1024];
    loop {
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    let _ = to.shutdown(std::net::Shutdown::Write);
    let _ = from.shutdown(std::net::Shutdown::Read);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mode;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static ASKED: AtomicUsize = AtomicUsize::new(0);

    fn lookup() -> &'static Fallback {
        // The "system" answers wrongly (a block page's address); the secure one is right.
        Box::leak(Box::new(Fallback::new(
            Box::new(|| Mode::Fallback),
            Box::new(|h| {
                ASKED.fetch_add(1, Ordering::SeqCst);
                if h == "site.test" { Ok(vec!["127.0.0.2".parse().unwrap()]) } else { Err("no such host".into()) }
            }),
            Box::new(|h| if h == "site.test" { Ok(vec!["127.0.0.1".parse().unwrap()]) } else { Err("no such host".into()) }),
        )))
    }

    fn site() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut b = [0u8; 64];
                    while let Ok(n) = c.read(&mut b) {
                        if n == 0 || c.write_all(&b[..n]).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        port
    }

    fn proxy() -> u16 {
        serve(TcpListener::bind("127.0.0.1:0").unwrap(), lookup()).unwrap()
    }

    #[test]
    fn a_host_the_system_answers_wrongly_is_resolved_through_the_secure_lookup_and_bytes_pass_untouched() {
        let (p, s) = (proxy(), site());
        let mut c = TcpStream::connect(("127.0.0.1", p)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(format!("CONNECT site.test:{s} HTTP/1.1\r\nHost: site.test:{s}\r\n\r\n").as_bytes()).unwrap();
        let mut head = [0u8; 39];
        c.read_exact(&mut head).unwrap();
        assert!(String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200"));
        // A byte string that is not text, as an encrypted stream is.
        let payload: Vec<u8> = (0u8..=255).collect();
        c.write_all(&payload).unwrap();
        let mut back = vec![0u8; 256];
        c.read_exact(&mut back).unwrap();
        assert_eq!(back, payload, "the bytes come back exactly as sent");
        assert!(ASKED.load(Ordering::SeqCst) >= 1);
    }

    #[test]
    fn what_cannot_be_resolved_or_is_not_a_connect_is_refused_plainly() {
        let p = proxy();
        let ask = |req: &str| {
            let mut c = TcpStream::connect(("127.0.0.1", p)).unwrap();
            c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            c.write_all(req.as_bytes()).unwrap();
            let mut out = String::new();
            let mut b = [0u8; 256];
            if let Ok(n) = c.read(&mut b) {
                out = String::from_utf8_lossy(&b[..n]).into_owned();
            }
            out
        };
        assert!(ask("CONNECT nowhere.test:443 HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 502"));
        assert!(ask("GET http://site.test/ HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 405"));
        assert!(ask("CONNECT nonsense HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 400"));
    }
}
