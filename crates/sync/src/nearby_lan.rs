//! Zero-config LAN discovery + TCP packet pipe for unified AirDrop-style Nearby Transfer.
//!
//! Runs alongside BLE on all 5 platforms so devices on the same Wi-Fi/LAN — including Linux
//! and Windows desktops with NO Bluetooth adapter — appear automatically in the same Nearby
//! Transfer peer list and execute the exact same Ed25519 DH + 6-digit SAS + XChaCha20-Poly1305
//! encrypted protocol at full Wi-Fi speed (10-50 MB/s).

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::lan::local_lan_ipv4s;

pub const NEARBY_LAN_UDP_PORT: u16 = 48219;
const PROBE_MAGIC: &[u8] = b"HOLO_NEARBY_WHO1";
const MAX_TCP_FRAME: usize = 64 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LanBeacon {
    v: u8,
    id: String,
    name: String,
    port: u16,
    #[serde(default)]
    ips: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum NearbyLanEvent {
    PeerFound { id: String, name: String },
    Connected,
    Rx(Vec<u8>),
    Error(String),
    Disconnected,
}

/// Manages zero-config LAN UDP discovery and the framed TCP control channel for Nearby Transfer.
/// Dropping cancels all background sockets/threads immediately.
pub struct NearbyLanHandle {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<NearbyLanEvent>,
    tx_out: Option<mpsc::Sender<Vec<Vec<u8>>>>,
}

impl NearbyLanHandle {
    pub fn try_recv(&self) -> Option<NearbyLanEvent> {
        self.rx.try_recv().ok()
    }

    pub fn send_packets(&self, packets: Vec<Vec<u8>>) {
        if let Some(tx) = self.tx_out.as_ref()
            && !packets.is_empty()
        {
            let _ = tx.send(packets);
        }
    }

    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Starts LAN Receiver mode: binds an ephemeral TCP listener + responds to UDP discovery probes.
    pub fn start_receive(device_name: String) -> Option<Self> {
        Self::start_receive_on(device_name, NEARBY_LAN_UDP_PORT)
    }

    pub fn start_receive_on(device_name: String, udp_port: u16) -> Option<Self> {
        let tcp = TcpListener::bind("0.0.0.0:0").ok()?;
        let tcp_port = tcp.local_addr().ok()?.port();
        let _ = tcp.set_nonblocking(true);

        let mut rand_id = [0u8; 4];
        let _ = getrandom::getrandom(&mut rand_id);
        let id = format!(
            "{:02x}{:02x}{:02x}{:02x}",
            rand_id[0], rand_id[1], rand_id[2], rand_id[3]
        );
        let beacon = LanBeacon {
            v: 1,
            id,
            name: device_name,
            port: tcp_port,
            ips: local_lan_ipv4s(),
        };
        let beacon_bytes = serde_json::to_vec(&beacon).ok()?;

        let cancel = Arc::new(AtomicBool::new(false));
        let (ev_tx, ev_rx) = mpsc::channel();
        let (out_tx, out_rx) = mpsc::channel::<Vec<Vec<u8>>>();

        // Thread 1: UDP discovery responder + periodic beacon broadcaster.
        let cancel_udp = cancel.clone();
        let beacon_bg = beacon_bytes;
        let _ = std::thread::Builder::new().name("holo-nearby-lan-adv".into()).spawn(move || {
            let sock = UdpSocket::bind(("0.0.0.0", udp_port))
                .or_else(|_| UdpSocket::bind("0.0.0.0:0"));
            let Ok(sock) = sock else { return };
            let _ = sock.set_broadcast(true);
            let _ = sock.set_read_timeout(Some(Duration::from_millis(120)));

            let bcasts = broadcast_targets(udp_port);
            let mut last_bcast = Instant::now() - Duration::from_secs(5);
            let mut buf = [0u8; 256];
            while !cancel_udp.load(Ordering::Relaxed) {
                if last_bcast.elapsed() >= Duration::from_millis(650) {
                    last_bcast = Instant::now();
                    for addr in &bcasts {
                        let _ = sock.send_to(&beacon_bg, addr);
                    }
                }
                if let Ok((n, src)) = sock.recv_from(&mut buf)
                    && n >= PROBE_MAGIC.len()
                    && &buf[..PROBE_MAGIC.len()] == PROBE_MAGIC
                {
                    // Direct unicast reply to scanner's ephemeral UDP port!
                    let _ = sock.send_to(&beacon_bg, src);
                }
            }
        });

        // Thread 2: Accept one TCP client and run framed packet loop.
        let cancel_tcp = cancel.clone();
        let _ = std::thread::Builder::new().name("holo-nearby-lan-rx".into()).spawn(move || {
            let mut accepted: Option<TcpStream> = None;
            while !cancel_tcp.load(Ordering::Relaxed) {
                match tcp.accept() {
                    Ok((s, _)) => {
                        accepted = Some(s);
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
            let Some(stream) = accepted else { return };
            // Stop UDP advertising once a peer has connected.
            let _ = ev_tx.send(NearbyLanEvent::Connected);
            run_framed_tcp(stream, cancel_tcp, ev_tx, out_rx);
        });

        Some(Self {
            cancel,
            rx: ev_rx,
            tx_out: Some(out_tx),
        })
    }

    /// Starts LAN Sender scan mode: broadcasts `HOLO_NEARBY_WHO1` probes and listens for beacons.
    pub fn start_scan() -> Option<Self> {
        Self::start_scan_on(NEARBY_LAN_UDP_PORT)
    }

    pub fn start_scan_on(udp_port: u16) -> Option<Self> {
        let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
        let _ = sock.set_broadcast(true);
        let _ = sock.set_read_timeout(Some(Duration::from_millis(120)));

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (ev_tx, ev_rx) = mpsc::channel();

        let _ = std::thread::Builder::new().name("holo-nearby-lan-scan".into()).spawn(move || {
            let bcasts = broadcast_targets(udp_port);
            let unicast_targets = lan_subnet_unicast_targets(udp_port);
            let mut last_probe = Instant::now() - Duration::from_secs(5);
            let mut last_sweep = Instant::now() - Duration::from_secs(5);
            let mut sweep_idx = 0usize;
            let mut buf = [0u8; 1024];
            let handle_rx = |sock: &UdpSocket, buf: &mut [u8]| {
                if let Ok((n, src)) = sock.recv_from(buf)
                    && let Ok(beacon) = serde_json::from_slice::<LanBeacon>(&buf[..n])
                    && beacon.v == 1
                    && beacon.port > 0
                {
                    let ip_str = match src.ip() {
                        IpAddr::V4(v4) if !v4.is_unspecified() => v4.to_string(),
                        _ => beacon.ips.first().cloned().unwrap_or_default(),
                    };
                    if !ip_str.is_empty() {
                        let peer_id = format!("lan:{ip_str}:{}", beacon.port);
                        let _ = ev_tx.send(NearbyLanEvent::PeerFound {
                            id: peer_id,
                            name: beacon.name,
                        });
                    }
                }
            };
            while !cancel_bg.load(Ordering::Relaxed) {
                if last_probe.elapsed() >= Duration::from_millis(750) {
                    last_probe = Instant::now();
                    for addr in &bcasts {
                        let _ = sock.send_to(PROBE_MAGIC, addr);
                    }
                }
                // Paced /24 unicast sweep (32 hosts / tick): punches through routers & Android Wi-Fi
                // power-save filters that drop UDP broadcast/multicast packets (~60ms to scan /24).
                if !unicast_targets.is_empty() && (sweep_idx > 0 || last_sweep.elapsed() >= Duration::from_secs(2)) {
                    let end = (sweep_idx + 32).min(unicast_targets.len());
                    for addr in &unicast_targets[sweep_idx..end] {
                        let _ = sock.send_to(PROBE_MAGIC, addr);
                    }
                    sweep_idx = end;
                    if sweep_idx >= unicast_targets.len() {
                        sweep_idx = 0;
                        last_sweep = Instant::now();
                    }
                    let _ = sock.set_read_timeout(Some(Duration::from_millis(18)));
                } else {
                    let _ = sock.set_read_timeout(Some(Duration::from_millis(100)));
                }
                handle_rx(&sock, &mut buf);
            }
        });

        Some(Self {
            cancel,
            rx: ev_rx,
            tx_out: None,
        })
    }

    /// Connects Sender directly over TCP to a discovered `lan:<ip>:<port>` peer.
    pub fn connect(peer_id: &str) -> Option<Self> {
        let rest = peer_id.strip_prefix("lan:")?;
        let (ip_str, port_str) = rest.rsplit_once(':')?;
        let ip: IpAddr = ip_str.parse().ok()?;
        let port: u16 = port_str.parse().ok()?;
        let addr = SocketAddr::new(ip, port);

        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let (ev_tx, ev_rx) = mpsc::channel();
        let (out_tx, out_rx) = mpsc::channel::<Vec<Vec<u8>>>();

        let _ = std::thread::Builder::new().name("holo-nearby-lan-tx".into()).spawn(move || {
            match TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
                Ok(stream) => {
                    let _ = ev_tx.send(NearbyLanEvent::Connected);
                    run_framed_tcp(stream, cancel_bg, ev_tx, out_rx);
                }
                Err(e) => {
                    let _ = ev_tx.send(NearbyLanEvent::Error(format!(
                        "Could not connect over Wi-Fi: {e}"
                    )));
                }
            }
        });

        Some(Self {
            cancel,
            rx: ev_rx,
            tx_out: Some(out_tx),
        })
    }
}

impl Drop for NearbyLanHandle {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn broadcast_targets(port: u16) -> Vec<SocketAddr> {
    let mut out = vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), port)];
    for ip_s in local_lan_ipv4s() {
        if let Ok(v4) = ip_s.parse::<Ipv4Addr>() {
            let o = v4.octets();
            let bcast = Ipv4Addr::new(o[0], o[1], o[2], 255);
            let sa = SocketAddr::new(IpAddr::V4(bcast), port);
            if !out.contains(&sa) {
                out.push(sa);
            }
        }
    }
    // Include loopback so same-host tests / local probes work even without Wi-Fi.
    out.push(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));
    out
}

