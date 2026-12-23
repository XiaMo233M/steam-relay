//! EasyTier Virtual LAN ChannelProvider (P2: real detect, SHA-256 verified auto-download,
//! live launch with `--enable-udp-broadcast-relay`, strict 10.14.0.0/24 isolation).
//! Security redline: explicitly skips `WinDivert64.sys` / `Packet.dll` during extraction!

use super::{
    ChannelKind, ChannelMetrics, ChannelProvider, ConnectRequest, PathType, ProbeTarget,
    ResolvedEndpoint,
};
use crate::downloader::{
    app_bin_dir, build_candidate_urls, download_with_fallback, extract_zip, find_file_recursive,
    TaskManager,
};
use crate::probe::{compute_channel_score, run_udp_echo_probe};
use crate::process_guard::{attach_child_to_job, JobGuard};
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use tokio::sync::{watch, Mutex};

pub const EASYTIER_VERSION: &str = "v2.6.4";
pub const EASYTIER_ASSET_NAME: &str = "easytier-windows-x86_64-v2.6.4.zip";
pub const EASYTIER_OFFICIAL_URL: &str =
    "https://github.com/EasyTier/EasyTier/releases/download/v2.6.4/easytier-windows-x86_64-v2.6.4.zip";
pub const EASYTIER_EXPECTED_SHA256: &str =
    "27af91e270e554709b048bd32327fefd2dfce5062ae1e8701af7550c6f525f84";
const DEFAULT_GH_MIRRORS: &[&str] = &["https://gh-proxy.com", "https://ghfast.top"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EasyTierStatus {
    pub installed: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub expected_version: String,
    pub wintun_present: bool,
    pub is_admin: bool,
    pub source_label: String,
    pub managed_target_dir: String,
    pub download_url: String,
    pub install_hint_zh: String,
}

fn is_bundled_easytier_path(p: &Path) -> bool {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return p.starts_with(dir);
        }
    }
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EasyTierGeneratedConfig {
    pub config_toml: String,
    pub cli_command: String,
    pub virtual_ip: String,
    pub subnet: String,
    pub broadcast_relay_enabled: bool,
}

pub fn managed_easytier_dir() -> PathBuf {
    app_bin_dir().join("easytier")
}

