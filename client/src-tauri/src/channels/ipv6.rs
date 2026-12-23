//! Public IPv6 Direct Detection + Userspace 4-to-6 / 6-to-4 UDP Proxy.
//! Zero driver, zero injection, zero admin privilege required.

use super::{
    ChannelKind, ChannelMetrics, ChannelProvider, ConnectRequest, PathType, ProbeTarget,
    ResolvedEndpoint,
};
use crate::probe::{compute_channel_score, run_udp_echo_probe};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use if_addrs::IfAddr;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::Mutex;
use tokio::time::timeout;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ipv6DetectionResult {
    pub has_public_ipv6: bool,
    pub public_addresses: Vec<String>,
    pub preferred_address: Option<String>,
    pub outbound_ipv6_ok: bool,
    pub note: String,
}

fn is_global_unicast_v6(ip: &Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    let seg0 = ip.segments()[0];
    // Exclude link-local fe80::/10 and ULA fc00::/7; accept 2000::/3
    (seg0 & 0xe000) == 0x2000
}

/// Detect local Global Unicast IPv6 addresses (2000::/3) and check outbound IPv6 socket creation.
pub async fn detect_local_ipv6() -> Ipv6DetectionResult {
    let mut public_addresses: Vec<String> = Vec::new();
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if let IfAddr::V6(v6) = iface.addr {
                if is_global_unicast_v6(&v6.ip) {
                    let s = v6.ip.to_string();
                    if !public_addresses.contains(&s) {
                        public_addresses.push(s);
                    }
                }
            }
        }
    }

    // Test outbound IPv6 UDP routing (no packet actually required to succeed remotely, checks OS route table)
    let outbound_ipv6_ok = match UdpSocket::bind("[::]:0").await {
        Ok(sock) => sock.connect("[2400:3200::1]:53").await.is_ok(),
        Err(_) => false,
    };

    let has_public_ipv6 = !public_addresses.is_empty();
    let preferred_address = public_addresses.first().cloned();
    let note = if has_public_ipv6 && outbound_ipv6_ok {
        "检测到公网 IPv6 地址且出站路由正常；房主建房时请确认光猫/路由器未拦截对应 UDP 入站端口。".into()
    } else if has_public_ipv6 {
        "检测到公网 IPv6 地址，但 IPv6 默认路由探测未通，可能受本地代理或路由配置影响。".into()
    } else {
        "本机未检测到公网 IPv6 地址（2000::/3），将自动回退至 frp 通道。".into()
    };

    Ipv6DetectionResult {
        has_public_ipv6,
        public_addresses,
        preferred_address,
        outbound_ipv6_ok,
        note,
    }
}

pub struct Ipv6ChannelProvider {
    id: String,
    stop_flag: Mutex<Option<Arc<AtomicBool>>>,
    last_metrics: Mutex<Option<ChannelMetrics>>,
}

impl Ipv6ChannelProvider {
    pub fn new() -> Self {
        Self {
            id: "ipv6-direct".into(),
            stop_flag: Mutex::new(None),
            last_metrics: Mutex::new(None),
        }
    }

