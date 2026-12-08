//! The short-lived listener a computer signs in through. It opens only during a sign-in, on this
//! computer's own address, and closes after one matching return or after its time limit.

use crate::secret::Token;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const LOOPBACK_PORT: u16 = 47821;
pub const LOOPBACK_WAIT: Duration = Duration::from_secs(300);
pub const SIGNED_IN_PAGE_WORDS: &str = "Signed in. You can close this tab.";

/// The only paths it answers.
const PATHS: [&str; 3] = ["/anilist", "/anilist/token", "/myanimelist"];

/// A running listener. Dropping it or calling `stop` closes it.
pub struct Loopback {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

fn html(body: &str) -> String {
    format!("<!doctype html><html><head><meta charset=\"utf-8\"><title>Holo Manga</title></head><body>{body}</body></html>")
}

/// AniList puts its token after `#`, which a browser never sends to a server, so this page
/// sends it back to the listener.
fn anilist_page() -> String {
    html(
        "<p id=\"m\">Finishing sign-in...</p><script>\
var h=location.hash.replace(/^#/,'');\
if(h){fetch('/anilist/token?'+h).then(function(r){return r.text()}).then(function(t){document.open();document.write(t);document.close()})\
.catch(function(){document.getElementById('m').textContent='Sign-in could not be finished. Go back to Holo Manga and paste this address instead.'})}\
else{document.getElementById('m').textContent='Nothing to finish here. Go back to Holo Manga.'}\
</script>",
    )
}

fn reply(stream: &mut TcpStream, status: &str, body: &str) {
    let msg = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(msg.as_bytes());
    let _ = stream.flush();
}

/// Reads the first line of a request: the path and query of a GET, else None.
fn read_target(stream: &mut TcpStream) -> Option<String> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 512];
    while !buf.windows(2).any(|w| w == b"\r\n") && buf.len() < 8192 {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let line = buf.split(|&b| b == b'\r').next()?;
    let line = std::str::from_utf8(line).ok()?;
    let mut parts = line.split(' ');
    let (method, target) = (parts.next()?, parts.next()?);
    (method == "GET" && target.starts_with('/')).then(|| target.to_string())
}