pub fn find_easytier_binary(custom_path: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = custom_path {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            let pb = PathBuf::from(trimmed);
            if pb.is_file() {
                return Some(pb);
            }
            if pb.join("easytier-core.exe").is_file() {
                return Some(pb.join("easytier-core.exe"));
            }
        }
    }

    let managed = managed_easytier_dir().join("easytier-core.exe");
    if managed.is_file() {
        return Some(managed);
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("binaries").join("easytier").join("easytier-core.exe"));
            candidates.push(dir.join("easytier").join("easytier-core.exe"));
            candidates.push(dir.join("binaries").join("easytier-core.exe"));
            candidates.push(dir.join("easytier-core.exe"));
        }
    }
    candidates.push(PathBuf::from(r"E:\APP\easytier\easytier-core.exe"));
    candidates.push(PathBuf::from(r"C:\Program Files\EasyTier\easytier-core.exe"));

    for c in candidates {
        if c.is_file() {
            return Some(c);
        }
    }

    if let Ok(path_var) = std::env::var("PATH") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        let bin = if cfg!(windows) {
            "easytier-core.exe"
        } else {
            "easytier-core"
        };
        for dir in path_var.split(sep) {
            let full = PathBuf::from(dir).join(bin);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

async fn check_is_windows_admin() -> bool {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/C", "net session >nul 2>&1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.status().await.map(|s| s.success()).unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub async fn probe_easytier_version(bin: &Path) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    match cmd.output().await {
        Ok(out) => {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if s.is_empty() {
                Some("installed".into())
            } else {
                Some(s)
            }
        }
        Err(_) => None,
    }
}

pub async fn detect_easytier(custom_path: Option<&str>) -> EasyTierStatus {
    let bin = find_easytier_binary(custom_path);
    let version = if let Some(ref b) = bin {
        probe_easytier_version(b).await
    } else {
        None
    };
    let wintun_present = bin
        .as_ref()
        .and_then(|p| p.parent())
        .map(|d| d.join("wintun.dll").is_file())
        .unwrap_or(false);
    let is_admin = check_is_windows_admin().await;

    let hint = if bin.is_none() {
        format!("点击「自动准备 EasyTier {EASYTIER_VERSION}」将自动下载并校验解压 easytier-core.exe 与 wintun.dll（自动跳过 WinDivert）。")
    } else if !wintun_present {
        "已找到 easytier-core.exe，但同目录缺少 wintun.dll，建议重新执行自动准备以补齐 Wintun 驱动库。".into()
    } else if !is_admin {
        "EasyTier 与 wintun.dll 已就绪；创建虚拟网卡与开启 UDP 广播中继需以管理员身份运行 steam-relay。".into()
    } else {
        "EasyTier + wintun.dll 与管理员权限均已就绪，可直接建立 10.14.0.0/24 虚拟局域网（含 UDP 广播中继）。".into()
    };

    let managed_core = managed_easytier_dir().join("easytier-core.exe");
    let source_label = match &bin {
        Some(p) if *p == managed_core => "应用数据目录（用户更新版）".into(),
        Some(p) if is_bundled_easytier_path(p) => "安装包内置（开箱即用）".into(),
        Some(_) => "本地已有官方版".into(),
        None => "未安装（支持一键下载兜底）".into(),
    };

    EasyTierStatus {
        installed: bin.is_some(),
        binary_path: bin.map(|p| p.to_string_lossy().to_string()),
        version,
        expected_version: EASYTIER_VERSION.into(),
        wintun_present,
        is_admin,
        source_label,
        managed_target_dir: managed_easytier_dir().to_string_lossy().to_string(),
        download_url: EASYTIER_OFFICIAL_URL.into(),
        install_hint_zh: hint,
    }
}

pub fn easytier_fallback_hint() -> String {
    format!(
        "EasyTier {EASYTIER_VERSION} 手动回退步骤：\n\
         1. 下载官方压缩包：{EASYTIER_OFFICIAL_URL}\n\
         2. 核对 SHA-256：{EASYTIER_EXPECTED_SHA256}\n\
         3. 仅解压 easytier-core.exe、easytier-cli.exe、wintun.dll 到：{}\n\
         4. 请勿复制 WinDivert64.sys（坚守零抓包/不触反作弊红线）。",
        managed_easytier_dir().display()
    )
}

/// Download official EasyTier v2.6.4, verify SHA-256, and extract ONLY safe files
/// (`easytier-core.exe`, `easytier-cli.exe`, `wintun.dll` — explicitly excludes `WinDivert64.sys`!).
pub async fn prepare_easytier_binary(
    configured_mirror: &str,
    task_id: &str,
    tasks: &Arc<TaskManager>,
    cancel_flag: &Arc<AtomicBool>,
    cancel_rx: &mut watch::Receiver<bool>,
    job_guard: &Arc<Option<JobGuard>>,
) -> Result<(PathBuf, Option<String>)> {
    let target_dir = managed_easytier_dir();
    fs::create_dir_all(&target_dir)
        .with_context(|| format!("无法创建 EasyTier 目录 {}", target_dir.display()))?;

    let temp_dir =
        std::env::temp_dir().join(format!("steam-relay-easytier-dl-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir)?;
    let zip_path = temp_dir.join(EASYTIER_ASSET_NAME);

    let urls = build_candidate_urls(
        configured_mirror,
        EASYTIER_OFFICIAL_URL,
        DEFAULT_GH_MIRRORS,
    );
    download_with_fallback(
        &urls,
        &zip_path,
        Some(EASYTIER_EXPECTED_SHA256),
        task_id,
        tasks,
        cancel_flag,
        cancel_rx,
        job_guard,
    )
    .await?;

    if cancel_flag.load(Ordering::SeqCst) {
        let _ = fs::remove_dir_all(&temp_dir);
        return Err(anyhow!("CANCELLED"));
    }

    tasks
        .update(task_id, |t| {
            t.stage = "extracting".into();
            t.percent = 96.0;
            t.message = "正在安全解压 easytier-core.exe 与 wintun.dll（跳过 WinDivert）...".into();
        })
        .await;

    let extract_dir = temp_dir.join("extracted");
    extract_zip(&zip_path, &extract_dir).await?;

    // Strict allowlist: never copy WinDivert64.sys or Packet.dll
    let allowlist = ["easytier-core.exe", "easytier-cli.exe", "wintun.dll"];
    for fname in allowlist {
        if let Some(src) = find_file_recursive(&extract_dir, fname) {
            let dst = target_dir.join(fname);
            if dst.exists() {
                let _ = fs::remove_file(&dst);
            }
            fs::copy(&src, &dst)
                .with_context(|| format!("无法复制 {fname} 到 {}", dst.display()))?;
            tasks
                .push_log(task_id, format!("[EasyTier] 已安装 {fname} -> {}", dst.display()))
                .await;
        }
    }

    let _ = fs::remove_dir_all(&temp_dir);

    let core_exe = target_dir.join("easytier-core.exe");
    if !core_exe.is_file() {
        return Err(anyhow!("解压后未找到 easytier-core.exe"));
    }
    let ver = probe_easytier_version(&core_exe).await;
    Ok((core_exe, ver))
}

pub fn generate_easytier_config(
    network_name: &str,
    network_secret: &str,
    is_host: bool,
    relay_peer: Option<&str>,
    enable_broadcast: bool,
) -> EasyTierGeneratedConfig {
    generate_easytier_config_with_octet(
        network_name,
        network_secret,
        is_host,
        if is_host { 1 } else { 2 },
        relay_peer,
        enable_broadcast,
    )
}

fn generate_easytier_config_with_octet(
    network_name: &str,
    network_secret: &str,
    is_host: bool,
    client_octet: u8,
    relay_peer: Option<&str>,
    enable_broadcast: bool,
) -> EasyTierGeneratedConfig {
    let virtual_ip = if is_host {
        "10.14.0.1".to_string()
    } else {
        format!("10.14.0.{}", client_octet.clamp(2, 250))
    };
    let peer_line = relay_peer
        .filter(|s| !s.trim().is_empty())
        .map(|p| format!("[[peer]]\nuri = \"{p}\"\n"))
        .unwrap_or_default();

    let config_toml = format!(
        r#"# Generated by steam-relay (private subnet 10.14.0.0/24 only; does NOT touch default route)
ipv4 = "{virtual_ip}/24"
dhcp = false

[network_identity]
network_name = "{network_name}"
network_secret = "{network_secret}"

{peer_line}[flags]
default_protocol = "udp"
dev_name = "sr-easytier0"
enable_encryption = true
enable_ipv6 = true
latency_first = true
use_smoltcp = false
no_tun = false
enable_exit_node = false
no_default_route = true
relay_all_peer_rpc = false
"#,
    );

    let mut cli_parts = vec![
        "easytier-core.exe".to_string(),
        "--ipv4".into(),
        virtual_ip.clone(),
        "--network-name".into(),
        network_name.into(),
        "--network-secret".into(),
        network_secret.into(),
        "--dev-name".into(),
        "sr-easytier0".into(),
        "--latency-first".into(),
    ];
    if enable_broadcast {
        cli_parts.push("--enable-udp-broadcast-relay".into());
    }
    if let Some(p) = relay_peer.filter(|s| !s.trim().is_empty()) {
        cli_parts.push("--peers".into());
        cli_parts.push(p.into());
    }

    EasyTierGeneratedConfig {
        config_toml,
        cli_command: cli_parts.join(" "),
        virtual_ip,
        subnet: "10.14.0.0/24".into(),
        broadcast_relay_enabled: enable_broadcast,
    }
}

pub struct EasyTierChannelProvider {
    id: String,
    relay_peer: String,
    enable_broadcast: bool,
    job_guard: Arc<Option<JobGuard>>,
    child: Mutex<Option<Child>>,
    temp_cfg: Mutex<Option<PathBuf>>,
    last_metrics: Mutex<Option<ChannelMetrics>>,
}

impl EasyTierChannelProvider {
    pub fn new(
        relay_peer: String,
        enable_broadcast: bool,
        job_guard: Arc<Option<JobGuard>>,
    ) -> Self {
        Self {
            id: "vlan-easytier".into(),
            relay_peer,
            enable_broadcast,
            job_guard,
            child: Mutex::new(None),
            temp_cfg: Mutex::new(None),
            last_metrics: Mutex::new(None),
        }
    }
}

#[async_trait]
impl ChannelProvider for EasyTierChannelProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> ChannelKind {
        ChannelKind::VlanEasyTier {
            relay_peer: self.relay_peer.clone(),
            enable_broadcast: self.enable_broadcast,
        }
    }

    async fn probe(&self, target: &ProbeTarget) -> Result<ChannelMetrics> {
        let status = detect_easytier(target.easytier_path.as_deref()).await;
        if !status.installed {
            let m = ChannelMetrics {
                channel_id: self.id.clone(),
                label: "EasyTier 虚拟局域网 (10.14.0.x)".into(),
                kind: self.kind(),
                rtt_p50_ms: 0.0,
                rtt_p95_ms: 0.0,
                jitter_ms: 0.0,
                packet_loss_pct: 100.0,
                score: 99999.0,
                reachable: false,
                path_type: PathType::Unavailable,
                detail: format!("未检测到 easytier-core.exe，可在设置页一键下载官方 {EASYTIER_VERSION}"),
            };
            *self.last_metrics.lock().await = Some(m.clone());
            return Ok(m);
        }

        if let Some(peer_ip_str) = &target.easytier_peer_ip {
            if let Ok(ip) = peer_ip_str.parse::<IpAddr>() {
                let addr = SocketAddr::new(ip, 27999);
                if let Ok(s) = run_udp_echo_probe(addr, 20, 40, 800).await {
                    let score = compute_channel_score(
                        s.rtt_p95_ms,
                        s.jitter_ms,
                        s.packet_loss_pct,
                        2.0,
                        s.reachable,
                    );
                    let m = ChannelMetrics {
                        channel_id: self.id.clone(),
                        label: "EasyTier 虚拟局域网 (10.14.0.x)".into(),
                        kind: self.kind(),
                        rtt_p50_ms: s.rtt_p50_ms,
                        rtt_p95_ms: s.rtt_p95_ms,
                        jitter_ms: s.jitter_ms,
                        packet_loss_pct: s.packet_loss_pct,
                        score,
                        reachable: s.reachable,
                        path_type: if s.reachable {
                            PathType::DirectP2p
                        } else {
                            PathType::Unavailable
                        },
                        detail: format!(
                            "EasyTier ({}) 实测 {peer_ip_str}: {}/{} 包到达",
                            status.version.unwrap_or_default(),
                            s.received,
                            s.sent
                        ),
                    };
                    *self.last_metrics.lock().await = Some(m.clone());
                    return Ok(m);
                }
            }
        }

        let admin_note = if status.is_admin {
            "管理员权限就绪"
        } else {
            "启动虚拟网卡需管理员权限"
        };
        let m = ChannelMetrics {
            channel_id: self.id.clone(),
            label: "EasyTier 虚拟局域网 (10.14.0.x)".into(),
            kind: self.kind(),
            rtt_p50_ms: 0.0,
            rtt_p95_ms: 0.0,
            jitter_ms: 0.0,
            packet_loss_pct: 0.0,
            score: 6000.0,
            reachable: status.wintun_present,
            path_type: PathType::DirectP2p,
            detail: format!(
                "已检测到 easytier-core ({})，wintun={}，{}，支持 UDP 广播中继",
                status.version.unwrap_or_else(|| "ready".into()),
                if status.wintun_present { "OK" } else { "缺失" },
                admin_note
            ),
        };
        *self.last_metrics.lock().await = Some(m.clone());
        Ok(m)
    }

    async fn connect(&mut self, req: &ConnectRequest) -> Result<ResolvedEndpoint> {
        self.disconnect().await?;
        let bin = find_easytier_binary(req.easytier_path.as_deref()).ok_or_else(|| {
            anyhow!("未找到 easytier-core.exe，请在「中继与环境设置」点击一键自动准备 EasyTier {EASYTIER_VERSION}")
        })?;

        let net_name = req
            .easytier_network_name
            .clone()
            .unwrap_or_else(|| req.proxy_name.clone());
        let net_secret = req
            .easytier_network_secret
            .clone()
            .unwrap_or_else(|| req.secret_key.clone());
        let is_host = req.role == "host";
        let use_broadcast = self.enable_broadcast || req.enable_broadcast;

        let client_octet: u8 = if is_host {
            1
        } else {
            rand::Rng::gen_range(&mut rand::thread_rng(), 10..=240)
        };
        let generated = generate_easytier_config_with_octet(
            &net_name,
            &net_secret,
            is_host,
            client_octet,
            if self.relay_peer.is_empty() {
                None
            } else {
                Some(self.relay_peer.as_str())
            },
            use_broadcast,
        );

        let cfg_dir = std::env::temp_dir().join("steam-relay-easytier");
        fs::create_dir_all(&cfg_dir)?;
        let cfg_path = cfg_dir.join(format!("easytier-{}.toml", std::process::id()));
        fs::write(&cfg_path, &generated.config_toml)?;

        let mut cmd = Command::new(&bin);
        if let Some(bin_dir) = bin.parent() {
            // Ensure easytier-core finds adjacent wintun.dll
            cmd.current_dir(bin_dir);
        }
        cmd.arg("-c").arg(&cfg_path);
        if use_broadcast {
            cmd.arg("--enable-udp-broadcast-relay=true");
            cmd.env("ET_ENABLE_UDP_BROADCAST_RELAY", "true");
        }
        cmd.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("启动 easytier-core 失败: {}", bin.display()))?;
        attach_child_to_job(&self.job_guard, &child);
        tokio::time::sleep(Duration::from_millis(1400)).await;

        if let Some(status) = child.try_wait()? {
            let mut err_text = String::new();
            if let Some(mut se) = child.stderr.take() {
                let _ = se.read_to_string(&mut err_text).await;
            }
            let _ = fs::remove_file(&cfg_path);
            let hint = if err_text.trim().is_empty() {
                "请以管理员身份运行 steam-relay 并确保同目录存在 wintun.dll".to_string()
            } else {
                format!("stderr: {}", err_text.trim())
            };
            return Err(anyhow!(
                "easytier-core 启动失败（exit={status}）。{hint}"
            ));
        }

        *self.child.lock().await = Some(child);
        *self.temp_cfg.lock().await = Some(cfg_path);

        let bc_label = if use_broadcast {
            "（已开启 UDP 广播中继 --enable-udp-broadcast-relay）"
        } else {
            ""
        };
        let target_desc = if req.target_port == 0 {
            "P2P 虚拟局域网模式（房主虚拟 IP 10.14.0.1，直连候选自动发现）".to_string()
        } else {
            format!("房主目标 10.14.0.1:{}", req.target_port)
        };
        Ok(ResolvedEndpoint {
            channel_id: self.id.clone(),
            local_or_remote_host: "10.14.0.1".into(),
            port: req.target_port,
            extra_ports: req.extra_ports.clone(),
            detail: format!(
                "EasyTier 已启动{bc_label}，本机虚拟 IP {}，{}（仅 10.14.0.0/24 私有路由）",
                generated.virtual_ip, target_desc
            ),
        })
    }

    async fn live_metrics(&self) -> Result<ChannelMetrics> {
        if let Some(m) = self.last_metrics.lock().await.clone() {
            return Ok(m);
        }
        Ok(ChannelMetrics {
            channel_id: self.id.clone(),
            label: "EasyTier 虚拟局域网 (10.14.0.x)".into(),
            kind: self.kind(),
            rtt_p50_ms: 0.0,
            rtt_p95_ms: 0.0,
            jitter_ms: 0.0,
            packet_loss_pct: 0.0,
            score: 99999.0,
            reachable: false,
            path_type: PathType::Unavailable,
            detail: "尚未执行 EasyTier 检测".into(),
        })
    }

    async fn disconnect(&mut self) -> Result<()> {
        if let Some(mut child) = self.child.lock().await.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        if let Some(cfg) = self.temp_cfg.lock().await.take() {
            let _ = fs::remove_file(cfg);
        }
        Ok(())
    }
}
