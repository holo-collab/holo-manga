//! The pieces that plug the lookup into ureq: the system's own lookup, the secure one over HTTPS,
//! and a connector that asks again through the secure service after a refused connection.

use crate::fallback::Provider;
use crate::wire;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver as UResolver};
use ureq::unversioned::transport::{ConnectionDetails, Connector, Transport};

/// The system's own lookup.
pub fn system(host: &str) -> Result<Vec<IpAddr>, String> {
    use std::net::ToSocketAddrs;
    (host, 0u16).to_socket_addrs().map(|i| i.map(|a| a.ip()).collect()).map_err(|e| format!("Unable to resolve host \"{host}\": {e}"))
}

/// Asks the service for both kinds of address.
pub fn over_https(p: Provider, host: &str) -> Result<Vec<IpAddr>, String> {
    use base64::Engine;
    let hook = crate::GET.get();
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(6))).build().into();
    let mut out = Vec::new();
    let mut last = None;
    let mut active_endpoint: Option<&'static str> = None;
    for t in [wire::A, wire::AAAA] {
        let q = wire::query(host, t)?;
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(q);
        let endpoints: &[&'static str] = match active_endpoint {
            Some(ref ep) => std::slice::from_ref(ep),
            None => p.urls(),
        };
        let mut resolved = false;
        for &ep in endpoints {
            let url = format!("{ep}?dns={encoded}");
            let body = if let Some(get) = hook {
                // The platform's own client (it speaks HTTP/2, which Quad9 needs).
                get(&url)
            } else if p == Provider::Quad9 {
                Err("Quad9 answers only over HTTP/2, which this client does not speak".to_string())
            } else {
                agent
                    .get(&url)
                    .header("accept", "application/dns-message")
                    .call()
                    .map_err(|e| e.to_string())
                    .and_then(|mut r| r.body_mut().with_config().limit(8192).read_to_vec().map_err(|e| e.to_string()))
            };
            match body.map_err(|e| format!("Unable to resolve host \"{host}\": the secure lookup failed ({e})")).and_then(|b| wire::addresses(&b)) {
                Ok(a) => {
                    active_endpoint = Some(ep);
                    out.extend(a);
                    resolved = true;
                    break;
                }
                Err(e) => last = Some(e),
            }
        }
        let _ = resolved;
    }
    if out.is_empty() { Err(last.unwrap_or_else(|| format!("Unable to resolve host \"{host}\": no address"))) } else { Ok(out) }
}

