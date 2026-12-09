// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! LAN discovery with UDP broadcast beacons.
//!
//! Every device announces itself every couple of seconds on UDP port 47800, to
//! the global broadcast address and to the directed broadcast address of every
//! IPv4 interface (needed on machines with several adapters). A "scan" sends a
//! probe that every device answers right away with a unicast reply.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tokio::sync::Notify;

use crate::protocol::{Beacon, BeaconKind, DeviceInfo, Platform, DISCOVERY_PORT};
use crate::signal::Signal;

const ANNOUNCE_EVERY: Duration = Duration::from_secs(2);
const PEER_TTL: Duration = Duration::from_secs(8);

#[derive(Clone, Debug)]
pub struct Peer {
    pub info: DeviceInfo,
    pub ip: IpAddr,
    pub last_seen: Instant,
    /// Added by hand ("Connect by IP") rather than discovered.
    pub manual: bool,
}

impl Peer {
    pub fn addr(&self) -> SocketAddr {
        SocketAddr::new(self.ip, self.info.port)
    }
}

#[derive(Clone)]
pub struct Discovery {
    inner: Arc<Shared>,
}

struct Shared {
    device: Arc<RwLock<DeviceInfo>>,
    peers: RwLock<HashMap<String, Peer>>,
    probe: Notify,
    announce: Notify,
    error: RwLock<Option<String>>,
    signal: Signal,
}

impl Discovery {
    pub(crate) fn new(device: Arc<RwLock<DeviceInfo>>, signal: Signal) -> Self {
        Self {
            inner: Arc::new(Shared {
                device,
                peers: RwLock::new(HashMap::new()),
                probe: Notify::new(),
                announce: Notify::new(),
                error: RwLock::new(None),
                signal,
            }),
        }
    }

    /// Spawns the discovery tasks. Must be called inside the tokio runtime.
    pub(crate) fn start(&self) {
        let me = self.clone();
        tokio::spawn(async move {
            if let Err(e) = me.run().await {
                tracing::warn!("discovery unavailable: {e}");
                *me.inner.error.write() =
                    Some(format!("Discovery is off (UDP port {DISCOVERY_PORT} unavailable: {e})"));
                me.inner.signal.fire();
            }
        });
    }

    async fn run(&self) -> std::io::Result<()> {
        let sock = Arc::new(UdpSocket::from_std(bind_socket()?)?);
        let rx = self.clone();
        let rx_sock = sock.clone();
        tokio::spawn(async move { rx.recv_loop(rx_sock).await });
        self.announce_loop(sock).await;
        Ok(())
    }

    async fn announce_loop(&self, sock: Arc<UdpSocket>) {
        let mut kind = BeaconKind::Probe;
        loop {
            let pkt = Beacon::new(kind, self.inner.device.read().clone()).encode();
            for ip in broadcast_targets() {
                let _ = sock.send_to(&pkt, SocketAddr::new(IpAddr::V4(ip), DISCOVERY_PORT)).await;
            }
            // Devices added by IP get a unicast probe so they can introduce themselves
            // even where broadcast is filtered.
            let manual: Vec<IpAddr> = self.inner.peers.read().values().filter(|p| p.manual).map(|p| p.ip).collect();
            if !manual.is_empty() {
                let probe = Beacon::new(BeaconKind::Probe, self.inner.device.read().clone()).encode();
                for ip in manual {
                    let _ = sock.send_to(&probe, SocketAddr::new(ip, DISCOVERY_PORT)).await;
                }
            }
            self.prune();
            kind = tokio::select! {
                _ = tokio::time::sleep(ANNOUNCE_EVERY) => BeaconKind::Announce,
                _ = self.inner.probe.notified() => BeaconKind::Probe,
                _ = self.inner.announce.notified() => BeaconKind::Announce,
            };
        }
    }

