//! The secure address lookup setting. Same choices as the Android app (`SecureDns.kt`): when to use
//! the service (Off, On failure, Always) and which one (Cloudflare, Google, Quad9, reached by their
//! fixed address so reaching them needs no lookup). Answers are kept for ten minutes. The connection
//! itself still uses the real host name, so the certificate check is untouched: this only supplies
//! addresses. Covers every request made with an agent built by [`agent`] or [`with_lookup`].

mod dns;
mod fallback;
mod proxy;
mod wire;

pub use proxy::{
    ProxyHandle, serve as serve_proxy, serve_managed as serve_managed_proxy, start as start_proxy,
    start_managed as start_managed_proxy,
};

pub use fallback::{Fallback, Mode, Provider};

use std::sync::{LazyLock, atomic::{AtomicU8, Ordering}};

/// A platform's own way to fetch an address over HTTPS (with the `accept: application/dns-message` header), if it
/// has a better client than ours: Quad9 answers only over HTTP/2. Used for every service when set.
pub static GET: std::sync::OnceLock<fn(&str) -> Result<Vec<u8>, String>> = std::sync::OnceLock::new();

static MODE: AtomicU8 = AtomicU8::new(1);
static PROVIDER: AtomicU8 = AtomicU8::new(0);

/// The setting, as core sends it (`AppCmd::SetSecureDns`): mode 0 off, 1 when the normal one fails, 2 always;
/// provider 0 Cloudflare, 1 Google, 2 Quad9.
pub fn set(mode: u8, provider: u8) {
    MODE.store(mode.min(2), Ordering::SeqCst);
    PROVIDER.store(provider.min(2), Ordering::SeqCst);
    shared().clear();
}

pub fn mode() -> Mode {
    Mode::of(MODE.load(Ordering::SeqCst))
}

pub fn provider() -> Provider {
    Provider::of(PROVIDER.load(Ordering::SeqCst))
}

/// The one lookup the whole app shares.
pub fn shared() -> &'static Fallback {
    static S: LazyLock<Fallback> = LazyLock::new(|| {
        Fallback::new(Box::new(mode), Box::new(dns::system), Box::new(|h| dns::over_https(provider(), h)))
    });
    &S
}

/// Builds an agent from this config whose lookups follow the setting, and which asks again through the
/// secure service once when a connection to an address is refused (some networks answer with a block page's address).
pub fn agent(config: ureq::config::Config) -> ureq::Agent {
    ureq::Agent::with_parts(config, dns::Retrying::new(ureq::unversioned::transport::DefaultConnector::new(), shared()), dns::Resolver(shared()))
}

/// As [`agent`], from a config builder.
pub fn with_lookup(b: ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> ureq::Agent {
    agent(b.build())
}