/// ureq's resolver, following the setting.
#[derive(Debug)]
pub struct Resolver(pub &'static crate::Fallback);

impl UResolver for Resolver {
    fn resolve(&self, uri: &ureq::http::Uri, config: &ureq::config::Config, timeout: ureq::unversioned::transport::NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let (Some(scheme), Some(auth)) = (uri.scheme_str(), uri.authority()) else {
            return DefaultResolver::default().resolve(uri, config, timeout);
        };
        let host = auth.host().trim_matches(['[', ']']);
        // An address written out needs no lookup.
        if host.parse::<IpAddr>().is_ok() {
            return DefaultResolver::default().resolve(uri, config, timeout);
        }
        let port = auth.port_u16().unwrap_or(if scheme == "https" { 443 } else { 80 });
        let ips = self.0.lookup(host).map_err(|e| {
            log::info!("lookup of {host} failed: {e}");
            ureq::Error::HostNotFound
        })?;
        let mut out = DefaultResolver::default().empty();
        for ip in ips.into_iter().filter(|ip| config.ip_family().keep_wanted(std::iter::once(SocketAddr::new(*ip, 0))).next().is_some()).take(16) {
            out.push(SocketAddr::new(ip, port));
        }
        if out.is_empty() { Err(ureq::Error::HostNotFound) } else { Ok(out) }
    }
}

/// Connects as `C` does; when the connection is refused (or the secure handshake is wrong: a block page answers
/// with its own certificate) and the lookup distrusts the system's answer, looks the name up again and tries once more.
#[derive(Debug)]
pub struct Retrying<C>(C, &'static crate::Fallback);

impl<C> Retrying<C> {
    pub fn new(c: C, d: &'static crate::Fallback) -> Self {
        Retrying(c, d)
    }
}

fn worth_asking_again(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::Io(io) => matches!(io.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::UnexpectedEof),
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => true,
        _ => false,
    }
}

impl<In: Transport, C: Connector<In>> Connector<In> for Retrying<C> {
    type Out = C::Out;

    fn connect(&self, details: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, ureq::Error> {
        match self.0.connect(details, chained) {
            Err(e) if worth_asking_again(&e) => {
                let host = details.uri.host().unwrap_or("").to_string();
                if host.is_empty() || !self.1.distrust(&host) {
                    return Err(e);
                }
                log::info!("{host}: {e}; asking the secure lookup");
                let addrs = Resolver(self.1).resolve(details.uri, details.config, details.timeout)?;
                let again = ConnectionDetails {
                    uri: details.uri,
                    addrs,
                    config: details.config,
                    request_level: details.request_level,
                    resolver: details.resolver,
                    now: details.now,
                    timeout: details.timeout,
                    current_time: details.current_time.clone(),
                    run_connector: details.run_connector.clone(),
                    register_shutdown: details.register_shutdown.clone(),
                };
                self.0.connect(&again, None)
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Needs the internet: `cargo test -p holo-securedns -- --ignored`.
    #[test]
    #[ignore]
    fn each_service_answers_for_a_real_name() {
        for p in [Provider::Cloudflare, Provider::Google] {
            let a = over_https(p, "example.com").unwrap_or_else(|e| panic!("{p:?}: {e}"));
            assert!(!a.is_empty(), "{p:?}");
        }
    }

    #[test]
    #[ignore]
    fn a_request_goes_through_an_agent_that_uses_the_secure_service_live() {
        crate::set(2, 0);
        let agent = crate::agent(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build());
        let r = agent.get("https://example.com/").call().expect("through the secure lookup");
        assert_eq!(r.status(), 200);
        crate::set(1, 0);
    }
}

#[cfg(test)]
mod retry_tests {
    use super::*;
    use crate::fallback::Mode;
    use std::io::{Read, Write};

    /// The network's own lookup answers with an address where nothing listens (a block page's address that refuses);
    /// the secure service gives the real one. In "On failure" mode the first request still succeeds.
    #[test]
    fn a_refused_connection_is_asked_again_through_the_secure_lookup_and_succeeds() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut s = s;
                let mut b = [0u8; 1024];
                let _ = s.read(&mut b);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            }
        });
        let d: &'static crate::Fallback = Box::leak(Box::new(crate::Fallback::new(
            Box::new(|| Mode::Fallback),
            Box::new(|_| Ok(vec!["127.0.0.2".parse().unwrap()])),
            Box::new(|_| Ok(vec!["127.0.0.1".parse().unwrap()])),
        )));
        let cfg = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).build();
        let agent = ureq::Agent::with_parts(cfg, Retrying::new(ureq::unversioned::transport::DefaultConnector::new(), d), Resolver(d));
        let mut r = agent.get(&format!("http://blocked.example:{port}/")).call().expect("asked again through the secure lookup");
        assert_eq!(r.body_mut().read_to_string().unwrap(), "ok");
    }

    #[test]
    fn with_the_lookup_off_the_refusal_stays_an_error() {
        let d: &'static crate::Fallback = Box::leak(Box::new(crate::Fallback::new(
            Box::new(|| Mode::Off),
            Box::new(|_| Ok(vec!["127.0.0.2".parse().unwrap()])),
            Box::new(|_| Ok(vec!["127.0.0.1".parse().unwrap()])),
        )));
        let cfg = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).build();
        let agent = ureq::Agent::with_parts(cfg, Retrying::new(ureq::unversioned::transport::DefaultConnector::new(), d), Resolver(d));
        assert!(agent.get("http://blocked.example:9/").call().is_err());
    }
}
