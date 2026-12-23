//! frp (`frpc` 0.69.1) ChannelProvider + Automated Official Binary Provisioning:
//! - Auto-download official `frp_0.69.1_windows_amd64.zip` from configurable mirror/GitHub
//! - Strict SHA-256 verification (`829ac915f8655d4d4e021b8db61b46c3445205ed80d32b04cda7fa89d87c46e0`)
//! - Extracts `frpc.exe` to `%APPDATA%\steam-relay\bin\frpc.exe`
//! - Never auto-picks third-party modified launchers (e.g. SakuraFrpLauncher)
//! - Supports single-port and multi-port SUDP (e.g. DST Master 10999 + Caves 11000)
//! - All `frpc` child processes are attached to Windows Job Objects (zero zombies on exit).

use super::{
    ChannelKind, ChannelMetrics, ChannelProvider, ConnectRequest, FrpMode, FrpTransport, PathType,
    ProbeTarget, RelayNodeConfig, ResolvedEndpoint,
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
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket as StdUdpSocket};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::{watch, Mutex};

pub const FRP_VERSION: &str = "0.69.1";
pub const FRP_ASSET_NAME: &str = "frp_0.69.1_windows_amd64.zip";
pub const FRP_OFFICIAL_URL: &str =
    "https://github.com/fatedier/frp/releases/download/v0.69.1/frp_0.69.1_windows_amd64.zip";
pub const FRP_EXPECTED_SHA256: &str =
    "829ac915f8655d4d4e021b8db61b46c3445205ed80d32b04cda7fa89d87c46e0";
const DEFAULT_GH_MIRRORS: &[&str] = &["https://gh-proxy.com", "https://ghfast.top"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrpcStatus {
    pub installed: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub expected_version: String,
    pub expected_sha256: String,
    pub version_matches: bool,
    pub source_label: String,
    pub managed_target_path: String,
    pub warning: Option<String>,
}

fn is_unofficial_launcher_path(p: &Path) -> bool {
    let lower = p.to_string_lossy().to_ascii_lowercase();
    lower.contains("sakurafrp") || lower.contains("openfrp") || lower.contains("natfrp")
}

pub fn managed_frpc_path() -> PathBuf {
    app_bin_dir().join("frpc.exe")
}

fn is_bundled_resource_path(p: &Path) -> bool {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return p.starts_with(dir);
        }
    }
    false
}

/// Locate official `frpc.exe` (or `frpc` on Unix).
/// Priority: custom path -> `%APPDATA%\steam-relay\bin\frpc.exe` (user updated)
/// -> bundled sidecar resource (`<exe_dir>\binaries\frpc.exe`) -> known official dirs -> PATH.
pub fn find_frpc_binary(custom_path: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = custom_path {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            let pb = PathBuf::from(trimmed);
            if pb.is_file() && !is_unofficial_launcher_path(&pb) {
                return Some(pb);
            }
        }
    }

    let managed = managed_frpc_path();
    if managed.is_file() {
        return Some(managed);
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("frpc.exe"));
            candidates.push(dir.join("binaries").join("frpc-x86_64-pc-windows-msvc.exe"));
            candidates.push(dir.join("binaries").join("frpc.exe"));
        }
    }

    candidates.push(PathBuf::from(r"E:\APP\frp\frp_0.69.1_windows_amd64\frpc.exe"));
    candidates.push(PathBuf::from(r"C:\Program Files\frp\frpc.exe"));
    candidates.push(PathBuf::from("frpc.exe"));

    for c in candidates {
        if c.is_file() && !is_unofficial_launcher_path(&c) {
            return Some(c);
        }
    }

    if let Ok(path_var) = std::env::var("PATH") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        let bin_name = if cfg!(windows) { "frpc.exe" } else { "frpc" };
        for dir in path_var.split(sep) {
            let full = PathBuf::from(dir).join(bin_name);
            if full.is_file() && !is_unofficial_launcher_path(&full) {
                return Some(full);
            }
        }
    }

    None
}

/// Run `frpc.exe --version` asynchronously to read the real installed version.
pub async fn probe_frpc_version(bin: &Path) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().await.ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !stdout.is_empty() {
        return Some(stdout);
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !stderr.is_empty() {
        return Some(stderr);
    }
    None
}

