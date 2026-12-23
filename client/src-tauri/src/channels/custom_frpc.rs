//! Generalized frpc / SakuraFrp / Custom Relay Channel Support:
//! - Form mode: serverAddr/serverPort/auth.token/proxy_type(udp/tcp/sudp/stcp/visitor_sudp/visitor_stcp)
//! - Raw TOML mode: import or paste any existing `frpc.toml` or visitor configuration
//! - Real TCP handshake health check & latency probe against `serverAddr:serverPort`
//! - Managed by bundled official `frpc.exe` + Windows Job Object (zero zombie processes)

use super::frp::find_frpc_binary;
use super::manual::run_tcp_connect_probe;
use super::{ChannelKind, ChannelMetrics, PathType, ResolvedEndpoint};
use crate::probe::compute_channel_score;
use crate::process_guard::{attach_child_to_job, JobGuard};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::lookup_host;
use tokio::process::{Child, Command};
use tokio::time::timeout;

fn default_preset() -> String {
    "generic_frpc".into()
}

fn default_mode() -> String {
    "form".into()
}

fn default_frp_port() -> u16 {
    7000
}

fn default_transport() -> String {
    "tcp".into()
}

fn default_proxy_type() -> String {
    "udp".into()
}

fn default_local_ip() -> String {
    "127.0.0.1".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomFrpcProfile {
    pub id: String,
    pub name: String,
    #[serde(default = "default_preset")]
    pub preset: String, // "self_hosted" | "sakura_frp" | "generic_frpc"
    #[serde(default = "default_mode")]
    pub mode: String, // "form" | "raw_toml"
    #[serde(default)]
    pub server_addr: String,
    #[serde(default = "default_frp_port")]
    pub server_port: u16,
    #[serde(default)]
    pub auth_token: String,
    #[serde(default = "default_transport")]
    pub transport: String, // "tcp" | "quic" | "kcp"
    #[serde(default = "default_proxy_type")]
    pub proxy_type: String, // "udp" | "tcp" | "sudp" | "stcp" | "visitor_sudp" | "visitor_stcp"
    #[serde(default)]
    pub proxy_name: String,
    #[serde(default = "default_local_ip")]
    pub local_ip: String,
    #[serde(default)]
    pub local_port: u16,
    #[serde(default)]
    pub remote_port: Option<u16>,
    #[serde(default)]
    pub secret_key: String,
    #[serde(default)]
    pub server_name: String,
    #[serde(default)]
    pub bind_port: Option<u16>,
    #[serde(default)]
    pub raw_toml: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedFrpcTomlPreview {
    pub valid: bool,
    pub server_addr: Option<String>,
    pub server_port: Option<u16>,
    pub proxies_count: usize,
    pub visitors_count: usize,
    pub primary_type: Option<String>,
    pub suggested_host: Option<String>,
    pub suggested_port: Option<u16>,
    pub summary: String,
}

pub fn custom_frpc_channel_id(id: &str) -> String {
    let trimmed = id.trim();
    if trimmed.starts_with("cfrp-") {
        trimmed.to_string()
    } else {
        format!("cfrp-{trimmed}")
    }
}

pub fn preset_label(preset: &str) -> &'static str {
    match preset {
        "sakura_frp" => "樱花 FRP / frpc",
        "self_hosted" => "自建 frps",
        _ => "通用 frpc",
    }
}

/// Validate and inspect an imported `frpc.toml` or visitor TOML configuration.
pub fn parse_frpc_toml_preview(raw_toml: &str) -> Result<ParsedFrpcTomlPreview> {
    let trimmed = raw_toml.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("frpc.toml 内容为空"));
    }
    let val: toml::Value =
        toml::from_str(trimmed).map_err(|e| anyhow!("TOML 语法解析失败: {e}"))?;

    let server_addr = val
        .get("serverAddr")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let server_port = val
        .get("serverPort")
        .and_then(|v| v.as_integer())
        .and_then(|n| u16::try_from(n).ok());

    let proxies = val
        .get("proxies")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let visitors = val
        .get("visitors")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut primary_type: Option<String> = None;
    let mut suggested_host: Option<String> = None;
    let mut suggested_port: Option<u16> = None;

    if let Some(first_v) = visitors.first() {
        primary_type = first_v
            .get("type")
            .and_then(|v| v.as_str())
            .map(|s| format!("visitor_{s}"));
        suggested_host = first_v
            .get("bindAddr")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| Some("127.0.0.1".into()));
        suggested_port = first_v
            .get("bindPort")
            .and_then(|v| v.as_integer())
            .and_then(|n| u16::try_from(n).ok());
    } else if let Some(first_p) = proxies.first() {
        let ptype = first_p
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("udp")
            .to_string();
        primary_type = Some(ptype.clone());
        let remote_p = first_p
            .get("remotePort")
            .and_then(|v| v.as_integer())
            .and_then(|n| u16::try_from(n).ok());
        let local_p = first_p
            .get("localPort")
            .and_then(|v| v.as_integer())
            .and_then(|n| u16::try_from(n).ok());
        if matches!(ptype.as_str(), "udp" | "tcp") {
            suggested_host = server_addr.clone();
            suggested_port = remote_p.or(local_p);
        } else {
            suggested_host = Some("127.0.0.1".into());
            suggested_port = local_p;
        }
    }

    let summary = format!(
        "服务器 {}:{} · {} 条代理 / {} 条 visitor{}",
        server_addr.as_deref().unwrap_or("未指定"),
        server_port.map(|p| p.to_string()).unwrap_or_else(|| "?".into()),
        proxies.len(),
        visitors.len(),
        match (&suggested_host, suggested_port) {
            (Some(h), Some(p)) => format!(" · 建议端点 {h}:{p}"),
            _ => String::new(),
        }
    );

    Ok(ParsedFrpcTomlPreview {
        valid: true,
        server_addr,
        server_port,
        proxies_count: proxies.len(),
        visitors_count: visitors.len(),
        primary_type,
        suggested_host,
        suggested_port,
        summary,
    })
}