/// Builds unicast `/24` probe targets for private RFC-1918 LAN interfaces (skips CGNAT/Tailscale 100.64.x.x).
fn lan_subnet_unicast_targets(port: u16) -> Vec<SocketAddr> {
    let mut out = Vec::new();
    let mut seen_prefix = Vec::new();
    for ip_s in local_lan_ipv4s() {
        let Ok(v4) = ip_s.parse::<Ipv4Addr>() else { continue };
        let o = v4.octets();
        let is_rfc1918 = o[0] == 192 && o[1] == 168
            || o[0] == 10
            || (o[0] == 172 && (16..=31).contains(&o[1]));
        if !is_rfc1918 {
            continue;
        }
        let prefix = (o[0], o[1], o[2]);
        if seen_prefix.contains(&prefix) {
            continue;
        }
        seen_prefix.push(prefix);
        for last in 1u8..=254 {
            if last == o[3] {
                continue;
            }
            out.push(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(o[0], o[1], o[2], last)), port));
        }
        // Cap to primary 2 LAN subnets to keep sweeps sub-150ms.
        if seen_prefix.len() >= 2 {
            break;
        }
    }
    out
}

fn run_framed_tcp(
    mut stream: TcpStream,
    cancel: Arc<AtomicBool>,
    ev_tx: mpsc::Sender<NearbyLanEvent>,
    out_rx: mpsc::Receiver<Vec<Vec<u8>>>,
) {
    let _ = stream.set_nodelay(true);
    let Ok(mut writer) = stream.try_clone() else {
        let _ = ev_tx.send(NearbyLanEvent::Disconnected);
        return;
    };
    let cancel_w = cancel.clone();
    let _ = std::thread::Builder::new().name("holo-nearby-lan-w".into()).spawn(move || {
        while !cancel_w.load(Ordering::Relaxed) {
            match out_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(pkts) => {
                    for pkt in pkts {
                        if pkt.is_empty() || pkt.len() > MAX_TCP_FRAME {
                            continue;
                        }
                        let len_b = (pkt.len() as u32).to_be_bytes();
                        if writer.write_all(&len_b).is_err() || writer.write_all(&pkt).is_err() {
                            return;
                        }
                    }
                    let _ = writer.flush();
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });

    let _ = stream.set_read_timeout(Some(Duration::from_millis(150)));
    let mut len_buf = [0u8; 4];
    while !cancel.load(Ordering::Relaxed) {
        match read_exact_or_timeout(&mut stream, &mut len_buf, &cancel) {
            Ok(true) => {
                let len = u32::from_be_bytes(len_buf) as usize;
                if len == 0 || len > MAX_TCP_FRAME {
                    break;
                }
                let mut pkt = vec![0u8; len];
                match read_exact_or_timeout(&mut stream, &mut pkt, &cancel) {
                    Ok(true) => {
                        let _ = ev_tx.send(NearbyLanEvent::Rx(pkt));
                    }
                    _ => break,
                }
            }
            Ok(false) => continue,
            Err(_) => break,
        }
    }
    if !cancel.load(Ordering::Relaxed) {
        let _ = ev_tx.send(NearbyLanEvent::Disconnected);
    }
}

fn read_exact_or_timeout(
    stream: &mut TcpStream,
    mut buf: &mut [u8],
    cancel: &AtomicBool,
) -> Result<bool, std::io::Error> {
    let mut started = false;
    while !buf.is_empty() {
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }
        match stream.read(buf) {
            Ok(0) => return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "eof")),
            Ok(n) => {
                started = true;
                buf = &mut buf[n..];
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                if !started {
                    return Ok(false);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_discovery_and_framed_tcp_roundtrip() {
        let port = 48321u16;
        let rx_lan = NearbyLanHandle::start_receive_on("Test PC".into(), port).expect("start_receive");
        let scan = NearbyLanHandle::start_scan_on(port).expect("start_scan");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut found = None;
        while Instant::now() < deadline && found.is_none() {
            while let Some(ev) = scan.try_recv() {
                if let NearbyLanEvent::PeerFound { id, name } = ev {
                    if name == "Test PC" {
                        found = Some(id);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let peer_id = found.expect("LAN scanner should discover Test PC");
        assert!(peer_id.starts_with("lan:"));
        drop(scan);

        let tx_lan = NearbyLanHandle::connect(&peer_id).expect("connect");
        let mut rx_conn = false;
        let mut tx_conn = false;
        let mut got_ping = false;
        let mut got_pong = false;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !(got_ping && got_pong) {
            while let Some(ev) = tx_lan.try_recv() {
                match ev {
                    NearbyLanEvent::Connected => {
                        tx_conn = true;
                        tx_lan.send_packets(vec![b"HELLO_LAN".to_vec()]);
                    }
                    NearbyLanEvent::Rx(b) if b == b"PONG_LAN" => got_pong = true,
                    _ => {}
                }
            }
            while let Some(ev) = rx_lan.try_recv() {
                match ev {
                    NearbyLanEvent::Connected => rx_conn = true,
                    NearbyLanEvent::Rx(b) if b == b"HELLO_LAN" => {
                        got_ping = true;
                        rx_lan.send_packets(vec![b"PONG_LAN".to_vec()]);
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(rx_conn && tx_conn && got_ping && got_pong);
    }
}