    /// Client-side pure userspace UDP 4-to-6 proxy: `127.0.0.1:<local_port>` <-> `[remote_v6]:<remote_port>`.
    async fn start_v4_to_v6_proxy(
        &self,
        local_port: u16,
        remote_v6: Ipv6Addr,
        remote_port: u16,
        stop: Arc<AtomicBool>,
    ) -> Result<()> {
        let local_sock = Arc::new(UdpSocket::bind(format!("127.0.0.1:{local_port}")).await?);
        let remote_sock = Arc::new(UdpSocket::bind("[::]:0").await?);
        remote_sock
            .connect(SocketAddr::new(IpAddr::V6(remote_v6), remote_port))
            .await?;

        let last_client: Arc<Mutex<Option<SocketAddr>>> = Arc::new(Mutex::new(None));

        // Task A: local game client (IPv4) -> remote host (IPv6)
        {
            let l_sock = local_sock.clone();
            let r_sock = remote_sock.clone();
            let client_slot = last_client.clone();
            let stop_a = stop.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 65535];
                while !stop_a.load(Ordering::Relaxed) {
                    match timeout(Duration::from_millis(500), l_sock.recv_from(&mut buf)).await {
                        Ok(Ok((n, src))) => {
                            *client_slot.lock().await = Some(src);
                            let _ = r_sock.send(&buf[..n]).await;
                        }
                        _ => continue,
                    }
                }
            });
        }

        // Task B: remote host (IPv6) -> local game client (IPv4)
        {
            let l_sock = local_sock;
            let r_sock = remote_sock;
            let client_slot = last_client;
            let stop_b = stop;
            tokio::spawn(async move {
                let mut buf = [0u8; 65535];
                while !stop_b.load(Ordering::Relaxed) {
                    match timeout(Duration::from_millis(500), r_sock.recv(&mut buf)).await {
                        Ok(Ok(n)) => {
                            if let Some(dst) = *client_slot.lock().await {
                                let _ = l_sock.send_to(&buf[..n], dst).await;
                            }
                        }
                        _ => continue,
                    }
                }
            });
        }

        Ok(())
    }

    /// Host-side pure userspace UDP 6-to-4 proxy: `[::]:<listen_port>` <-> `127.0.0.1:<game_port>`.
    async fn start_v6_to_v4_proxy(
        &self,
        listen_port: u16,
        game_port: u16,
        stop: Arc<AtomicBool>,
    ) -> Result<()> {
        let public_sock = Arc::new(UdpSocket::bind(format!("[::]:{listen_port}")).await?);

        tokio::spawn(async move {
            use std::collections::HashMap;
            let peer_map: Arc<Mutex<HashMap<SocketAddr, Arc<UdpSocket>>>> =
                Arc::new(Mutex::new(HashMap::new()));
            let mut buf = [0u8; 65535];

            while !stop.load(Ordering::Relaxed) {
                match timeout(Duration::from_millis(500), public_sock.recv_from(&mut buf)).await {
                    Ok(Ok((n, peer))) => {
                        let upstream = {
                            let mut guard = peer_map.lock().await;
                            if let Some(existing) = guard.get(&peer) {
                                existing.clone()
                            } else {
                                match UdpSocket::bind("127.0.0.1:0").await {
                                    Ok(u) => {
                                        if u.connect(format!("127.0.0.1:{game_port}")).await.is_err()
                                        {
                                            continue;
                                        }
                                        let u_arc = Arc::new(u);
                                        guard.insert(peer, u_arc.clone());
                                        // Spawn reverse pump for this peer
                                        let u_rev = u_arc.clone();
                                        let pub_rev = public_sock.clone();
                                        let stop_rev = stop.clone();
                                        tokio::spawn(async move {
                                            let mut rbuf = [0u8; 65535];
                                            while !stop_rev.load(Ordering::Relaxed) {
                                                match timeout(
                                                    Duration::from_millis(500),
                                                    u_rev.recv(&mut rbuf),
                                                )
                                                .await
                                                {
                                                    Ok(Ok(rn)) => {
                                                        let _ =
                                                            pub_rev.send_to(&rbuf[..rn], peer).await;
                                                    }
                                                    _ => continue,
                                                }
                                            }
                                        });
                                        u_arc
                                    }
                                    Err(_) => continue,
                                }
                            }
                        };
                        let _ = upstream.send(&buf[..n]).await;
                    }
                    _ => continue,
                }
            }
        });

        Ok(())
    }
}

