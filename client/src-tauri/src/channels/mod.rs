//! Unified Channel Abstraction (`ChannelProvider`) and shared telemetry/endpoint models.

pub mod custom_frpc;
pub mod easytier;
pub mod frp;
pub mod ipv6;
pub mod manual;

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FrpMode {
    Sudp,
    Udp,
    Stcp,
    Tcp,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FrpTransport {
    Tcp,
    Quic,
    Kcp,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PathType {
    DirectIpv6,
    DirectP2p,
    SelfHostedRelay,
    ManualForward,
    Official,
    Unavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChannelKind {
    Frp {
        server_id: String,
        mode: FrpMode,
        transport: FrpTransport,
    },
    CustomFrpc {
        profile_id: String,
        preset: String,
        proxy_type: String,
    },
    ManualForward {
        protocol: String,
        remote_host: String,
        remote_port: u16,
    },
    Ipv6Direct {
        use_local_v4_proxy: bool,
    },
    VlanEasyTier {
        relay_peer: String,
        enable_broadcast: bool,
    },
    OfficialFallback,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelMetrics {
    pub channel_id: String,
    pub label: String,
    pub kind: ChannelKind,
    pub rtt_p50_ms: f32,
    pub rtt_p95_ms: f32,
    pub jitter_ms: f32,
    pub packet_loss_pct: f32,
    pub score: f32,
    pub reachable: bool,
    pub path_type: PathType,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedEndpoint {
    pub channel_id: String,
    pub local_or_remote_host: String,
    pub port: u16,
    pub extra_ports: Vec<(String, u16)>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayNodeConfig {
    pub id: String,
    pub name: String,
    pub server_addr: String,
    pub server_port: u16,
    pub auth_token: String,
    pub probe_proxy_name: String,
    pub probe_secret_key: String,
    pub transport: FrpTransport,
}

impl Default for RelayNodeConfig {
    fn default() -> Self {
        Self {
            id: "default".into(),
            name: "自建中转 (relay.example.com:443)".into(),
            server_addr: "relay.example.com".into(),
            server_port: 443,
            // Token MUST be entered by user or loaded from local config (never hardcoded in git)
            auth_token: String::new(),
            probe_proxy_name: "sr-probe-echo".into(),
            probe_secret_key: "".into(),
            transport: FrpTransport::Tcp,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeTarget {
    pub relay_node: RelayNodeConfig,
    pub remote_ipv6: Option<String>,
    pub remote_ipv6_probe_port: Option<u16>,
    pub easytier_peer_ip: Option<String>,
    pub frpc_path: Option<String>,
    pub easytier_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectRequest {
    pub role: String, // "host" | "client"
    pub proxy_name: String,
    pub secret_key: String,
    pub target_port: u16,
    pub local_bind_port: u16,
    #[serde(default)]
    pub extra_ports: Vec<(String, u16)>,
    #[serde(default)]
    pub enable_broadcast: bool,
    pub relay_node: RelayNodeConfig,
    pub remote_ipv6: Option<String>,
    pub easytier_network_name: Option<String>,
    pub easytier_network_secret: Option<String>,
    pub frpc_path: Option<String>,
    pub easytier_path: Option<String>,
}

#[async_trait]
pub trait ChannelProvider: Send + Sync {
    fn id(&self) -> &str;
    fn kind(&self) -> ChannelKind;
    async fn probe(&self, target: &ProbeTarget) -> Result<ChannelMetrics>;
    async fn connect(&mut self, req: &ConnectRequest) -> Result<ResolvedEndpoint>;
    async fn live_metrics(&self) -> Result<ChannelMetrics>;
    async fn disconnect(&mut self) -> Result<()>;
}
