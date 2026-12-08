//! The short-lived listener a computer signs in through. It opens only during a sign-in, on this
//! computer's own address, and closes after one matching return or after its time limit.

use crate::secret::Token;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const LOOPBACK_PORT: u16 = 47821;
pub const LOOPBACK_WAIT: Duration = Duration::from_secs(300);
pub const SIGNED_IN_PAGE_WORDS: &str = "Signed in. You can close this tab.";

/// The only paths it answers: every site's registered desktop return path, and the one AniList's
/// page hands its token on at. A test keeps this in step with `clients::redirects`.
const PATHS: [&str; 8] = ["/anilist", "/anilist/token", "/myanimelist", "/shikimori", "/bangumi", "/hikka", "/mangabaka", "/comick"];

/// What the browser is told when a request reached the right path but is not the sign-in waiting.
pub const NOT_THIS_SIGN_IN_WORDS: &str = "This is not the sign-in Holo Manga is waiting for. Go back to Holo Manga and try again.";

/// A running listener. Dropping it or calling `stop` closes it.
pub struct Loopback {
    port: u16,
    stop: Arc<AtomicBool>,
    /// Set when the wait ran out with no return (not when it was stopped or got one).
    gave_up: Arc<AtomicBool>,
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

/// Answers one connection. A return that passes `accept` is sent out and ends the wait; anything
/// else (a favicon, a wrong check value, a page of its own) is answered and leaves the wait alone.
fn serve(mut stream: TcpStream, port: u16, accept: &(dyn Fn(&str) -> bool + Send + Sync), tx: &Sender<Token>, done: &AtomicBool) {
    let Some(target) = read_target(&mut stream) else { return };
    let path = target.split(['?', '#']).next().unwrap_or("");
    let has_query = target.contains('?');
    if !PATHS.contains(&path) {
        reply(&mut stream, "404 Not Found", &html("Not found."));
        return;
    }
    if path == "/anilist" && !has_query {
        reply(&mut stream, "200 OK", &anilist_page());
        return;
    }
    if !accept(&target) {
        reply(&mut stream, "400 Bad Request", &html(NOT_THIS_SIGN_IN_WORDS));
        return;
    }
    // One return only: a second one racing in finds the wait already over.
    if done.swap(true, Ordering::SeqCst) {
        reply(&mut stream, "400 Bad Request", &html(NOT_THIS_SIGN_IN_WORDS));
        return;
    }
    log::debug!("sign-in return arrived on {path}");
    let _ = tx.send(Token::new(format!("http://127.0.0.1:{port}{target}")));
    reply(&mut stream, "200 OK", &html(SIGNED_IN_PAGE_WORDS));
}

impl Loopback {
    /// Opens the listener on `127.0.0.1:port` (0 picks a free port) and waits up to `wait`.
    /// A request whose path and query pass `accept` is sent out as
    /// `http://127.0.0.1:<port><path_and_query>` and ends the wait. A taken port is an error at once.
    pub fn start(
        port: u16,
        wait: Duration,
        accept: Box<dyn Fn(&str) -> bool + Send + Sync>,
    ) -> std::io::Result<(Loopback, Receiver<Token>)> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let gave_up = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let accept: Arc<dyn Fn(&str) -> bool + Send + Sync> = Arc::from(accept);
        let (stop2, gave_up2) = (stop.clone(), gave_up.clone());
        let thread = std::thread::Builder::new().name("tracker-signin-listener".into()).spawn(move || {
            let deadline = Instant::now() + wait;
            loop {
                if stop2.load(Ordering::Relaxed) || done.load(Ordering::Relaxed) {
                    break;
                }
                if Instant::now() >= deadline {
                    gave_up2.store(true, Ordering::Relaxed);
                    break;
                }
                match listener.accept() {
                    // Each connection is read on its own thread: a browser that opens a connection
                    // and says nothing (a preconnect) must not hold up the one that carries the return.
                    Ok((stream, _)) => {
                        let (accept, tx, done) = (accept.clone(), tx.clone(), done.clone());
                        let _ = std::thread::Builder::new().name("tracker-signin-conn".into()).spawn(move || serve(stream, port, &*accept, &tx, &done));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(25)),
                }
            }
            // The listener and the sender drop here: the port is free and the channel ends.
        })?;
        Ok((Loopback { port, stop, gave_up, thread: Some(thread) }, rx))
    }

