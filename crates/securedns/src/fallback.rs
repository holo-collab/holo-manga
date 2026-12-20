//! When the app asks a secure lookup service for a site's address, and what it remembers. A port of
//! the Android app's `FallbackDns` (the same rules, so both phones behave alike).

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    /// The system's lookup first; the secure service when that fails.
    Fallback,
    Always,
}

impl Mode {
    pub fn of(n: u8) -> Mode {
        match n {
            0 => Mode::Off,
            2 => Mode::Always,
            _ => Mode::Fallback,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Cloudflare,
    Google,
    Quad9,
}

impl Provider {
    pub fn of(n: u8) -> Provider {
        match n {
            1 => Provider::Google,
            2 => Provider::Quad9,
            _ => Provider::Cloudflare,
        }
    }
    /// Primary endpoint reached by fixed IPv4 address (no DNS needed on IPv4 networks).
    pub fn url(self) -> &'static str {
        self.urls()[0]
    }

    /// Ordered DoH endpoints: direct IPv4 literal, direct IPv6 literal, and hostname fallback
    /// so DoH still works on IPv6-only NAT64/DNS64 networks (such as Apple App Review).
    pub fn urls(self) -> &'static [&'static str] {
        match self {
            Provider::Cloudflare => &[
                "https://1.1.1.1/dns-query",
                "https://[2606:4700:4700::1111]/dns-query",
                "https://cloudflare-dns.com/dns-query",
            ],
            Provider::Google => &[
                "https://8.8.8.8/dns-query",
                "https://[2001:4860:4860::8888]/dns-query",
                "https://dns.google/dns-query",
            ],
            Provider::Quad9 => &[
                "https://9.9.9.9/dns-query",
                "https://[2620:fe::fe]/dns-query",
                "https://dns.quad9.net/dns-query",
            ],
        }
    }
}

type Lookup = Box<dyn Fn(&str) -> Result<Vec<IpAddr>, String> + Send + Sync>;

struct Entry {
    addrs: Vec<IpAddr>,
    at: Instant,
    mode: Mode,
    secure: bool,
}