/// Build the runnable frpc.toml content and compute the resolved endpoint `(toml, host, port, is_public_endpoint)`.
pub fn build_custom_frpc_toml(
    profile: &CustomFrpcProfile,
    override_local_port: Option<u16>,
) -> Result<(String, String, u16, bool)> {
    if profile.mode == "raw_toml" {
        let preview = parse_frpc_toml_preview(&profile.raw_toml)?;
        let host = preview
            .suggested_host
            .or(preview.server_addr)
            .unwrap_or_else(|| "127.0.0.1".into());
        let port = preview
            .suggested_port
            .or(override_local_port)
            .unwrap_or(0);
        let is_public = host != "127.0.0.1" && host != "localhost" && port > 0;
        return Ok((profile.raw_toml.clone(), host, port, is_public));
    }

    let server_addr = profile.server_addr.trim();
    if server_addr.is_empty() || profile.server_port == 0 {
        return Err(anyhow!(
            "通用 frpc 配置「{}」缺少 serverAddr 或 serverPort",
            profile.name
        ));
    }

    let transport = match profile.transport.to_ascii_lowercase().as_str() {
        "quic" => "quic",
        "kcp" => "kcp",
        _ => "tcp",
    };

    let mut cfg = format!(
        "serverAddr = \"{server_addr}\"\nserverPort = {}\ntransport.protocol = \"{transport}\"\n",
        profile.server_port
    );
    if !profile.auth_token.trim().is_empty() {
        cfg.push_str(&format!(
            "auth.method = \"token\"\nauth.token = \"{}\"\n",
            profile.auth_token.trim()
        ));
    }

    let ptype = profile.proxy_type.to_ascii_lowercase();
    let proxy_name = if profile.proxy_name.trim().is_empty() {
        format!("sr-custom-{}", profile.id)
    } else {
        profile.proxy_name.trim().to_string()
    };
    let local_ip = if profile.local_ip.trim().is_empty() {
        "127.0.0.1"
    } else {
        profile.local_ip.trim()
    };
    let effective_local_port = if profile.local_port > 0 {
        profile.local_port
    } else {
        override_local_port.unwrap_or(27015)
    };

    match ptype.as_str() {
        "udp" | "tcp" => {
            let remote_port = profile.remote_port.unwrap_or(effective_local_port);
            cfg.push_str(&format!(
                "\n[[proxies]]\nname = \"{proxy_name}\"\ntype = \"{ptype}\"\nlocalIP = \"{local_ip}\"\nlocalPort = {effective_local_port}\nremotePort = {remote_port}\n"
            ));
            Ok((cfg, server_addr.to_string(), remote_port, true))
        }
        "sudp" | "stcp" => {
            let secret = if profile.secret_key.trim().is_empty() {
                "steam-relay-secret"
            } else {
                profile.secret_key.trim()
            };
            cfg.push_str(&format!(
                "\n[[proxies]]\nname = \"{proxy_name}\"\ntype = \"{ptype}\"\nsecretKey = \"{secret}\"\nlocalIP = \"{local_ip}\"\nlocalPort = {effective_local_port}\n"
            ));
            Ok((cfg, "127.0.0.1".into(), effective_local_port, false))
        }
        "visitor_sudp" | "visitor_stcp" => {
            let vtype = ptype.strip_prefix("visitor_").unwrap_or("sudp");
            let server_name = if profile.server_name.trim().is_empty() {
                proxy_name.clone()
            } else {
                profile.server_name.trim().to_string()
            };
            let secret = if profile.secret_key.trim().is_empty() {
                "steam-relay-secret"
            } else {
                profile.secret_key.trim()
            };
            let bind_port = profile.bind_port.unwrap_or(effective_local_port);
            cfg.push_str(&format!(
                "\n[[visitors]]\nname = \"{proxy_name}-visitor\"\ntype = \"{vtype}\"\nserverName = \"{server_name}\"\nsecretKey = \"{secret}\"\nbindAddr = \"127.0.0.1\"\nbindPort = {bind_port}\n"
            ));
            Ok((cfg, "127.0.0.1".into(), bind_port, false))
        }
        other => Err(anyhow!("不支持的 frpc 代理类型: {other}")),
    }
}

