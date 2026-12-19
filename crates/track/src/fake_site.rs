//! A tiny stand-in for a list site, for tests: it answers the requests it gets in a fixed
//! order and records what it was asked. Loopback only.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// One answer. `Offline` closes the connection with no reply; `Same` repeats the last answer;
/// `Late` answers after that many milliseconds.
#[derive(Clone, Copy, Debug)]
pub enum FakeAnswer {
    Json(u16, &'static str),
    Late(u64, u16, &'static str),
    TooMany(u64),
    Offline,
    Same,
}

pub struct FakeSite {
    pub addr: SocketAddr,
    /// `"<METHOD> <path and query>"` of every request, in order.
    pub seen: Arc<Mutex<Vec<String>>>,
    /// The body of every request, in the same order (empty for none).
    pub bodies: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

fn read_request(s: &mut TcpStream) -> Option<(String, String)> {
    s.set_nonblocking(false).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let first = head.lines().next()?.to_string();
    let mut parts = first.split(' ');
    let line = format!("{} {}", parts.next()?, parts.next()?);
    let len = head
        .lines()
        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
        .unwrap_or(0);
    while buf.len() < head_end + len {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let body = String::from_utf8_lossy(&buf[head_end..buf.len().min(head_end + len)]).to_string();
    Some((line, body))
}

impl FakeSite {
    pub fn start(answers: Vec<FakeAnswer>) -> FakeSite {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind the fake site");
        listener.set_nonblocking(true).expect("non-blocking");
        let addr = listener.local_addr().expect("address");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (seen2, bodies2, stop2) = (seen.clone(), bodies.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            let mut n = 0usize;
            let mut last = FakeAnswer::Json(404, "{}");
            while !stop2.load(Ordering::Relaxed) {
                let mut s = match listener.accept() {
                    Ok((s, _)) => s,
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                };
                let Some((line, body)) = read_request(&mut s) else { continue };
                seen2.lock().unwrap().push(line);
                bodies2.lock().unwrap().push(body);
                let mut a = answers.get(n).copied().unwrap_or(last);
                n += 1;
                if matches!(a, FakeAnswer::Same) {
                    a = last;
                }
                last = a;
                if let FakeAnswer::Late(ms, ..) = a {
                    std::thread::sleep(Duration::from_millis(ms));
                }
                let reply = match a {
                    FakeAnswer::Offline | FakeAnswer::Same => continue,
                    FakeAnswer::Json(status, body) | FakeAnswer::Late(_, status, body) => format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ),
                    FakeAnswer::TooMany(wait) => {
                        format!("HTTP/1.1 429 Too Many Requests\r\nRetry-After: {wait}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}")
                    }
                };
                let _ = s.write_all(reply.as_bytes());
                let _ = s.flush();
            }
        });
        FakeSite { addr, seen, bodies, stop, thread: Some(thread) }
    }

    /// How many requests it has had.
    pub fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

impl Drop for FakeSite {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{HttpRequest, Net, RedirectNet};

    fn get(site: &FakeSite, path: &str) -> Result<crate::http::HttpReply, String> {
        RedirectNet { to: site.addr }.send(&HttpRequest { method: "GET", url: format!("https://x.test{path}"), headers: vec![], body: None, via_source: None, timeout_s: None })
    }

    #[test]
    fn it_answers_in_order_repeats_the_last_and_records() {
        let site = FakeSite::start(vec![FakeAnswer::Json(200, "{\"a\":1}"), FakeAnswer::TooMany(7), FakeAnswer::Offline, FakeAnswer::Json(201, "z"), FakeAnswer::Same]);
        let r = get(&site, "/one?x=1").unwrap();
        assert_eq!((r.status, r.body.as_str()), (200, "{\"a\":1}"));
        let r = get(&site, "/two").unwrap();
        assert_eq!((r.status, r.retry_after_s), (429, Some(7)));
        assert!(get(&site, "/three").is_err());
        assert_eq!(get(&site, "/four").unwrap().status, 201);
        assert_eq!(get(&site, "/five").unwrap().status, 201);
        assert_eq!(get(&site, "/six").unwrap().status, 201);
        assert_eq!(site.seen.lock().unwrap()[0], "GET /one?x=1");
        assert_eq!(site.count(), 6);
    }

    #[test]
    fn it_records_bodies() {
        let site = FakeSite::start(vec![FakeAnswer::Json(200, "{}")]);
        let r = HttpRequest { method: "POST", url: "https://x.test/".into(), headers: vec![], body: Some("hello=1".into()), via_source: None, timeout_s: None };
        RedirectNet { to: site.addr }.send(&r).unwrap();
        assert_eq!(site.bodies.lock().unwrap()[0], "hello=1");
    }
}