pub struct Fallback {
    mode: Box<dyn Fn() -> Mode + Send + Sync>,
    system: Lookup,
    secure: Lookup,
    now: Box<dyn Fn() -> Instant + Send + Sync>,
    pause: Box<dyn Fn(Duration) + Send + Sync>,
    ttl: Duration,
    retry_pause: Duration,
    cache: Mutex<HashMap<String, Entry>>,
    distrusted: Mutex<HashMap<String, Instant>>,
    locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl Fallback {
    pub fn new(mode: Box<dyn Fn() -> Mode + Send + Sync>, system: Lookup, secure: Lookup) -> Fallback {
        Fallback {
            mode,
            system,
            secure,
            now: Box::new(Instant::now),
            pause: Box::new(std::thread::sleep),
            ttl: Duration::from_secs(600),
            retry_pause: Duration::from_millis(600),
            cache: Mutex::new(HashMap::new()),
            distrusted: Mutex::new(HashMap::new()),
            locks: Mutex::new(HashMap::new()),
        }
    }

    pub fn clear(&self) {
        self.cache.lock().unwrap().clear();
        self.distrusted.lock().unwrap().clear();
    }

    /// A connection to an address this lookup gave was refused. Some carriers answer the system's lookup
    /// with the address of a block page, so it "works" and the secure one is never asked. In "On failure"
    /// mode the next lookup of `host` asks the secure service first. True when that changes anything,
    /// so the caller can try once more.
    pub fn distrust(&self, host: &str) -> bool {
        if (self.mode)() != Mode::Fallback {
            return false;
        }
        let mut cache = self.cache.lock().unwrap();
        if cache.get(host).is_some_and(|e| e.secure) {
            return false;
        }
        let mut d = self.distrusted.lock().unwrap();
        let now = (self.now)();
        if d.get(host).is_some_and(|t| now.saturating_duration_since(*t) < self.ttl) {
            return false;
        }
        d.insert(host.to_string(), now);
        cache.remove(host);
        true
    }

    pub fn lookup(&self, host: &str) -> Result<Vec<IpAddr>, String> {
        let m = (self.mode)();
        if let Some(a) = self.cached(host, m) {
            return Ok(a);
        }
        let lock = self.locks.lock().unwrap().entry(host.to_string()).or_default().clone();
        let _one_at_a_time = lock.lock().unwrap();
        // Another caller may have answered while this one waited.
        if let Some(a) = self.cached(host, m) {
            return Ok(a);
        }
        let wary = m == Mode::Fallback && self.distrusted.lock().unwrap().get(host).is_some_and(|t| (self.now)().saturating_duration_since(*t) < self.ttl);
        let (addrs, secure) = self.resolve(host, m, wary)?;
        self.cache.lock().unwrap().insert(host.to_string(), Entry { addrs: addrs.clone(), at: (self.now)(), mode: m, secure });
        Ok(addrs)
    }

    fn cached(&self, host: &str, m: Mode) -> Option<Vec<IpAddr>> {
        let c = self.cache.lock().unwrap();
        let e = c.get(host)?;
        (e.mode == m && (self.now)().saturating_duration_since(e.at) < self.ttl).then(|| e.addrs.clone())
    }

    fn via_secure(&self, host: &str) -> Result<Vec<IpAddr>, String> {
        let l = (self.secure)(host)?;
        if l.is_empty() {
            return Err(format!("Unable to resolve host \"{host}\": no address"));
        }
        log::info!("secure lookup answered for {host}");
        Ok(l)
    }

    fn via_system(&self, host: &str) -> Result<Vec<IpAddr>, String> {
        let l = (self.system)(host)?;
        if l.is_empty() { Err(format!("Unable to resolve host \"{host}\": no address")) } else { Ok(l) }
    }

    fn resolve(&self, host: &str, m: Mode, wary: bool) -> Result<(Vec<IpAddr>, bool), String> {
        let mut first: Option<String> = None;
        // One more try after a short pause: a lookup that fails once often works a moment later.
        for round in 0..2 {
            if round == 1 {
                (self.pause)(self.retry_pause);
            }
            let r = match m {
                Mode::Always => self.via_secure(host).map(|a| (a, true)),
                Mode::Off => self.via_system(host).map(|a| (a, false)),
                Mode::Fallback if wary => match self.via_secure(host) {
                    Ok(a) => Ok((a, true)),
                    Err(e) => {
                        first.get_or_insert(e);
                        self.via_system(host).map(|a| (a, false))
                    }
                },
                Mode::Fallback => match self.via_system(host) {
                    Ok(a) => Ok((a, false)),
                    Err(e) => {
                        first.get_or_insert(e);
                        self.via_secure(host).map(|a| (a, true))
                    }
                },
            };
            match r {
                Ok(v) => return Ok(v),
                Err(e) => {
                    first.get_or_insert(e);
                }
            }
        }
        Err(first.unwrap_or_else(|| format!("Unable to resolve host \"{host}\"")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    struct Rig {
        d: Fallback,
        sys: Arc<AtomicUsize>,
        sec: Arc<AtomicUsize>,
        mode: Arc<AtomicU8>,
        clock: Arc<Mutex<Instant>>,
    }

    /// `sys` and `sec` are what each service answers (None: fails).
    fn rig(m: Mode, sys: Option<&'static str>, sec: Option<&'static str>) -> Rig {
        let (sc, ec) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let mode = Arc::new(AtomicU8::new(match m { Mode::Off => 0, Mode::Fallback => 1, Mode::Always => 2 }));
        let clock = Arc::new(Mutex::new(Instant::now()));
        let (s2, e2, m2, c2) = (sc.clone(), ec.clone(), mode.clone(), clock.clone());
        let mut d = Fallback::new(
            Box::new(move || Mode::of(m2.load(Ordering::SeqCst))),
            Box::new(move |_| {
                s2.fetch_add(1, Ordering::SeqCst);
                sys.map(|a| vec![ip(a)]).ok_or("Unable to resolve host: No address associated".to_string())
            }),
            Box::new(move |_| {
                e2.fetch_add(1, Ordering::SeqCst);
                sec.map(|a| vec![ip(a)]).ok_or("the secure lookup failed".to_string())
            }),
        );
        d.now = Box::new(move || *c2.lock().unwrap());
        d.pause = Box::new(|_| {});
        Rig { d, sys: sc, sec: ec, mode, clock }
    }

    #[test]
    fn on_failure_asks_the_secure_service_only_when_the_systems_fails() {
        let r = rig(Mode::Fallback, Some("1.1.1.1"), Some("2.2.2.2"));
        assert_eq!(r.d.lookup("site.example").unwrap(), vec![ip("1.1.1.1")]);
        assert_eq!(r.sec.load(Ordering::SeqCst), 0);
        let r = rig(Mode::Fallback, None, Some("2.2.2.2"));
        assert_eq!(r.d.lookup("site.example").unwrap(), vec![ip("2.2.2.2")]);
    }

    #[test]
    fn off_never_asks_the_service_and_says_why_it_failed() {
        let r = rig(Mode::Off, None, Some("2.2.2.2"));
        assert!(r.d.lookup("site.example").unwrap_err().contains("Unable to resolve"));
        assert_eq!(r.sec.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn always_skips_the_systems_lookup() {
        let r = rig(Mode::Always, Some("1.1.1.1"), Some("2.2.2.2"));
        assert_eq!(r.d.lookup("site.example").unwrap(), vec![ip("2.2.2.2")]);
        assert_eq!(r.sys.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn answers_are_kept_for_ten_minutes_and_a_mode_change_asks_again() {
        let r = rig(Mode::Fallback, Some("1.1.1.1"), Some("2.2.2.2"));
        r.d.lookup("a.example").unwrap();
        r.d.lookup("a.example").unwrap();
        assert_eq!(r.sys.load(Ordering::SeqCst), 1);
        r.mode.store(2, Ordering::SeqCst);
        assert_eq!(r.d.lookup("a.example").unwrap(), vec![ip("2.2.2.2")]);
        r.mode.store(1, Ordering::SeqCst);
        r.d.lookup("a.example").unwrap();
        let n = r.sys.load(Ordering::SeqCst);
        *r.clock.lock().unwrap() += Duration::from_secs(601);
        r.d.lookup("a.example").unwrap();
        assert_eq!(r.sys.load(Ordering::SeqCst), n + 1, "stale after ten minutes");
    }

    #[test]
    fn a_refused_connection_makes_the_next_lookup_ask_the_secure_service_first() {
        // The network's own lookup "works" with a block page's address.
        let r = rig(Mode::Fallback, Some("10.0.0.9"), Some("2.2.2.2"));
        assert_eq!(r.d.lookup("api.site.example").unwrap(), vec![ip("10.0.0.9")]);
        assert!(r.d.distrust("api.site.example"), "the first refusal changes something");
        assert_eq!(r.d.lookup("api.site.example").unwrap(), vec![ip("2.2.2.2")]);
        assert!(!r.d.distrust("api.site.example"), "the secure answer is already what is used");
    }

    #[test]
    fn distrust_does_nothing_when_off_or_always() {
        for m in [Mode::Off, Mode::Always] {
            let r = rig(m, Some("1.1.1.1"), Some("2.2.2.2"));
            r.d.lookup("s.example").unwrap();
            assert!(!r.d.distrust("s.example"));
        }
    }

    #[test]
    fn a_lookup_that_fails_once_is_tried_a_second_time() {
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        let mut d = Fallback::new(
            Box::new(|| Mode::Off),
            Box::new(move |_| if n2.fetch_add(1, Ordering::SeqCst) == 0 { Err("flaky".into()) } else { Ok(vec![ip("3.3.3.3")]) }),
            Box::new(|_| Err("no".into())),
        );
        d.pause = Box::new(|_| {});
        assert_eq!(d.lookup("f.example").unwrap(), vec![ip("3.3.3.3")]);
    }
}

impl std::fmt::Debug for Fallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Fallback")
    }
}
