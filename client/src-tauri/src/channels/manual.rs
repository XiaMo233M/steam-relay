//! Manual port-forwarding channel support (SakuraFrp client external address, Sunlogin / 向日葵,
//! router port-forwarding, Oray / 花生壳, Tailscale/ZeroTier fixed IP, etc.).
//! - Direct endpoint resolution (`remote_host:remote_port`) with optional local port & notes
//! - Real TCP handshake RTT probe (P50/P95/jitter/loss) for TCP/both channels
//! - Honest DNS + SRPB/socket health check for UDP channels (never fabricates RTT)

use super::{ChannelKind, ChannelMetrics, PathType, ResolvedEndpoint};
use crate::probe::{compute_channel_score, run_udp_echo_probe};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::{lookup_host, TcpStream, UdpSocket};
use tokio::time::{timeout, Instant};

fn default_provider_tag() -> String {
    "custom".into()
}

fn default_protocol() -> String {
    "udp".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManualChannelConfig {
    pub id: String,
    pub name: String,
    #[serde(default = "default_provider_tag")]
    pub provider_tag: String, // "sakura_frp" | "sunlogin" | "port_forward" | "custom"
    #[serde(default = "default_protocol")]
    pub protocol: String, // "udp" | "tcp" | "both"
    pub remote_host: String,
    pub remote_port: u16,
    #[serde(default)]
    pub local_port: u16,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub note: String,
}

pub fn manual_channel_id(id: &str) -> String {
    let trimmed = id.trim();
    if trimmed.starts_with("manual-") {
        trimmed.to_string()
    } else {
        format!("manual-{trimmed}")
    }
}

pub fn provider_tag_label(tag: &str) -> &'static str {
    match tag {
        "sakura_frp" => "樱花 FRP",
        "sunlogin" => "向日葵",
        "port_forward" => "端口转发",
        _ => "手动通道",
    }
}

/// Measure real TCP connect RTT over `count` samples (P50, P95, RFC 3550 jitter, loss %).
pub async fn run_tcp_connect_probe(
    target: SocketAddr,
    count: u32,
    interval_ms: u64,
    per_connect_timeout_ms: u64,
) -> (f32, f32, f32, f32, u32, bool) {
    let mut rtts: Vec<f32> = Vec::with_capacity(count as usize);
    let mut jitter_ms: f32 = 0.0;
    let mut prev_rtt: Option<f32> = None;

    for i in 0..count {
        let start = Instant::now();
        let wait = Duration::from_millis(per_connect_timeout_ms);
        if let Ok(Ok(stream)) = timeout(wait, TcpStream::connect(target)).await {
            let rtt = start.elapsed().as_secs_f32() * 1000.0;
            drop(stream);
            rtts.push(rtt);
            if let Some(prev) = prev_rtt {
                let diff = (rtt - prev).abs();
                jitter_ms += (diff - jitter_ms) / 16.0;
            }
            prev_rtt = Some(rtt);
        }
        if i + 1 < count {
            tokio::time::sleep(Duration::from_millis(interval_ms)).await;
        }
    }

    let received = rtts.len() as u32;
    if received == 0 {
        return (0.0, 0.0, 0.0, 100.0, 0, false);
    }

    rtts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p50 = rtts[rtts.len() / 2];
    let p95_idx = ((rtts.len() - 1) as f32 * 0.95).round() as usize;
    let p95 = rtts[p95_idx.min(rtts.len() - 1)];
    let loss_pct = ((count.saturating_sub(received)) as f32 * 100.0) / (count.max(1) as f32);

    (
        (p50 * 100.0).round() / 100.0,
        (p95 * 100.0).round() / 100.0,
        (jitter_ms * 100.0).round() / 100.0,
        (loss_pct * 100.0).round() / 100.0,
        received,
        true,
    )
}

