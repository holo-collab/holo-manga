//! A small CONNECT proxy on the loopback, for the app's web view: the system's web view looks host names up
//! itself, and on a network whose lookup answers wrongly every such page stays blank. The view is pointed at this
//! proxy (when the setting is not Off); it asks for `CONNECT host:port`, the host name is resolved through the same
//! lookup as the rest of the app, and the bytes are passed through untouched, so the page's encryption stays between
//! the view and the site: nothing is read, kept or changed here.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::Fallback;

/// A running loopback CONNECT proxy whose liveness can be checked and stopped on demand.
pub struct ProxyHandle {
    port: u16,
    alive: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl ProxyHandle {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Release);
        let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
        let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(100));
    }
}

/// Starts the proxy for the app's shared lookup; returns a handle to its loopback listener.
pub fn start_managed() -> io::Result<ProxyHandle> {
    serve_managed(TcpListener::bind("127.0.0.1:0")?, crate::shared())
}

/// Starts the proxy for the app's shared lookup; returns the loopback port.
pub fn start() -> io::Result<u16> {
    start_managed().map(|h| h.port())
}

fn set_proxy_qos() {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        let qos = if cfg!(target_os = "ios") { 0x09 } else { 0x11 }; // QOS_CLASS_BACKGROUND (E-cores) on iOS, UTILITY on macOS
        unsafe {
            let _ = pthread_set_qos_class_self_np(qos, 0);
        }
    }
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        unsafe {
            let _ = setpriority(0, 0, 6);
        }
    }
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32;
        }
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), -1);
        }
    }
}

/// Serves on `listener` with `lookup`; returns a handle that reports liveness and supports clean shutdown.
pub fn serve_managed(listener: TcpListener, lookup: &'static Fallback) -> io::Result<ProxyHandle> {
    let port = listener.local_addr()?.port();
    let alive = Arc::new(AtomicBool::new(true));
    let stop = Arc::new(AtomicBool::new(false));
    let alive_bg = alive.clone();
    let stop_bg = stop.clone();
    std::thread::Builder::new().name("web-proxy".into()).spawn(move || {
        set_proxy_qos();
        let mut consec_err = 0u32;
        loop {
            if stop_bg.load(Ordering::Acquire) {
                break;
            }
            match listener.accept() {
                Ok((c, _)) => {
                    consec_err = 0;
                    if stop_bg.load(Ordering::Acquire) {
                        break;
                    }
                    let _ = std::thread::Builder::new().name("web-proxy-conn".into()).spawn(move || {
                        set_proxy_qos();
                        handle(c, lookup);
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    consec_err += 1;
                    if stop_bg.load(Ordering::Acquire) || consec_err >= 5 {
                        log::warn!("web proxy accept failed ({e}); stopping listener on port {port}");
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        alive_bg.store(false, Ordering::Release);
    })?;
    Ok(ProxyHandle { port, alive, stop })
}

/// Serves on `listener` with `lookup`; returns the port. (The tests use their own lookup.)
pub fn serve(listener: TcpListener, lookup: &'static Fallback) -> io::Result<u16> {
    serve_managed(listener, lookup).map(|h| h.port())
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

/// Interleaves IPv6 and IPv4 addresses (RFC 8305 Happy Eyeballs ordering) so neither
/// IPv6-only NAT64/DNS64 networks nor IPv4-only networks are starved by address lists.
fn interleave_addrs(addrs: Vec<IpAddr>) -> Vec<IpAddr> {
    let mut v6 = Vec::new();
    let mut v4 = Vec::new();
    for ip in addrs {
        if ip.is_ipv6() {
            v6.push(ip);
        } else {
            v4.push(ip);
        }
    }
    let mut out = Vec::with_capacity(v6.len() + v4.len());
    let (mut i6, mut i4) = (v6.into_iter(), v4.into_iter());
    loop {
        match (i6.next(), i4.next()) {
            (Some(a), Some(b)) => {
                out.push(a);
                out.push(b);
            }
            (Some(a), None) => out.push(a),
            (None, Some(b)) => out.push(b),
            (None, None) => break,
        }
    }
    out
}

/// Resolves `host` and connects; when every address is refused, the lookup is told to distrust its answer and asks again once.
fn connect(host: &str, port: u16, lookup: &Fallback) -> Option<TcpStream> {
    for attempt in 0..2 {
        let addrs: Vec<IpAddr> = match host.parse::<IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => lookup.lookup(host).ok()?,
        };
        for ip in interleave_addrs(addrs).into_iter().take(6) {
            if let Ok(s) = TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_secs(4)) {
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
    let t = std::thread::Builder::new().name("web-proxy-pipe".into()).spawn(move || {
        set_proxy_qos();
        copy(a2, b2);
    });
    copy(b, a);
    if let Ok(t) = t {
        let _ = t.join();
    }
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

    #[test]
    fn managed_proxy_serves_and_shuts_down() {
        let s = site();
        let handle = serve_managed(TcpListener::bind("127.0.0.1:0").unwrap(), lookup()).unwrap();
        assert!(handle.is_alive());
        let mut c = TcpStream::connect(("127.0.0.1", handle.port())).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(format!("CONNECT site.test:{s} HTTP/1.1\r\nHost: site.test:{s}\r\n\r\n").as_bytes()).unwrap();
        let mut head = [0u8; 39];
        c.read_exact(&mut head).unwrap();
        assert!(String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200"));
        drop(c);

        handle.shutdown();
        for _ in 0..50 {
            if !handle.is_alive() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!handle.is_alive(), "proxy listener did not mark itself stopped within 500ms");
    }

    #[test]
    fn interleave_addrs_preserves_ipv6_for_nat64_networks() {
        let ips: Vec<IpAddr> = vec![
            "1.1.1.1".parse().unwrap(),
            "1.1.1.2".parse().unwrap(),
            "1.1.1.3".parse().unwrap(),
            "1.1.1.4".parse().unwrap(),
            "2606:4700::1".parse().unwrap(),
            "2606:4700::2".parse().unwrap(),
        ];
        let ordered = interleave_addrs(ips);
        assert!(ordered[0].is_ipv6(), "IPv6 must be tried first for NAT64/Happy Eyeballs");
        assert!(ordered[1].is_ipv4());
        assert!(ordered[2].is_ipv6());
        assert!(ordered[3].is_ipv4());
    }
}