/// Inspect current frpc installation status, path, and live version.
pub async fn inspect_frpc_status(custom_path: Option<&str>) -> FrpcStatus {
    let managed = managed_frpc_path();
    let mut warning = None;
    if let Some(p) = custom_path {
        let pb = PathBuf::from(p.trim());
        if !p.trim().is_empty() && is_unofficial_launcher_path(&pb) {
            warning = Some(
                "检测到配置路径指向非官方第三方启动器（如 SakuraFrp），已忽略。请点击「自动准备官方 frpc 0.69.1」。".into(),
            );
        }
    }

    let found = find_frpc_binary(custom_path);
    let version = if let Some(ref b) = found {
        probe_frpc_version(b).await
    } else {
        None
    };

    let version_matches = version
        .as_deref()
        .map(|v| v.contains(FRP_VERSION))
        .unwrap_or(false);

    let source_label = match &found {
        Some(p) if *p == managed => "应用数据目录（用户更新版）".into(),
        Some(p) if is_bundled_resource_path(p) => "安装包内置（开箱即用）".into(),
        Some(_) => "本地已有官方版".into(),
        None => "未安装（支持一键下载并 SHA-256 校验）".into(),
    };

    if found.is_some() && !version_matches && warning.is_none() {
        warning = Some(format!(
            "当前 frpc 版本 ({}) 与推荐版本 {FRP_VERSION} 不一致，如 SUDP 建连异常建议自动准备官方 {FRP_VERSION}。",
            version.as_deref().unwrap_or("未知")
        ));
    }

    FrpcStatus {
        installed: found.is_some(),
        binary_path: found.map(|p| p.to_string_lossy().to_string()),
        version,
        expected_version: FRP_VERSION.into(),
        expected_sha256: FRP_EXPECTED_SHA256.into(),
        version_matches,
        source_label,
        managed_target_path: managed.to_string_lossy().to_string(),
        warning,
    }
}

pub fn frpc_fallback_hint() -> String {
    format!(
        "官方 frpc {FRP_VERSION} 手动回退步骤：\n\
         1. 从官方地址或可信镜像下载 {FRP_ASSET_NAME}：\n   {FRP_OFFICIAL_URL}\n\
         2. 核对压缩包 SHA-256 应为：{FRP_EXPECTED_SHA256}\n\
         3. 解压其中的 frpc.exe 到：{}\n\
         4. 切勿使用 SakuraFrpLauncher 等非官方魔改版 frpc.exe。",
        managed_frpc_path().display()
    )
}

/// Download official `frp_0.69.1_windows_amd64.zip`, verify SHA-256, extract `frpc.exe` to `%APPDATA%\steam-relay\bin\frpc.exe`.
pub async fn prepare_frpc_binary(
    configured_mirror: &str,
    task_id: &str,
    tasks: &Arc<TaskManager>,
    cancel_flag: &Arc<AtomicBool>,
    cancel_rx: &mut watch::Receiver<bool>,
    job_guard: &Arc<Option<JobGuard>>,
) -> Result<(PathBuf, Option<String>)> {
    let bin_dir = app_bin_dir();
    fs::create_dir_all(&bin_dir)
        .with_context(|| format!("无法创建目录 {}", bin_dir.display()))?;

    let temp_dir = std::env::temp_dir().join(format!("steam-relay-frp-dl-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir)?;
    let zip_path = temp_dir.join(FRP_ASSET_NAME);

    let urls = build_candidate_urls(configured_mirror, FRP_OFFICIAL_URL, DEFAULT_GH_MIRRORS);
    download_with_fallback(
        &urls,
        &zip_path,
        Some(FRP_EXPECTED_SHA256),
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
            t.message = "正在解压 frpc.exe 到应用数据目录...".into();
        })
        .await;

    let extract_dir = temp_dir.join("extracted");
    extract_zip(&zip_path, &extract_dir).await?;

    let extracted_frpc = find_file_recursive(&extract_dir, "frpc.exe")
        .ok_or_else(|| anyhow!("压缩包中未找到 frpc.exe"))?;

    let target = managed_frpc_path();
    if target.exists() {
        let _ = fs::remove_file(&target);
    }
    fs::copy(&extracted_frpc, &target).with_context(|| {
        format!(
            "无法复制 frpc.exe 到 {}（如正在运行旧 frpc，请先停止会话）",
            target.display()
        )
    })?;

    let _ = fs::remove_dir_all(&temp_dir);

    let ver = probe_frpc_version(&target).await;
    tasks
        .push_log(
            task_id,
            format!(
                "[frpc] 已就绪：{}（版本：{}）",
                target.display(),
                ver.as_deref().unwrap_or("unknown")
            ),
        )
        .await;

    Ok((target, ver))
}

fn pick_ephemeral_udp_port() -> Result<u16> {
    let sock = StdUdpSocket::bind("127.0.0.1:0")?;
    Ok(sock.local_addr()?.port())
}

fn transport_str(t: &FrpTransport) -> &'static str {
    match t {
        FrpTransport::Tcp => "tcp",
        FrpTransport::Quic => "quic",
        FrpTransport::Kcp => "kcp",
    }
}

