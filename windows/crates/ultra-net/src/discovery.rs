use crate::usb_tether::{enumerate_local_interfaces, AdapterKind, LocalNetInterface};
use crate::StreamStats;
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tracing::{debug, warn};
use ultra_proto::packet::{DiscoveryBeacon, DiscoveryMonitor};
use ultra_proto::{DISCOVERY_MAGIC, DISCOVERY_PORT};

pub fn local_ipv4_addresses() -> Vec<Ipv4Addr> {
    let mut addrs: Vec<Ipv4Addr> = enumerate_local_interfaces()
        .into_iter()
        .map(|i| i.ip)
        .collect();
    if addrs.is_empty() {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect("8.8.8.8:80").is_ok() {
                if let Ok(SocketAddr::V4(v4)) = sock.local_addr() {
                    if !v4.ip().is_loopback() {
                        addrs.push(*v4.ip());
                    }
                }
            }
        }
    }
    addrs
}

pub fn local_interface_summary() -> Vec<LocalNetInterface> {
    enumerate_local_interfaces()
}

pub fn host_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "UltraDisplay-PC".to_string())
}

pub fn host_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}

pub fn spawn_discovery_broadcaster(
    stop: Arc<AtomicBool>,
    monitors: Arc<RwLock<Vec<DiscoveryMonitor>>>,
    vdd_installed: Arc<AtomicBool>,
    vdd_blocked: Arc<AtomicBool>,
    encrypted: Arc<AtomicBool>,
    host_pubkey_b64: String,
    active_port: Arc<AtomicU16>,
    stats: Arc<StreamStats>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("ultra-discovery".into())
        .spawn(move || {
            let sock = match UdpSocket::bind("0.0.0.0:0") {
                Ok(s) => s,
                Err(e) => {
                    warn!(err = %e, "failed to bind discovery UDP socket");
                    return;
                }
            };
            let _ = sock.set_broadcast(true);

            while !stop.load(Ordering::Relaxed) {
                let ifaces = enumerate_local_interfaces();
                let has_tether = ifaces.iter().any(|i| i.kind == AdapterKind::UsbTether);
                stats.usb_tether_present.store(has_tether, Ordering::Relaxed);

                let port = active_port.load(Ordering::Relaxed);
                let mons = monitors.read().map(|g| g.clone()).unwrap_or_default();
                let beacon = DiscoveryBeacon {
                    magic: DISCOVERY_MAGIC.to_string(),
                    host_name: host_name(),
                    udp_port: port,
                    tcp_port: port,
                    monitors: mons,
                    vdd_installed: vdd_installed.load(Ordering::Relaxed),
                    vdd_blocked: vdd_blocked.load(Ordering::Relaxed),
                    arch: host_arch().to_string(),
                    encrypted: encrypted.load(Ordering::Relaxed),
                    host_pubkey_b64: host_pubkey_b64.clone(),
                };
                if let Ok(json) = serde_json::to_vec(&beacon) {
                    let mut targets: BTreeSet<Ipv4Addr> = BTreeSet::new();
                    targets.insert(Ipv4Addr::BROADCAST);
                    for iface in &ifaces {
                        targets.insert(iface.broadcast);
                    }
                    for bcast_ip in targets {
                        let addr: SocketAddr = (IpAddr::V4(bcast_ip), DISCOVERY_PORT).into();
                        if let Err(e) = sock.send_to(&json, addr) {
                            debug!(err = %e, target = %addr, "discovery broadcast error");
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(1000));
            }
        })
        .expect("spawn discovery thread")
}