impl Loopback {
    /// Opens the listener on `127.0.0.1:port` (0 picks a free port) and waits up to `wait`.
    /// A request whose path and query pass `accept` is sent out as
    /// `http://127.0.0.1:<port><path_and_query>` and ends the wait. A taken port is an error at once.
    pub fn start(
        port: u16,
        wait: Duration,
        accept: Box<dyn Fn(&str) -> bool + Send>,
    ) -> std::io::Result<(Loopback, Receiver<Token>)> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new().name("tracker-signin-listener".into()).spawn(move || {
            let deadline = Instant::now() + wait;
            while Instant::now() < deadline && !stop2.load(Ordering::Relaxed) {
                let mut stream = match listener.accept() {
                    Ok((s, _)) => s,
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                };
                let Some(target) = read_target(&mut stream) else { continue };
                let path = target.split('?').next().unwrap_or("");
                let has_query = target.contains('?');
                if !PATHS.contains(&path) {
                    reply(&mut stream, "404 Not Found", &html("Not found."));
                    continue;
                }
                if path == "/anilist" && !has_query {
                    reply(&mut stream, "200 OK", &anilist_page());
                    continue;
                }
                if !accept(&target) {
                    reply(&mut stream, "404 Not Found", &html("Not found."));
                    continue;
                }
                log::debug!("sign-in return arrived on {path}");
                let _ = tx.send(Token::new(format!("http://127.0.0.1:{port}{target}")));
                reply(&mut stream, "200 OK", &html(SIGNED_IN_PAGE_WORDS));
                break;
            }
            // The listener and the sender drop here: the port is free and the channel ends.
        })?;
        Ok((Loopback { port, stop, thread: Some(thread) }, rx))
    }

    /// The port it is on (useful when started with 0).
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn local_addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.port))
    }

    /// Closes it now.
    pub fn stop(mut self) {
        self.close();
    }

    fn close(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::RecvTimeoutError;

    fn get(port: u16, target: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write!(s, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    fn start(wait_ms: u64, accept: impl Fn(&str) -> bool + Send + 'static) -> (Loopback, Receiver<Token>) {
        Loopback::start(0, Duration::from_millis(wait_ms), Box::new(accept)).expect("start")
    }

    #[test]
    fn the_listener_accepts_one_matching_return() {
        let (l, rx) = start(10_000, |p| p.contains("state=ok"));
        let port = l.port();
        assert!(get(port, "/myanimelist?code=c&state=bad").starts_with("HTTP/1.1 404"));
        assert!(rx.try_recv().is_err());
        let ok = get(port, "/myanimelist?code=c&state=ok");
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains(SIGNED_IN_PAGE_WORDS));
        let got = rx.recv_timeout(Duration::from_secs(2)).expect("a return");
        assert_eq!(got.expose(), format!("http://127.0.0.1:{port}/myanimelist?code=c&state=ok"));
        // closed: a third request is refused
        let mut closed = false;
        for _ in 0..40 {
            if TcpStream::connect(("127.0.0.1", port)).is_err() {
                closed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(closed, "the listener stayed open after a return");
    }

    #[test]
    fn the_anilist_page_sends_back_what_follows_the_hash() {
        let (l, rx) = start(10_000, |p| p.contains("state=ok"));
        let port = l.port();
        let page = get(port, "/anilist");
        assert!(page.starts_with("HTTP/1.1 200"));
        assert!(page.contains("location.hash") && page.contains("/anilist/token"));
        assert!(rx.try_recv().is_err(), "the page alone is not a return");
        let r = get(port, "/anilist/token?access_token=t&state=ok");
        assert!(r.contains(SIGNED_IN_PAGE_WORDS));
        let got = rx.recv_timeout(Duration::from_secs(2)).expect("a return");
        assert_eq!(got.expose(), format!("http://127.0.0.1:{port}/anilist/token?access_token=t&state=ok"));
    }

    #[test]
    fn other_paths_and_other_methods_get_nothing() {
        let (l, rx) = start(10_000, |_| true);
        let port = l.port();
        assert!(get(port, "/").starts_with("HTTP/1.1 404"));
        assert!(get(port, "/anilist/../etc?state=ok").starts_with("HTTP/1.1 404"));
        assert!(get(port, "/myanimelist/extra?state=ok").starts_with("HTTP/1.1 404"));
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write!(s, "POST /myanimelist?state=ok HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        assert!(!out.starts_with("HTTP/1.1 200"));
        assert!(matches!(rx.try_recv(), Err(_)));
    }

    #[test]
    fn the_listener_gives_up_after_its_wait() {
        let (l, rx) = start(300, |_| true);
        let port = l.port();
        let t = Instant::now();
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap_err(), RecvTimeoutError::Disconnected);
        assert!(t.elapsed() < Duration::from_secs(1));
        assert!(TcpListener::bind(("127.0.0.1", port)).is_ok(), "the port was not freed");
    }

    #[test]
    fn stopping_closes_it_at_once() {
        let (l, rx) = start(60_000, |_| true);
        let port = l.port();
        l.stop();
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap_err(), RecvTimeoutError::Disconnected);
        assert!(TcpListener::bind(("127.0.0.1", port)).is_ok());
    }

    #[test]
    fn a_taken_port_fails_at_once() {
        let taken = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        assert!(Loopback::start(port, Duration::from_secs(1), Box::new(|_| true)).is_err());
    }

    #[test]
    fn only_this_computer_can_reach_it() {
        let (l, _rx) = start(1000, |_| true);
        assert_eq!(l.local_addr().ip().to_string(), "127.0.0.1");
    }

    #[test]
    fn the_shipped_port_and_words_are_fixed() {
        assert_eq!(LOOPBACK_PORT, 47821);
        assert_eq!(LOOPBACK_WAIT, Duration::from_secs(300));
    }
}