fn build_frpc_host_sudp_toml(
    node: &RelayNodeConfig,
    proxy_name: &str,
    secret_key: &str,
    local_port: u16,
    extra_ports: &[(String, u16)],
) -> String {
    let safe_name = if proxy_name.starts_with("sr-") {
        proxy_name.to_string()
    } else {
        format!("sr-{proxy_name}")
    };
    let mut cfg = format!(
        r#"serverAddr = "{server_addr}"
serverPort = {server_port}
auth.method = "token"
auth.token = "{token}"
transport.protocol = "{transport}"

[[proxies]]
name = "{proxy_name}"
type = "sudp"
secretKey = "{secret_key}"
localIP = "127.0.0.1"
localPort = {local_port}
"#,
        server_addr = node.server_addr,
        server_port = node.server_port,
        token = node.auth_token,
        transport = transport_str(&node.transport),
        proxy_name = safe_name,
        secret_key = secret_key,
        local_port = local_port
    );

    for (label, port) in extra_ports {
        let safe_label: String = label
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let sub_name = format!("{safe_name}-{safe_label}");
        cfg.push_str(&format!(
            r#"
[[proxies]]
name = "{sub_name}"
type = "sudp"
secretKey = "{secret_key}"
localIP = "127.0.0.1"
localPort = {port}
"#
        ));
    }
    cfg
}

fn build_frpc_visitor_sudp_toml(
    node: &RelayNodeConfig,
    visitor_name: &str,
    server_proxy_name: &str,
    secret_key: &str,
    bind_port: u16,
    extra_ports: &[(String, u16)],
) -> String {
    let mut cfg = format!(
        r#"serverAddr = "{server_addr}"
serverPort = {server_port}
auth.method = "token"
auth.token = "{token}"
transport.protocol = "{transport}"

[[visitors]]
name = "{visitor_name}"
type = "sudp"
serverName = "{server_proxy_name}"
secretKey = "{secret_key}"
bindAddr = "127.0.0.1"
bindPort = {bind_port}
"#,
        server_addr = node.server_addr,
        server_port = node.server_port,
        token = node.auth_token,
        transport = transport_str(&node.transport),
        visitor_name = visitor_name,
        server_proxy_name = server_proxy_name,
        secret_key = secret_key,
        bind_port = bind_port
    );

    for (label, port) in extra_ports {
        let safe_label: String = label
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let sub_server = format!("{server_proxy_name}-{safe_label}");
        let sub_visitor = format!("{visitor_name}-{safe_label}");
        cfg.push_str(&format!(
            r#"
[[visitors]]
name = "{sub_visitor}"
type = "sudp"
serverName = "{sub_server}"
secretKey = "{secret_key}"
bindAddr = "127.0.0.1"
bindPort = {port}
"#
        ));
    }
    cfg
}

pub struct FrpChannelProvider {
    id: String,
    label: String,
    node: RelayNodeConfig,
    job_guard: Arc<Option<JobGuard>>,
    child: Mutex<Option<Child>>,
    temp_cfg: Mutex<Option<PathBuf>>,
    last_metrics: Mutex<Option<ChannelMetrics>>,
}

impl FrpChannelProvider {
    pub fn new(node: RelayNodeConfig, job_guard: Arc<Option<JobGuard>>) -> Self {
        let id = format!("frp-{}", node.id);
        let label = format!("frp SUDP ({})", node.name);
        Self {
            id,
            label,
            node,
            job_guard,
            child: Mutex::new(None),
            temp_cfg: Mutex::new(None),
            last_metrics: Mutex::new(None),
        }
    }

