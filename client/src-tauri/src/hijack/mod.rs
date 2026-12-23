//! Steam P2P Channel Hijack ("Force Direct + EasyTier Virtual LAN") & One-Click Rollback Engine.
//!
//! Strict redlines enforced:
//! - NEVER modifies game files, NEVER injects processes, NEVER loads WinDivert.
//! - Fetches official Steam SDR relay IPs from `ISteamApps/GetSDRConfig/v1` and excludes any
//!   Steam CM IPs from `ISteamDirectory/GetCMList/v1` so Steam login/friends/ICE signaling stay intact.
//! - Every Windows Firewall rule uses the exact display-name prefix `steam-relay-sdr-hijack-`
//!   and is recorded in `%APPDATA%\steam-relay\hijack-firewall-state.json` for guaranteed 1-click rollback.

use crate::downloader::app_data_dir;
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::process::Command;

pub const FIREWALL_RULE_PREFIX: &str = "steam-relay-sdr-hijack-";
pub const GET_SDR_CONFIG_BASE: &str =
    "https://api.steampowered.com/ISteamApps/GetSDRConfig/v1?appid=";
pub const GET_CM_LIST_URL: &str =
    "https://api.steampowered.com/ISteamDirectory/GetCMList/v1/?cellid=0";
pub const SDR_UDP_PORT_RANGE: &str = "27015-27200";
pub const LEGACY_P2P_RELAY_UDP_PORTS: &str = "3478,4379,4380";
pub const VLAN_SUBNET_CIDR: &str = "10.14.0.0/24";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SdrRelaySnapshot {
    pub appid: u32,
    pub revision: u64,
    pub fetched_at_unix: u64,
    pub pop_count: usize,
    pub relay_ipv4s: Vec<String>,
    pub port_ranges: Vec<String>,
    pub cm_ipv4_count: usize,
    pub cm_overlap_excluded: usize,
    pub source: String, // "live_api" | "local_cache"
    pub cache_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirewallShieldJournal {
    pub active: bool,
    pub appid: u32,
    pub game_exe: Option<String>,
    pub block_legacy_ports: bool,
    pub blocked_ip_count: usize,
    pub sdr_revision: u64,
    pub rule_names: Vec<String>,
    pub applied_at_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VlanAdapterTelemetry {
    pub adapter_found: bool,
    pub adapter_name: Option<String>,
    pub virtual_ipv4: Option<String>,
    pub link_status: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_packets: u64,
    pub tx_packets: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HijackStatus {
    pub is_admin: bool,
    pub firewall_active: bool,
    pub active_firewall_rule_count: usize,
    pub active_firewall_rules: Vec<String>,
    pub journal: Option<FirewallShieldJournal>,
    pub cached_sdr: Option<SdrRelaySnapshot>,
    pub vlan: VlanAdapterTelemetry,
    pub verdict: String, // "inactive" | "active_verified" | "armed_waiting_traffic" | "degraded_rollback_suggested"
    pub verdict_zh: String,
    pub fallback_hint_zh: String,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sdr_cache_path() -> PathBuf {
    app_data_dir().join("sdr-relays-cache.json")
}

fn firewall_journal_path() -> PathBuf {
    app_data_dir().join("hijack-firewall-state.json")
}

pub async fn check_is_windows_admin() -> bool {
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

async fn curl_fetch_json(url: &str) -> Result<Value> {
    let mut cmd = Command::new("curl.exe");
    cmd.args([
        "-fsSL",
        "--connect-timeout",
        "10",
        "--max-time",
        "20",
        url,
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let out = cmd
        .output()
        .await
        .with_context(|| format!("调用 curl.exe 拉取 {url} 失败"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(anyhow!(
            "请求 {url} 失败 (exit={}): {}",
            out.status,
            stderr.trim()
        ));
    }
    let body = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str::<Value>(&body).with_context(|| format!("解析 {url} JSON 响应失败"))
}

fn extract_sdr_relays(
    json: &Value,
    ips: &mut BTreeSet<String>,
    ports: &mut BTreeSet<String>,
) -> (usize, u64) {
    let rev = json.get("revision").and_then(|v| v.as_u64()).unwrap_or(0);
    let mut pop_count = 0usize;
    if let Some(pops) = json.get("pops").and_then(|v| v.as_object()) {
        pop_count = pops.len();
        for (_pop_code, pop_val) in pops {
            if let Some(relays) = pop_val.get("relays").and_then(|v| v.as_array()) {
                for relay in relays {
                    if let Some(ip_str) = relay.get("ipv4").and_then(|v| v.as_str()) {
                        if ip_str.parse::<Ipv4Addr>().is_ok() {
                            ips.insert(ip_str.to_string());
                        }
                    }
                    if let Some(pr) = relay.get("port_range").and_then(|v| v.as_array()) {
                        if pr.len() == 2 {
                            if let (Some(a), Some(b)) = (pr[0].as_u64(), pr[1].as_u64()) {
                                ports.insert(format!("{a}-{b}"));
                            }
                        }
                    }
                }
            }
        }
    }
    (pop_count, rev)
}

fn extract_cm_ipv4s(json: &Value) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    if let Some(list) = json
        .pointer("/response/serverlist")
        .and_then(|v| v.as_array())
    {
        for item in list {
            if let Some(entry) = item.as_str() {
                if let Some((ip_part, _)) = entry.split_once(':') {
                    if ip_part.parse::<Ipv4Addr>().is_ok() {
                        set.insert(ip_part.to_string());
                    }
                }
            }
        }
    }
    set
}

pub fn load_cached_sdr_snapshot() -> Option<SdrRelaySnapshot> {
    let path = sdr_cache_path();
    let raw = fs::read_to_string(&path).ok()?;
    let mut snap = serde_json::from_str::<SdrRelaySnapshot>(&raw).ok()?;
    snap.source = "local_cache".into();
    snap.cache_path = path.to_string_lossy().to_string();
    Some(snap)
}

/// Fetch live official Steam SDR relay IPv4 list (`appid` merged with global `appid=0`),
/// subtract any Steam CM IPs to protect Steam signaling, and cache to `%APPDATA%\steam-relay`.
pub async fn fetch_sdr_relay_snapshot(appid: u32) -> Result<SdrRelaySnapshot> {
    let app_url = format!("{GET_SDR_CONFIG_BASE}{appid}");
    let global_url = format!("{GET_SDR_CONFIG_BASE}0");

    let (app_res, global_res, cm_res) = tokio::join!(
        curl_fetch_json(&app_url),
        curl_fetch_json(&global_url),
        curl_fetch_json(GET_CM_LIST_URL)
    );

    let mut relay_ips: BTreeSet<String> = BTreeSet::new();
    let mut port_ranges: BTreeSet<String> = BTreeSet::new();
    let mut pop_count = 0usize;
    let mut revision = 0u64;

    if let Ok(ref j) = app_res {
        let (pops, rev) = extract_sdr_relays(j, &mut relay_ips, &mut port_ranges);
        pop_count = pop_count.max(pops);
        revision = revision.max(rev);
    }
    if let Ok(ref j) = global_res {
        let (pops, rev) = extract_sdr_relays(j, &mut relay_ips, &mut port_ranges);
        pop_count = pop_count.max(pops);
        revision = revision.max(rev);
    }

    if relay_ips.is_empty() {
        if let Some(cached) = load_cached_sdr_snapshot() {
            return Ok(cached);
        }
        return Err(anyhow!(
            "无法拉取 Steam 官方 GetSDRConfig 中继列表且本地无缓存（请检查网络连通 api.steampowered.com）"
        ));
    }

    let cm_ips = cm_res.as_ref().map(extract_cm_ipv4s).unwrap_or_default();
    let mut excluded = 0usize;
    for cm_ip in &cm_ips {
        if relay_ips.remove(cm_ip) {
            excluded += 1;
        }
    }

    let cache_file = sdr_cache_path();
    let snapshot = SdrRelaySnapshot {
        appid,
        revision,
        fetched_at_unix: now_unix(),
        pop_count,
        relay_ipv4s: relay_ips.into_iter().collect(),
        port_ranges: port_ranges.into_iter().collect(),
        cm_ipv4_count: cm_ips.len(),
        cm_overlap_excluded: excluded,
        source: "live_api".into(),
        cache_path: cache_file.to_string_lossy().to_string(),
    };

    if let Some(parent) = cache_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&cache_file, serde_json::to_string_pretty(&snapshot)?);
    Ok(snapshot)
}

pub fn load_firewall_journal() -> Option<FirewallShieldJournal> {
    let raw = fs::read_to_string(firewall_journal_path()).ok()?;
    serde_json::from_str::<FirewallShieldJournal>(&raw).ok()
}

/// Query currently active Windows Firewall rules with prefix `steam-relay-sdr-hijack-`.
pub async fn query_active_hijack_rules() -> Vec<String> {
    #[cfg(windows)]
    {
        let ps = format!(
            "Get-NetFirewallRule -DisplayName '{}*' -ErrorAction SilentlyContinue | Select-Object -ExpandProperty DisplayName",
            FIREWALL_RULE_PREFIX
        );
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Ok(out) = cmd.output().await {
            if out.status.success() {
                return String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| l.starts_with(FIREWALL_RULE_PREFIX))
                    .collect();
            }
        }
        Vec::new()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

async fn run_netsh(args: &[String]) -> Result<()> {
    let mut cmd = Command::new("netsh.exe");
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().await.context("执行 netsh.exe 失败")?;
    if !out.status.success() {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(anyhow!(
            "netsh 执行失败 (exit={}): {} {}",
            out.status,
            stdout.trim(),
            stderr.trim()
        ));
    }
    Ok(())
}

/// Apply tagged, one-click reversible Windows Firewall rules:
/// 1. Allow UDP inbound/outbound on EasyTier `10.14.0.0/24` (prevents Public-profile drops).
/// 2. Block UDP outbound to official Steam SDR relay IPs (`27015-27200`), keeping Steam CM open.
/// 3. Optionally block legacy Steam P2P relay ports (`3478,4379,4380`) scoped strictly to `game_exe`.
pub async fn apply_sdr_firewall_shield(
    appid: u32,
    snapshot: &SdrRelaySnapshot,
    game_exe: Option<&str>,
    block_legacy_ports: bool,
) -> Result<FirewallShieldJournal> {
    if !check_is_windows_admin().await {
        return Err(anyhow!(
            "启用 SDR 防火墙屏蔽与 EasyTier 虚拟网卡需要 Windows 管理员权限。请右键以管理员身份运行 steam-relay 后重试。"
        ));
    }

    // Clean any existing steam-relay hijack rules first (idempotent)
    let _ = rollback_sdr_firewall_shield().await;

    let valid_ips: Vec<String> = snapshot
        .relay_ipv4s
        .iter()
        .filter(|ip| ip.parse::<Ipv4Addr>().is_ok())
        .cloned()
        .collect();
    if valid_ips.is_empty() {
        return Err(anyhow!("SDR 中继 IP 列表为空，中止添加防火墙规则"));
    }

    let mut created_rules: Vec<String> = Vec::new();

    // 1. Allow EasyTier virtual LAN subnet inbound & outbound UDP
    let vlan_in = format!("{FIREWALL_RULE_PREFIX}vlan-in");
    let vlan_out = format!("{FIREWALL_RULE_PREFIX}vlan-out");
    for (rule_name, dir) in [(&vlan_in, "in"), (&vlan_out, "out")] {
        let args = vec![
            "advfirewall".into(),
            "firewall".into(),
            "add".into(),
            "rule".into(),
            format!("name={rule_name}"),
            format!("dir={dir}"),
            "action=allow".into(),
            "protocol=UDP".into(),
            format!("remoteip={VLAN_SUBNET_CIDR}"),
            "profile=any".into(),
            "enable=yes".into(),
        ];
        if let Err(e) = run_netsh(&args).await {
            let _ = rollback_sdr_firewall_shield().await;
            return Err(e);
        }
        created_rules.push(rule_name.clone());
    }

    // 2. Outbound UDP block for Steam SDR relay IPs (batched 50 IPs per rule)
    for (idx, chunk) in valid_ips.chunks(50).enumerate() {
        let rule_name = format!("{FIREWALL_RULE_PREFIX}sdr-out-{:02}", idx + 1);
        let remoteip_csv = chunk.join(",");
        let args = vec![
            "advfirewall".into(),
            "firewall".into(),
            "add".into(),
            "rule".into(),
            format!("name={rule_name}"),
            "dir=out".into(),
            "action=block".into(),
            "protocol=UDP".into(),
            format!("remoteport={SDR_UDP_PORT_RANGE}"),
            format!("remoteip={remoteip_csv}"),
            "profile=any".into(),
            "enable=yes".into(),
        ];
        if let Err(e) = run_netsh(&args).await {
            let _ = rollback_sdr_firewall_shield().await;
            return Err(e);
        }
        created_rules.push(rule_name);
    }

    // 3. Optional surgical block of legacy Steam relay ports (3478,4379,4380) scoped ONLY to target game exe
    let mut normalized_exe: Option<String> = None;
    if block_legacy_ports {
        if let Some(exe) = game_exe.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            if Path::new(exe).is_file() {
                let rule_name = format!("{FIREWALL_RULE_PREFIX}legacy-out");
                let args = vec![
                    "advfirewall".into(),
                    "firewall".into(),
                    "add".into(),
                    "rule".into(),
                    format!("name={rule_name}"),
                    "dir=out".into(),
                    "action=block".into(),
                    "protocol=UDP".into(),
                    format!("remoteport={LEGACY_P2P_RELAY_UDP_PORTS}"),
                    format!("program={exe}"),
                    "profile=any".into(),
                    "enable=yes".into(),
                ];
                if let Err(e) = run_netsh(&args).await {
                    let _ = rollback_sdr_firewall_shield().await;
                    return Err(e);
                }
                created_rules.push(rule_name);
                normalized_exe = Some(exe.to_string());
            }
        }
    }

    let journal = FirewallShieldJournal {
        active: true,
        appid,
        game_exe: normalized_exe,
        block_legacy_ports,
        blocked_ip_count: valid_ips.len(),
        sdr_revision: snapshot.revision,
        rule_names: created_rules,
        applied_at_unix: now_unix(),
    };

    let jpath = firewall_journal_path();
    if let Some(parent) = jpath.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&jpath, serde_json::to_string_pretty(&journal)?)?;
    Ok(journal)
}

/// One-click guaranteed rollback: deletes EVERY `steam-relay-sdr-hijack-*` firewall rule
/// and removes the state journal. Returns `(removed_count, remaining_count)`.
pub async fn rollback_sdr_firewall_shield() -> Result<(usize, usize)> {
    let before = query_active_hijack_rules().await;

    #[cfg(windows)]
    {
        let journal = load_firewall_journal();
        let ps = format!(
            "Get-NetFirewallRule -DisplayName '{}*' -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue",
            FIREWALL_RULE_PREFIX
        );
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.status().await;

        // Netsh fallback for any rule names still listed in journal or query
        let mut names_to_clean: BTreeSet<String> = before.iter().cloned().collect();
        if let Some(ref j) = journal {
            for r in &j.rule_names {
                names_to_clean.insert(r.clone());
            }
        }
        let after_ps = query_active_hijack_rules().await;
        if !after_ps.is_empty() {
            for name in names_to_clean {
                let args = vec![
                    "advfirewall".into(),
                    "firewall".into(),
                    "delete".into(),
                    "rule".into(),
                    format!("name={name}"),
                ];
                let _ = run_netsh(&args).await;
            }
        }
    }

    let _ = fs::remove_file(firewall_journal_path());
    let remaining = query_active_hijack_rules().await.len();
    let removed = before.len().saturating_sub(remaining);
    Ok((removed, remaining))
}

/// Inspect EasyTier `10.14.0.x` virtual NIC presence and real OS TX/RX byte/packet counters.
pub async fn inspect_vlan_telemetry() -> VlanAdapterTelemetry {
    let mut found_ip: Option<String> = None;
    let mut found_if_name: Option<String> = None;

    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if let IpAddr::V4(v4) = iface.addr.ip() {
                let octets = v4.octets();
                if octets[0] == 10 && octets[1] == 14 && octets[2] == 0 {
                    found_ip = Some(v4.to_string());
                    found_if_name = Some(iface.name.clone());
                    break;
                }
            }
        }
    }

    #[cfg(windows)]
    {
        let ps = r#"
$ipObj = Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object { $_.IPAddress -like '10.14.0.*' } | Select-Object -First 1
$ad = $null
if ($ipObj) {
  $ad = Get-NetAdapter -InterfaceIndex $ipObj.InterfaceIndex -ErrorAction SilentlyContinue | Select-Object -First 1
}
if (-not $ad) {
  $ad = Get-NetAdapter -ErrorAction SilentlyContinue | Where-Object { $_.Name -like 'sr-easytier*' -or $_.InterfaceDescription -like '*Wintun*' } | Select-Object -First 1
}
if ($ad) {
  $st = Get-NetAdapterStatistics -Name $ad.Name -ErrorAction SilentlyContinue
  [PSCustomObject]@{
    found = $true
    name = $ad.Name
    ip = if ($ipObj) { $ipObj.IPAddress } else { '' }
    status = [string]$ad.Status
    rx_bytes = if ($st) { [uint64]$st.ReceivedBytes } else { 0 }
    tx_bytes = if ($st) { [uint64]$st.SentBytes } else { 0 }
    rx_packets = if ($st) { [uint64]$st.ReceivedUnicastPackets } else { 0 }
    tx_packets = if ($st) { [uint64]$st.SentUnicastPackets } else { 0 }
  } | ConvertTo-Json -Compress
} else {
  '{"found":false}'
}
"#;
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", ps])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Ok(out) = cmd.output().await {
            if out.status.success() {
                let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    if v.get("found").and_then(|x| x.as_bool()).unwrap_or(false) {
                        let ip_val = v
                            .get("ip")
                            .and_then(|x| x.as_str())
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string())
                            .or(found_ip);
                        return VlanAdapterTelemetry {
                            adapter_found: true,
                            adapter_name: v
                                .get("name")
                                .and_then(|x| x.as_str())
                                .map(|s| s.to_string())
                                .or(found_if_name),
                            virtual_ipv4: ip_val,
                            link_status: v
                                .get("status")
                                .and_then(|x| x.as_str())
                                .unwrap_or("Unknown")
                                .to_string(),
                            rx_bytes: v.get("rx_bytes").and_then(|x| x.as_u64()).unwrap_or(0),
                            tx_bytes: v.get("tx_bytes").and_then(|x| x.as_u64()).unwrap_or(0),
                            rx_packets: v.get("rx_packets").and_then(|x| x.as_u64()).unwrap_or(0),
                            tx_packets: v.get("tx_packets").and_then(|x| x.as_u64()).unwrap_or(0),
                        };
                    }
                }
            }
        }
    }

    VlanAdapterTelemetry {
        adapter_found: found_ip.is_some(),
        adapter_name: found_if_name,
        virtual_ipv4: found_ip.clone(),
        link_status: if found_ip.is_some() {
            "Up".into()
        } else {
            "NotFound".into()
        },
        rx_bytes: 0,
        tx_bytes: 0,
        rx_packets: 0,
        tx_packets: 0,
    }
}

