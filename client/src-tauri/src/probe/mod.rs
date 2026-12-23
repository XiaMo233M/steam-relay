//! Real UDP Echo Probe (`SRPB` v1) client and local responder.
//! Measures P50 RTT, P95 RTT, RFC 3550 jitter, packet loss %, and Architecture §4.5 composite score.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::UdpSocket;
use tokio::time::timeout;

pub const SRPB_MAGIC: &[u8; 4] = b"SRPB";
pub const SRPB_PACKET_SIZE: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeSummary {
    pub sent: u32,
    pub received: u32,
    pub rtt_p50_ms: f32,
    pub rtt_p95_ms: f32,
    pub jitter_ms: f32,
    pub packet_loss_pct: f32,
    pub reachable: bool,
}

fn now_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}

pub fn encode_srpb_packet(seq: u32, client_us: u64, server_us: u64) -> [u8; SRPB_PACKET_SIZE] {
    let mut buf = [0u8; SRPB_PACKET_SIZE];
    buf[0..4].copy_from_slice(SRPB_MAGIC);
    buf[4..8].copy_from_slice(&seq.to_le_bytes());
    buf[8..16].copy_from_slice(&client_us.to_le_bytes());
    buf[16..24].copy_from_slice(&server_us.to_le_bytes());
    buf
}

pub fn decode_srpb_packet(data: &[u8]) -> Option<(u32, u64, u64)> {
    if data.len() < 24 || &data[0..4] != SRPB_MAGIC {
        return None;
    }
    let seq = u32::from_le_bytes(data[4..8].try_into().ok()?);
    let client_us = u64::from_le_bytes(data[8..16].try_into().ok()?);
    let server_us = u64::from_le_bytes(data[16..24].try_into().ok()?);
    Some((seq, client_us, server_us))
}

/// Send `count` UDP Echo probes (64B each, `interval_ms` apart) to `target` and compute telemetry.
pub async fn run_udp_echo_probe(
    target: SocketAddr,
    count: u32,
    interval_ms: u64,
    per_packet_timeout_ms: u64,
) -> Result<ProbeSummary> {
    let bind_addr = match target {
        SocketAddr::V4(_) => "0.0.0.0:0",
        SocketAddr::V6(_) => "[::]:0",
    };
    let sock = UdpSocket::bind(bind_addr).await?;
    sock.connect(target).await?;

    let mut rtts: Vec<f32> = Vec::with_capacity(count as usize);
    let mut jitter_ms: f32 = 0.0;
    let mut prev_rtt: Option<f32> = None;
    let mut recv_buf = [0u8; 512];

    for seq in 0..count {
        let t0 = now_micros();
        let pkt = encode_srpb_packet(seq, t0, 0);
        if sock.send(&pkt).await.is_ok() {
            let wait = Duration::from_millis(per_packet_timeout_ms);
            if let Ok(Ok(n)) = timeout(wait, sock.recv(&mut recv_buf)).await {
                if let Some((rseq, rts, _sts)) = decode_srpb_packet(&recv_buf[..n]) {
                    if rseq == seq {
                        let t1 = now_micros();
                        let rtt = (t1.saturating_sub(rts) as f32) / 1000.0;
                        rtts.push(rtt);
                        if let Some(prev) = prev_rtt {
                            let diff = (rtt - prev).abs();
                            jitter_ms += (diff - jitter_ms) / 16.0;
                        }
                        prev_rtt = Some(rtt);
                    }
                }
            }
        }
        if seq + 1 < count {
            tokio::time::sleep(Duration::from_millis(interval_ms)).await;
        }
    }

    let received = rtts.len() as u32;
    if received == 0 {
        return Ok(ProbeSummary {
            sent: count,
            received: 0,
            rtt_p50_ms: 0.0,
            rtt_p95_ms: 0.0,
            jitter_ms: 0.0,
            packet_loss_pct: 100.0,
            reachable: false,
        });
    }

    rtts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p50 = rtts[rtts.len() / 2];
    let p95_idx = ((rtts.len() - 1) as f32 * 0.95).round() as usize;
    let p95 = rtts[p95_idx.min(rtts.len() - 1)];
    let loss_pct = ((count.saturating_sub(received)) as f32 * 100.0) / (count.max(1) as f32);

    Ok(ProbeSummary {
        sent: count,
        received,
        rtt_p50_ms: (p50 * 100.0).round() / 100.0,
        rtt_p95_ms: (p95 * 100.0).round() / 100.0,
        jitter_ms: (jitter_ms * 100.0).round() / 100.0,
        packet_loss_pct: (loss_pct * 100.0).round() / 100.0,
        reachable: true,
    })
}

/// Architecture §4.5 composite channel score (lower is better).
pub fn compute_channel_score(
    rtt_p95_ms: f32,
    jitter_ms: f32,
    packet_loss_pct: f32,
    policy_penalty: f32,
    reachable: bool,
) -> f32 {
    if !reachable {
        return 99999.0;
    }
    let raw = rtt_p95_ms + 3.0 * jitter_ms + 15.0 * packet_loss_pct + policy_penalty;
    (raw * 100.0).round() / 100.0
}

/// Lightweight local UDP Echo responder (runs on host PC so peers can probe IPv6/EasyTier directly).
pub struct LocalEchoResponder {
    stop_flag: Arc<AtomicBool>,
    pub bound_addr: SocketAddr,
}

impl LocalEchoResponder {
    pub async fn start(bind_addr: &str) -> Result<Self> {
        let sock = UdpSocket::bind(bind_addr)
            .await
            .map_err(|e| anyhow!("failed to bind local echo responder on {bind_addr}: {e}"))?;
        let bound_addr = sock.local_addr()?;
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_flag.clone();

        tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            while !stop_clone.load(Ordering::Relaxed) {
                match timeout(Duration::from_millis(500), sock.recv_from(&mut buf)).await {
                    Ok(Ok((n, peer))) => {
                        if let Some((seq, client_us, _)) = decode_srpb_packet(&buf[..n]) {
                            let server_us = now_micros();
                            let reply = encode_srpb_packet(seq, client_us, server_us);
                            let _ = sock.send_to(&reply, peer).await;
                        }
                    }
                    _ => continue,
                }
            }
        });

        Ok(Self {
            stop_flag,
            bound_addr,
        })
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

impl Drop for LocalEchoResponder {
    fn drop(&mut self) {
        self.stop();
    }
}