    async fn recv_loop(&self, sock: Arc<UdpSocket>) {
        let mut buf = vec![0u8; 8192];
        loop {
            let (n, src) = match sock.recv_from(&mut buf).await {
                Ok(v) => v,
                // Windows reports ICMP "port unreachable" from earlier sends as
                // errors here; they are harmless.
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    continue;
                }
            };
            let Some(beacon) = Beacon::decode(&buf[..n]) else { continue };
            let me = self.inner.device.read().clone();
            if beacon.device.id == me.id {
                continue;
            }
            match beacon.kind {
                BeaconKind::Bye => {
                    if self.inner.peers.write().remove(&beacon.device.id).is_some() {
                        self.inner.signal.fire();
                    }
                    continue;
                }
                BeaconKind::Probe => {
                    let reply = Beacon::new(BeaconKind::Reply, me).encode();
                    let _ = sock.send_to(&reply, src).await;
                }
                BeaconKind::Announce | BeaconKind::Reply => {}
            }
            self.upsert(beacon.device, src.ip());
        }
    }

    fn upsert(&self, info: DeviceInfo, ip: IpAddr) {
        let mut peers = self.inner.peers.write();
        let before = peers.len();
        // A real answer replaces a manual placeholder for the same address.
        peers.retain(|_, p| !(p.manual && p.ip == ip));
        let changed = before != peers.len()
            || match peers.get(&info.id) {
                Some(p) => p.info != info || p.ip != ip,
                None => true,
            };
        peers.insert(info.id.clone(), Peer { info, ip, last_seen: Instant::now(), manual: false });
        drop(peers);
        if changed {
            self.inner.signal.fire();
        }
    }

    fn prune(&self) {
        let mut peers = self.inner.peers.write();
        let before = peers.len();
        peers.retain(|_, p| p.manual || p.last_seen.elapsed() < PEER_TTL);
        let changed = before != peers.len();
        drop(peers);
        if changed {
            self.inner.signal.fire();
        }
    }

    /// Known peers, sorted by name.
    pub fn peers(&self) -> Vec<Peer> {
        let mut v: Vec<Peer> = self.inner.peers.read().values().cloned().collect();
        v.sort_by_key(|p| (p.manual, p.info.name.to_lowercase()));
        v
    }

    pub fn scan(&self) {
        self.inner.probe.notify_one();
    }

    pub fn announce_now(&self) {
        self.inner.announce.notify_one();
    }

    /// Adds a device by address, for networks where broadcast does not get through.
    pub fn add_manual(&self, addr: SocketAddr) -> String {
        let id = format!("manual:{addr}");
        let peer = Peer {
            info: DeviceInfo {
                id: id.clone(),
                name: addr.ip().to_string(),
                platform: Platform::Other,
                port: addr.port(),
                version: String::new(),
            },
            ip: addr.ip(),
            last_seen: Instant::now(),
            manual: true,
        };
        self.inner.peers.write().insert(id.clone(), peer);
        self.inner.signal.fire();
        self.inner.probe.notify_one();
        id
    }

    pub fn remove(&self, id: &str) {
        if self.inner.peers.write().remove(id).is_some() {
            self.inner.signal.fire();
        }
    }

    pub fn error(&self) -> Option<String> {
        self.inner.error.read().clone()
    }

    /// Best-effort "going offline" broadcast.
    pub fn bye(&self) {
        let Ok(s) = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return };
        let _ = s.set_broadcast(true);
        let pkt = Beacon::new(BeaconKind::Bye, self.inner.device.read().clone()).encode();
        for ip in broadcast_targets() {
            let _ = s.send_to(&pkt, (ip, DISCOVERY_PORT));
        }
    }
}

fn bind_socket() -> std::io::Result<std::net::UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // Lets several Skiff instances (GUI + CLI) share the discovery port.
    s.set_reuse_address(true)?;
    #[cfg(target_os = "linux")]
    {
        let _ = s.set_reuse_port(true);
    }
    s.set_broadcast(true)?;
    s.set_nonblocking(true)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, DISCOVERY_PORT)).into())?;
    Ok(s.into())
}

/// The global broadcast address plus each interface's directed broadcast.
pub fn broadcast_targets() -> Vec<Ipv4Addr> {
    let mut out = vec![Ipv4Addr::BROADCAST];
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if iface.is_loopback() {
                continue;
            }
            if let if_addrs::IfAddr::V4(v4) = &iface.addr {
                let b = v4.broadcast.unwrap_or_else(|| Ipv4Addr::from(u32::from(v4.ip) | !u32::from(v4.netmask)));
                if !out.contains(&b) {
                    out.push(b);
                }
            }
        }
    }
    out
}

/// Non-loopback IPv4 addresses of this machine, most likely LAN address first.
pub fn local_ipv4s() -> Vec<(String, Ipv4Addr)> {
    let mut v: Vec<(String, Ipv4Addr)> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) if !a.ip.is_link_local() => Some((i.name, a.ip)),
            _ => None,
        })
        .collect();
    v.sort_by_key(|(name, ip)| {
        let n = name.to_lowercase();
        let wireless = n.contains("wi-fi") || n.contains("wifi") || n.contains("wlan") || n.starts_with("wl");
        let virt = n.contains("vethernet") || n.contains("virtual") || n.contains("docker") || n.starts_with("br-");
        (!wireless, virt, !ip.is_private())
    });
    v.dedup_by_key(|(_, ip)| *ip);
    v
}