    async fn spawn_frpc(
        &self,
        frpc_bin: &PathBuf,
        toml_content: &str,
        tag: &str,
    ) -> Result<(Child, PathBuf)> {
        let cfg_dir = std::env::temp_dir().join("steam-relay-frp");
        fs::create_dir_all(&cfg_dir)?;
        let cfg_path = cfg_dir.join(format!("{tag}-{}.toml", std::process::id()));
        fs::write(&cfg_path, toml_content).with_context(|| {
            format!(
                "failed to write temporary frpc config {}",
                cfg_path.display()
            )
        })?;

        let mut cmd = Command::new(frpc_bin);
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

        let child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn frpc at {}", frpc_bin.display()))?;
        attach_child_to_job(&self.job_guard, &child);
        Ok((child, cfg_path))
    }
}

#[async_trait]
impl ChannelProvider for FrpChannelProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> ChannelKind {
        ChannelKind::Frp {
            server_id: self.node.id.clone(),
            mode: FrpMode::Sudp,
            transport: self.node.transport.clone(),
        }
    }

    async fn probe(&self, target: &ProbeTarget) -> Result<ChannelMetrics> {
        let node = &target.relay_node;
        let frpc_bin = match find_frpc_binary(target.frpc_path.as_deref()) {
            Some(b) => b,
            None => {
                return Ok(ChannelMetrics {
                    channel_id: self.id.clone(),
                    label: self.label.clone(),
                    kind: self.kind(),
                    rtt_p50_ms: 0.0,
                    rtt_p95_ms: 0.0,
                    jitter_ms: 0.0,
                    packet_loss_pct: 100.0,
                    score: 99999.0,
                    reachable: false,
                    path_type: PathType::Unavailable,
                    detail: "未检测到官方 frpc.exe，请在「中继与环境设置」点击一键自动准备 frpc 0.69.1".into(),
                });
            }
        };

        if node.auth_token.trim().is_empty() {
            return Ok(ChannelMetrics {
                channel_id: self.id.clone(),
                label: self.label.clone(),
                kind: self.kind(),
                rtt_p50_ms: 0.0,
                rtt_p95_ms: 0.0,
                jitter_ms: 0.0,
                packet_loss_pct: 100.0,
                score: 99999.0,
                reachable: false,
                path_type: PathType::Unavailable,
                detail: "尚未填写中转节点 auth.token，请在「中继设置」中配置后测速".into(),
            });
        }

        let local_port = pick_ephemeral_udp_port()?;
        let cfg = build_frpc_visitor_sudp_toml(
            node,
            "sr-probe-visitor",
            &node.probe_proxy_name,
            &node.probe_secret_key,
            local_port,
            &[],
        );

        let (mut child, cfg_path) = self.spawn_frpc(&frpc_bin, &cfg, "probe").await?;
        tokio::time::sleep(Duration::from_millis(1800)).await;

        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), local_port);
        let summary = run_udp_echo_probe(addr, 25, 40, 800).await;

        let _ = child.kill().await;
        let _ = fs::remove_file(&cfg_path);

        let metrics = match summary {
            Ok(s) => {
                let score = compute_channel_score(
                    s.rtt_p95_ms,
                    s.jitter_ms,
                    s.packet_loss_pct,
                    8.0,
                    s.reachable,
                );
                ChannelMetrics {
                    channel_id: self.id.clone(),
                    label: self.label.clone(),
                    kind: self.kind(),
                    rtt_p50_ms: s.rtt_p50_ms,
                    rtt_p95_ms: s.rtt_p95_ms,
                    jitter_ms: s.jitter_ms,
                    packet_loss_pct: s.packet_loss_pct,
                    score,
                    reachable: s.reachable,
                    path_type: if s.reachable {
                        PathType::SelfHostedRelay
                    } else {
                        PathType::Unavailable
                    },
                    detail: if s.reachable {
                        format!(
                            "经 {}:{} SUDP ({}) 实测 {}/{} 包到达",
                            node.server_addr,
                            node.server_port,
                            node.probe_proxy_name,
                            s.received,
                            s.sent
                        )
                    } else {
                        format!(
                            "无法经 {}:{} 连到探针 {}（请检查 token 与网络）",
                            node.server_addr, node.server_port, node.probe_proxy_name
                        )
                    },
                }
            }
            Err(e) => ChannelMetrics {
                channel_id: self.id.clone(),
                label: self.label.clone(),
                kind: self.kind(),
                rtt_p50_ms: 0.0,
                rtt_p95_ms: 0.0,
                jitter_ms: 0.0,
                packet_loss_pct: 100.0,
                score: 99999.0,
                reachable: false,
                path_type: PathType::Unavailable,
                detail: format!("UDP 测速失败: {e}"),
            },
        };

        *self.last_metrics.lock().await = Some(metrics.clone());
        Ok(metrics)
    }

    async fn connect(&mut self, req: &ConnectRequest) -> Result<ResolvedEndpoint> {
        self.disconnect().await?;

        let frpc_bin = find_frpc_binary(req.frpc_path.as_deref()).ok_or_else(|| {
            anyhow!("未找到官方 frpc.exe，请在「中继与环境设置」点击「自动准备官方 frpc 0.69.1」")
        })?;

        if req.relay_node.auth_token.trim().is_empty() {
            return Err(anyhow!("未配置中继服务器 auth.token，无法启动 frp 通道"));
        }

        let proxy_name = if req.proxy_name.starts_with("sr-") {
            req.proxy_name.clone()
        } else {
            format!("sr-{}", req.proxy_name)
        };

        let extra_note = if req.extra_ports.is_empty() {
            String::new()
        } else {
            let parts: Vec<String> = req
                .extra_ports
                .iter()
                .map(|(n, p)| format!("{n}:{p}"))
                .collect();
            format!(" + 附加端口 [{}]", parts.join(", "))
        };

        let (toml_cfg, endpoint_port, detail) = if req.role == "host" {
            let cfg = build_frpc_host_sudp_toml(
                &req.relay_node,
                &proxy_name,
                &req.secret_key,
                req.target_port,
                &req.extra_ports,
            );
            (
                cfg,
                req.target_port,
                format!(
                    "房主 SUDP 代理 `{proxy_name}` 已发布至 {}:{} -> 127.0.0.1:{}{extra_note}",
                    req.relay_node.server_addr, req.relay_node.server_port, req.target_port
                ),
            )
        } else {
            let bind_port = if req.local_bind_port > 0 {
                req.local_bind_port
            } else {
                req.target_port
            };
            let cfg = build_frpc_visitor_sudp_toml(
                &req.relay_node,
                &format!("{proxy_name}-visitor"),
                &proxy_name,
                &req.secret_key,
                bind_port,
                &req.extra_ports,
            );
            (
                cfg,
                bind_port,
                format!(
                    "已建立 SUDP 隧道 127.0.0.1:{bind_port} -> `{proxy_name}` ({}:{}){extra_note}",
                    req.relay_node.server_addr, req.relay_node.server_port
                ),
            )
        };

        let (mut child, cfg_path) = self.spawn_frpc(&frpc_bin, &toml_cfg, &req.role).await?;
        tokio::time::sleep(Duration::from_millis(1200)).await;

        if let Some(status) = child.try_wait()? {
            let _ = fs::remove_file(&cfg_path);
            return Err(anyhow!(
                "frpc 启动后立即退出（exit={status}），请检查 auth.token 与服务器连通性"
            ));
        }

        *self.child.lock().await = Some(child);
        *self.temp_cfg.lock().await = Some(cfg_path);

        Ok(ResolvedEndpoint {
            channel_id: self.id.clone(),
            local_or_remote_host: "127.0.0.1".into(),
            port: endpoint_port,
            extra_ports: req.extra_ports.clone(),
            detail,
        })
    }

    async fn live_metrics(&self) -> Result<ChannelMetrics> {
        if let Some(m) = self.last_metrics.lock().await.clone() {
            return Ok(m);
        }
        Ok(ChannelMetrics {
            channel_id: self.id.clone(),
            label: self.label.clone(),
            kind: self.kind(),
            rtt_p50_ms: 0.0,
            rtt_p95_ms: 0.0,
            jitter_ms: 0.0,
            packet_loss_pct: 0.0,
            score: 0.0,
            reachable: false,
            path_type: PathType::SelfHostedRelay,
            detail: "尚未执行测速".into(),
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