    /// A flag that turns true if the wait ran out with no return. The worker reads it once the
    /// channel has ended, to tell a timeout from a stop or a return.
    pub fn gave_up_flag(&self) -> Arc<AtomicBool> {
        self.gave_up.clone()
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

    fn start(wait_ms: u64, accept: impl Fn(&str) -> bool + Send + Sync + 'static) -> (Loopback, Receiver<Token>) {
        Loopback::start(0, Duration::from_millis(wait_ms), Box::new(accept)).expect("start")
    }

    #[test]
    fn the_listener_accepts_one_matching_return() {
        let (l, rx) = start(10_000, |p| p.contains("state=ok"));
        let port = l.port();
        let bad = get(port, "/myanimelist?code=c&state=bad");
        assert!(bad.starts_with("HTTP/1.1 400") && bad.contains(NOT_THIS_SIGN_IN_WORDS), "{bad}");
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
    fn every_registered_desktop_return_path_is_answered() {
        let mut seen = 0;
        for (tracker, address) in crate::clients::redirects() {
            let Some(rest) = address.strip_prefix("http://127.0.0.1:47821") else { continue };
            seen += 1;
            assert!(PATHS.contains(&rest), "tracker {tracker}: {rest} is not answered by the listener");
        }
        assert_eq!(seen, 7, "one desktop return address per browser sign-in");
        assert!(PATHS.contains(&"/anilist/token"));
    }

    #[test]
    fn each_sites_real_return_shape_is_taken_whole() {
        let shapes = [
            "/hikka?reference=5f1c1f0e-8d3a-4c52-9a53-0c8f2f6f9a11",
            "/comick?code=made-up&state=made-up-state&iss=https%3A%2F%2Fcomick.dev%2Fapi%2Fauth",
            "/mangabaka?code=made-up&state=made-up-state&iss=https%3A%2F%2Fmangabaka.org%2Fauth",
            "/bangumi?code=made-up&state=made-up-state",
            "/shikimori?code=made-up&state=made-up-state",
        ];
        for shape in shapes {
            let (l, rx) = start(10_000, |_| true);
            let port = l.port();
            let page = get(port, shape);
            assert!(page.starts_with("HTTP/1.1 200") && page.contains(SIGNED_IN_PAGE_WORDS), "{shape}: {page}");
            let got = rx.recv_timeout(Duration::from_secs(2)).expect("a return");
            assert_eq!(got.expose(), format!("http://127.0.0.1:{port}{shape}"), "the address goes on exactly as it came, percent-codes and all");
        }
    }

    #[test]
    fn stray_browser_requests_do_not_get_in_the_way() {
        let (l, rx) = start(10_000, |p| p.contains("state=ok"));
        let port = l.port();
        // Connections that never say anything (a preconnect), held open while the real return comes.
        let idle: Vec<TcpStream> = (0..4).map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap()).collect();
        let t = Instant::now();
        assert!(get(port, "/favicon.ico").starts_with("HTTP/1.1 404"));
        assert!(get(port, "/").starts_with("HTTP/1.1 404"));
        let ok = get(port, "/comick?code=c&state=ok&iss=x");
        assert!(ok.contains(SIGNED_IN_PAGE_WORDS), "{ok}");
        assert!(t.elapsed() < Duration::from_millis(900), "stray connections held the return up for {:?}", t.elapsed());
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
        drop(idle);
    }

    #[test]
    fn a_second_return_after_the_first_is_not_sent_on() {
        let (l, rx) = start(10_000, |_| true);
        let port = l.port();
        let first = get(port, "/hikka?reference=a");
        assert!(first.contains(SIGNED_IN_PAGE_WORDS));
        let _ = get(port, "/hikka?reference=b");
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap().expose(), format!("http://127.0.0.1:{port}/hikka?reference=a"));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn running_out_of_time_is_told_apart_from_stopping() {
        let (l, rx) = start(200, |_| true);
        let flag = l.gave_up_flag();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap_err(), RecvTimeoutError::Disconnected);
        assert!(flag.load(Ordering::Relaxed));
        let (l, rx) = start(60_000, |_| true);
        let flag = l.gave_up_flag();
        l.stop();
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap_err(), RecvTimeoutError::Disconnected);
        assert!(!flag.load(Ordering::Relaxed), "a stop is not a timeout");
    }

    #[test]
    fn the_shipped_port_and_words_are_fixed() {
        assert_eq!(LOOPBACK_PORT, 47821);
        assert_eq!(LOOPBACK_WAIT, Duration::from_secs(300));
    }
}