/// Health check & TCP handshake latency probe for a custom frpc / SakuraFrp profile.
pub async fn probe_custom_frpc(
    profile: &CustomFrpcProfile,
    frpc_path: Option<&str>,
) -> ChannelMetrics {
    let channel_id = custom_frpc_channel_id(&profile.id);
    let label = format!("{} ({})", profile.name, preset_label(&profile.preset));
    let kind = ChannelKind::CustomFrpc {
        profile_id: profile.id.clone(),
        preset: profile.preset.clone(),
        proxy_type: if profile.mode == "raw_toml" {
            "raw_toml".into()
        } else {
            profile.proxy_type.clone()
        },
    };

    if find_frpc_binary(frpc_path).is_none() {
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
            detail: "未检测到官方 frpc.exe（应已随安装包内置，或可在设置中一键准备）".into(),
        };
    }

    let (server_addr, server_port) = if profile.mode == "raw_toml" {
        match parse_frpc_toml_preview(&profile.raw_toml) {
            Ok(p) => (
                p.server_addr.unwrap_or_default(),
                p.server_port.unwrap_or(0),
            ),
            Err(e) => {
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
                    detail: format!("frpc.toml 解析失败：{e}"),
                };
            }
        }
    } else {
        (profile.server_addr.trim().to_string(), profile.server_port)
    };

    if server_addr.is_empty() || server_port == 0 {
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
            detail: "未配置 frps 服务器地址或端口".into(),
        };
    }

    let target_str = format!("{server_addr}:{server_port}");
    let resolved = match timeout(Duration::from_secs(3), lookup_host(&target_str)).await {
        Ok(Ok(mut it)) => match it.next() {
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
                    detail: format!("无法解析 frps 地址 `{server_addr}`"),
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
                detail: format!("解析 frps `{target_str}` 超时"),
            };
        }
    };

    let (p50, p95, jitter, loss, ok_cnt, reachable) =
        run_tcp_connect_probe(resolved, 5, 60, 1200).await;
    let score = compute_channel_score(p95, jitter, loss, 6.0, reachable);
    ChannelMetrics {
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
            PathType::SelfHostedRelay
        } else {
            PathType::Unavailable
        },
        detail: if reachable {
            format!(
                "frps 控制口 {target_str} TCP 实测 {ok_cnt}/5 连通（模式 {}）",
                if profile.mode == "raw_toml" {
                    "frpc.toml"
                } else {
                    profile.proxy_type.as_str()
                }
            )
        } else {
            format!("无法连接到 frps 控制口 {target_str}（请检查地址、端口与网络）")
        },
    }
}