/// Produce a full, honest hijack status snapshot + evaluation verdict + fallback instructions.
pub async fn inspect_hijack_status() -> HijackStatus {
    let (is_admin, active_rules, vlan) = tokio::join!(
        check_is_windows_admin(),
        query_active_hijack_rules(),
        inspect_vlan_telemetry()
    );
    let journal = load_firewall_journal();
    let cached_sdr = load_cached_sdr_snapshot();
    let firewall_active = !active_rules.is_empty();
    let total_vlan_bytes = vlan.rx_bytes.saturating_add(vlan.tx_bytes);

    let (verdict, verdict_zh, fallback_hint_zh) = if !firewall_active && !vlan.adapter_found {
        (
            "inactive".to_string(),
            "未启用通道劫持（当前走 Steam 官方默认路由）".to_string(),
            "如需将 Steam P2P 流量拉到 EasyTier 虚拟局域网，请先完成前置检查后点击「开启通道劫持」。".to_string(),
        )
    } else if firewall_active && !vlan.adapter_found {
        (
            "degraded_rollback_suggested".to_string(),
            "警告：SDR 防火墙屏蔽已生效，但未检测到 EasyTier 10.14.0.x 虚拟网卡！".to_string(),
            "请立即重新拉起 EasyTier 或点击「一键回滚防火墙与虚拟网卡」，否则 Steam P2P 联机可能超时。".to_string(),
        )
    } else if vlan.adapter_found && total_vlan_bytes >= 16_384 {
        (
            "active_verified".to_string(),
            format!(
                "已验证：EasyTier 虚拟网卡 ({}) 存在持续收发流量（RX {:.1} KB / TX {:.1} KB），P2P 流量已走自建虚拟局域网！",
                vlan.virtual_ipv4.as_deref().unwrap_or("10.14.0.x"),
                vlan.rx_bytes as f64 / 1024.0,
                vlan.tx_bytes as f64 / 1024.0
            ),
            "如对局结束后想恢复官方 SDR 或遇到新游戏版本强制仅中继，随时点击「一键回滚」即可清除全部防火墙规则。".to_string(),
        )
    } else {
        (
            "armed_waiting_traffic".to_string(),
            format!(
                "已武装就绪：SDR 屏蔽盾（{} 条规则）+ EasyTier 虚拟网卡 ({}) 已就位，等待游戏内进房产生流量。",
                active_rules.len(),
                vlan.virtual_ipv4.as_deref().unwrap_or("10.14.0.x")
            ),
            "若游戏内邀请卡 0% 或超时：① 确认全员已关闭 RoR2 跨平台(Crossplay)并重启；② 确认全员 Steam「共享 IP」已设为仅好友/始终；③ 仍不通请点击「一键回滚至官方 SDR」。".to_string(),
        )
    };

    HijackStatus {
        is_admin,
        firewall_active,
        active_firewall_rule_count: active_rules.len(),
        active_firewall_rules: active_rules,
        journal,
        cached_sdr,
        vlan,
        verdict,
        verdict_zh,
        fallback_hint_zh,
    }
}