#[async_trait]
impl ChannelProvider for Ipv6ChannelProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> ChannelKind {
        ChannelKind::Ipv6Direct {
            use_local_v4_proxy: true,
        }
    }

    async fn probe(&self, target: &ProbeTarget) -> Result<ChannelMetrics> {
        let local_v6 = detect_local_ipv6().await;
        if !local_v6.has_public_ipv6 {
            let m = ChannelMetrics {
                channel_id: self.id.clone(),
                label: "公网 IPv6 直连 (本地 4-to-6 代理)".into(),
                kind: self.kind(),
                rtt_p50_ms: 0.0,
                rtt_p95_ms: 0.0,
                jitter_ms: 0.0,
                packet_loss_pct: 100.0,
                score: 99999.0,
                reachable: false,
                path_type: PathType::Unavailable,
                detail: local_v6.note,
            };
            *self.last_metrics.lock().await = Some(m.clone());
            return Ok(m);
        }

        // If a remote IPv6 peer probe endpoint is provided (e.g. from Room Ticket), run real SRPB UDP Echo
        if let (Some(remote_ip_str), Some(port)) =
            (&target.remote_ipv6, target.remote_ipv6_probe_port)
        {
            if let Ok(v6) = remote_ip_str.parse::<Ipv6Addr>() {
                let addr = SocketAddr::new(IpAddr::V6(v6), port);
                if let Ok(s) = run_udp_echo_probe(addr, 20, 40, 800).await {
                    let score = compute_channel_score(
                        s.rtt_p95_ms,
                        s.jitter_ms,
                        s.packet_loss_pct,
                        0.0,
                        s.reachable,
                    );
                    let m = ChannelMetrics {
                        channel_id: self.id.clone(),
                        label: "公网 IPv6 直连 (本地 4-to-6 代理)".into(),
                        kind: self.kind(),
                        rtt_p50_ms: s.rtt_p50_ms,
                        rtt_p95_ms: s.rtt_p95_ms,
                        jitter_ms: s.jitter_ms,
                        packet_loss_pct: s.packet_loss_pct,
                        score,
                        reachable: s.reachable,
                        path_type: if s.reachable {
                            PathType::DirectIpv6
                        } else {
                            PathType::Unavailable
                        },
                        detail: if s.reachable {
                            format!("直连房主 [{remote_ip_str}]:{port} 实测 {}/{} 包到达", s.received, s.sent)
                        } else {
                            format!("IPv6 [{remote_ip_str}]:{port} 入站不可达（可能被房主光猫 IPv6 防火墙拦截）")
                        },
                    };
                    *self.last_metrics.lock().await = Some(m.clone());
                    return Ok(m);
                }
            }
        }

        // No remote peer IPv6 specified yet: report local readiness cleanly without fake RTT
        let addr_label = local_v6.preferred_address.unwrap_or_default();
        let m = ChannelMetrics {
            channel_id: self.id.clone(),
            label: "公网 IPv6 直连 (本地 4-to-6 代理)".into(),
            kind: self.kind(),
            rtt_p50_ms: 0.0,
            rtt_p95_ms: 0.0,
            jitter_ms: 0.0,
            packet_loss_pct: 0.0,
            score: 5000.0,
            reachable: local_v6.outbound_ipv6_ok,
            path_type: PathType::DirectIpv6,
            detail: format!("本机公网 IPv6 就绪 ({addr_label})，导入含 IPv6 的房间码后将实测对端直连 RTT"),
        };
        *self.last_metrics.lock().await = Some(m.clone());
        Ok(m)
    }

    async fn connect(&mut self, req: &ConnectRequest) -> Result<ResolvedEndpoint> {
        self.disconnect().await?;

        let stop = Arc::new(AtomicBool::new(false));
        *self.stop_flag.lock().await = Some(stop.clone());

        if req.role == "host" {
            let local_v6 = detect_local_ipv6().await;
            let host_v6 = local_v6
                .preferred_address
                .ok_or_else(|| anyhow!("本机无公网 IPv6 地址，无法开启 IPv6 直连监听"))?;
            self.start_v6_to_v4_proxy(req.target_port, req.target_port, stop.clone())
                .await?;
            for (_name, extra_port) in &req.extra_ports {
                self.start_v6_to_v4_proxy(*extra_port, *extra_port, stop.clone())
                    .await?;
            }
            Ok(ResolvedEndpoint {
                channel_id: self.id.clone(),
                local_or_remote_host: host_v6.clone(),
                port: req.target_port,
                extra_ports: req.extra_ports.clone(),
                detail: format!(
                    "已启动 IPv6->IPv4 转发 [::]:{} -> 127.0.0.1:{} (本机公网 IPv6: {host_v6})",
                    req.target_port, req.target_port
                ),
            })
        } else {
            let remote_str = req
                .remote_ipv6
                .as_deref()
                .ok_or_else(|| anyhow!("房间码未包含房主公网 IPv6 地址"))?;
            let remote_v6: Ipv6Addr = remote_str
                .parse()
                .map_err(|_| anyhow!("无效的 IPv6 地址: {remote_str}"))?;
            let local_port = if req.local_bind_port > 0 {
                req.local_bind_port
            } else {
                req.target_port
            };
            self.start_v4_to_v6_proxy(local_port, remote_v6, req.target_port, stop.clone())
                .await?;
            for (_name, extra_port) in &req.extra_ports {
                self.start_v4_to_v6_proxy(*extra_port, remote_v6, *extra_port, stop.clone())
                    .await?;
            }
            Ok(ResolvedEndpoint {
                channel_id: self.id.clone(),
                local_or_remote_host: "127.0.0.1".into(),
                port: local_port,
                extra_ports: req.extra_ports.clone(),
                detail: format!(
                    "已启动本地 4-to-6 代理 127.0.0.1:{local_port} -> [{remote_str}]:{}",
                    req.target_port
                ),
            })
        }
    }

    async fn live_metrics(&self) -> Result<ChannelMetrics> {
        if let Some(m) = self.last_metrics.lock().await.clone() {
            return Ok(m);
        }
        Ok(ChannelMetrics {
            channel_id: self.id.clone(),
            label: "公网 IPv6 直连 (本地 4-to-6 代理)".into(),
            kind: self.kind(),
            rtt_p50_ms: 0.0,
            rtt_p95_ms: 0.0,
            jitter_ms: 0.0,
            packet_loss_pct: 0.0,
            score: 99999.0,
            reachable: false,
            path_type: PathType::Unavailable,
            detail: "尚未执行 IPv6 探测".into(),
        })
    }

    async fn disconnect(&mut self) -> Result<()> {
        if let Some(flag) = self.stop_flag.lock().await.take() {
            flag.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
}