/// Process manager for custom frpc / SakuraFrp tunnels (attached to Windows Job Object).
pub struct CustomFrpcHandle {
    child: Option<Child>,
    temp_cfg: Option<PathBuf>,
}

impl CustomFrpcHandle {
    pub fn new() -> Self {
        Self {
            child: None,
            temp_cfg: None,
        }
    }

    pub async fn start(
        &mut self,
        profile: &CustomFrpcProfile,
        override_local_port: Option<u16>,
        frpc_path: Option<&str>,
        job_guard: &Arc<Option<JobGuard>>,
    ) -> Result<(ResolvedEndpoint, bool)> {
        self.stop().await;

        let frpc_bin = find_frpc_binary(frpc_path).ok_or_else(|| {
            anyhow!("未找到官方 frpc.exe，请先在设置页点击「下载/更新官方 frpc」")
        })?;

        let (toml_content, host, port, is_public) =
            build_custom_frpc_toml(profile, override_local_port)?;

        let cfg_dir = std::env::temp_dir().join("steam-relay-frp");
        fs::create_dir_all(&cfg_dir)?;
        let safe_id: String = profile
            .id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let cfg_path = cfg_dir.join(format!("custom-{safe_id}-{}.toml", std::process::id()));
        fs::write(&cfg_path, &toml_content)
            .with_context(|| format!("无法写入临时 frpc 配置 {}", cfg_path.display()))?;

        let mut cmd = Command::new(&frpc_bin);
        cmd.arg("-c")
            .arg(&cfg_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("启动 frpc 失败: {}", frpc_bin.display()))?;
        attach_child_to_job(job_guard, &child);
        tokio::time::sleep(Duration::from_millis(1200)).await;

        if let Some(status) = child.try_wait()? {
            let _ = fs::remove_file(&cfg_path);
            return Err(anyhow!(
                "frpc 启动后立即退出（exit={status}），请检查 serverAddr / token / 端口或 frpc.toml 内容"
            ));
        }

        self.child = Some(child);
        self.temp_cfg = Some(cfg_path);

        let ep = ResolvedEndpoint {
            channel_id: custom_frpc_channel_id(&profile.id),
            local_or_remote_host: host.clone(),
            port,
            extra_ports: Vec::new(),
            detail: format!(
                "{}「{}」已启动 -> {host}:{port}",
                preset_label(&profile.preset),
                profile.name
            ),
        };
        Ok((ep, is_public))
    }

    pub async fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill().await;
            let _ = c.wait().await;
        }
        if let Some(cfg) = self.temp_cfg.take() {
            let _ = fs::remove_file(cfg);
        }
    }
}