/// Probe a manual port-forwarding channel (health check + real latency where protocol supports it).
pub async fn probe_manual_channel(cfg: &ManualChannelConfig) -> ChannelMetrics {
    let channel_id = manual_channel_id(&cfg.id);
    let tag_zh = provider_tag_label(&cfg.provider_tag);
    let label = format!("{} ({})", cfg.name, tag_zh);
    let kind = ChannelKind::ManualForward {
        protocol: cfg.protocol.clone(),
        remote_host: cfg.remote_host.clone(),
        remote_port: cfg.remote_port,
    };

    let host = cfg.remote_host.trim();
    if host.is_empty() || cfg.remote_port == 0 {
        return ChannelMetrics {
            channel_id,
            label,
            kind,
            rtt_p50_ms: 0.0,
            rtt_p95_ms: 0.0,
            jitter_ms: 0.0,
            packet_loss_pct: 100.0,
            score: 99999.0,
            reachable: false,
            path_type: PathType::Unavailable,
            detail: "通道配置不完整：请填写外部主机/域名与端口".into(),
        };
    }

    let lookup_target = format!("{host}:{}", cfg.remote_port);
    let resolved_addr = match timeout(Duration::from_secs(3), lookup_host(&lookup_target)).await {
        Ok(Ok(mut iter)) => match iter.next() {
            Some(addr) => addr,
            None => {
                return ChannelMetrics {
                    channel_id,
                    label,
                    kind,
                    rtt_p50_ms: 0.0,
                    rtt_p95_ms: 0.0,
                    jitter_ms: 0.0,
                    packet_loss_pct: 100.0,
                    score: 99999.0,
                    reachable: false,
                    path_type: PathType::Unavailable,
                    detail: format!("DNS 解析 `{host}` 无可用 IP"),
                };
            }
        },
        _ => {
            return ChannelMetrics {
                channel_id,
                label,
                kind,
                rtt_p50_ms: 0.0,
                rtt_p95_ms: 0.0,
                jitter_ms: 0.0,
                packet_loss_pct: 100.0,
                score: 99999.0,
                reachable: false,
                path_type: PathType::Unavailable,
                detail: format!("无法解析外部地址 `{lookup_target}`，请检查域名与网络"),
            };
        }
    };

    let proto_lower = cfg.protocol.to_ascii_lowercase();
    if proto_lower == "tcp" || proto_lower == "both" {
        let (p50, p95, jitter, loss, ok_cnt, reachable) =
            run_tcp_connect_probe(resolved_addr, 5, 60, 1200).await;
        let score = compute_channel_score(p95, jitter, loss, 4.0, reachable);
        return ChannelMetrics {
            channel_id,
            label,
            kind,
            rtt_p50_ms: p50,
            rtt_p95_ms: p95,
            jitter_ms: jitter,
            packet_loss_pct: loss,
            score,
            reachable,
            path_type: if reachable {
                PathType::ManualForward
            } else {
                PathType::Unavailable
            },
            detail: if reachable {
                format!(
                    "TCP 握手实测 {ok_cnt}/5 成功 -> {} ({}) {}",
                    lookup_target,
                    resolved_addr.ip(),
                    if cfg.note.trim().is_empty() {
                        String::new()
                    } else {
                        format!("· {}", cfg.note.trim())
                    }
                )
            } else {
                format!(
                    "TCP 握手超时：{lookup_target}（{}）未监听或被防火墙拦截（若游戏未启动属正常）",
                    resolved_addr.ip()
                )
            },
        };
    }

    // UDP manual channel: try SRPB echo first; if peer doesn't speak SRPB, verify DNS + UDP socket path honestly.
    if let Ok(summary) = run_udp_echo_probe(resolved_addr, 6, 40, 220).await {
        if summary.reachable {
            let score = compute_channel_score(
                summary.rtt_p95_ms,
                summary.jitter_ms,
                summary.packet_loss_pct,
                4.0,
                true,
            );
            return ChannelMetrics {
                channel_id,
                label,
                kind,
                rtt_p50_ms: summary.rtt_p50_ms,
                rtt_p95_ms: summary.rtt_p95_ms,
                jitter_ms: summary.jitter_ms,
                packet_loss_pct: summary.packet_loss_pct,
                score,
                reachable: true,
                path_type: PathType::ManualForward,
                detail: format!(
                    "UDP SRPB 实测 {}/{} 包到达 -> {}",
                    summary.received, summary.sent, lookup_target
                ),
            };
        }
    }

    let bind_addr = match resolved_addr {
        SocketAddr::V4(_) => "0.0.0.0:0",
        SocketAddr::V6(_) => "[::]:0",
    };
    let udp_ok = match UdpSocket::bind(bind_addr).await {
        Ok(sock) => sock.connect(resolved_addr).await.is_ok(),
        Err(_) => false,
    };

    ChannelMetrics {
        channel_id,
        label,
        kind,
        rtt_p50_ms: 0.0,
        rtt_p95_ms: 0.0,
        jitter_ms: 0.0,
        packet_loss_pct: if udp_ok { 0.0 } else { 100.0 },
        score: if udp_ok { 4500.0 } else { 99999.0 },
        reachable: udp_ok,
        path_type: if udp_ok {
            PathType::ManualForward
        } else {
            PathType::Unavailable
        },
        detail: if udp_ok {
            format!(
                "DNS 解析就绪 ({}) · 外部 UDP {} 可直填游戏（外部工具未运行 SRPB 探针，不虚构延迟）{}",
                resolved_addr.ip(),
                lookup_target,
                if cfg.note.trim().is_empty() {
                    String::new()
                } else {
                    format!(" · {}", cfg.note.trim())
                }
            )
        } else {
            format!("本机无法建立到 {lookup_target} 的 UDP 套接字")
        },
    }
}

/// Resolve a manual channel directly into a unified game endpoint.
pub fn resolve_manual_endpoint(cfg: &ManualChannelConfig) -> Result<ResolvedEndpoint> {
    let host = cfg.remote_host.trim();
    if host.is_empty() || cfg.remote_port == 0 {
        return Err(anyhow!(
            "手动通道「{}」缺少有效的外部地址或端口",
            cfg.name
        ));
    }
    let local_note = if cfg.local_port > 0 {
        format!("（映射自本机端口 {}）", cfg.local_port)
    } else {
        String::new()
    };
    let extra_note = if cfg.note.trim().is_empty() {
        String::new()
    } else {
        format!(" · 备注：{}", cfg.note.trim())
    };
    Ok(ResolvedEndpoint {
        channel_id: manual_channel_id(&cfg.id),
        local_or_remote_host: host.to_string(),
        port: cfg.remote_port,
        extra_ports: Vec::new(),
        detail: format!(
            "{}手动通道「{}」({} {}:{}{local_note}){extra_note}",
            provider_tag_label(&cfg.provider_tag),
            cfg.name,
            cfg.protocol.to_ascii_uppercase(),
            host,
            cfg.remote_port
        ),
    })
}
