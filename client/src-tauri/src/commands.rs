//! Tauri v2 IPC Commands and Application State Orchestration (P2).

use crate::channels::custom_frpc::{
    custom_frpc_channel_id, parse_frpc_toml_preview, probe_custom_frpc, CustomFrpcHandle,
    ParsedFrpcTomlPreview,
};
use crate::channels::easytier::{
    detect_easytier, easytier_fallback_hint, generate_easytier_config, prepare_easytier_binary,
    EasyTierChannelProvider, EasyTierGeneratedConfig, EasyTierStatus,
};
use crate::channels::frp::{
    frpc_fallback_hint, inspect_frpc_status, prepare_frpc_binary, FrpChannelProvider, FrpcStatus,
};
use crate::channels::ipv6::{detect_local_ipv6, Ipv6ChannelProvider, Ipv6DetectionResult};
use crate::channels::manual::{
    manual_channel_id, probe_manual_channel, resolve_manual_endpoint,
};
use crate::channels::{
    ChannelKind, ChannelMetrics, ChannelProvider, ConnectRequest, PathType, ProbeTarget,
    ResolvedEndpoint,
};
use crate::deploy::cs2::{
    inspect_cs2_env, run_cs2_ps_script, write_cs2_runtime_env, Cs2Environment, Cs2RoomConfig,
    Cs2ServerHandle, CS2_APPID,
};
use crate::deploy::dst::{
    generate_dst_cluster_files, inspect_dst_ds_env, DstClusterConfig, DstDsEnvironment,
    DstServerHandle, DST_CLIENT_APPID, DST_DS_APPID,
};
use crate::deploy::steamcmd::{
    ensure_steamcmd, find_steamcmd_binary, run_steamcmd_app_update, steamcmd_fallback_hint,
};
use crate::deploy::{
    inspect_ror2_ds_env, open_steam_uri, Ror2DsConfig, Ror2DsEnvironment, ROR2_DS_APPID,
};
use crate::downloader::{TaskManager, TaskProgress};
use crate::hijack::{
    apply_sdr_firewall_shield, fetch_sdr_relay_snapshot, inspect_hijack_status,
    rollback_sdr_firewall_shield, HijackStatus, SdrRelaySnapshot,
};
use crate::probe::LocalEchoResponder;
use crate::process_guard::JobGuard;
use crate::rules::{load_rules, render_template, GameRule};
use crate::settings::{load_settings, save_settings, AppSettings};
use crate::steam::{scan_steam_libraries, InstalledSteamGame, SteamScanResult};
use crate::ticket::{decode_ticket, encode_ticket, generate_random_token, RoomTicket};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogGameEntry {
    pub appid: u32,
    pub name: String,
    pub installed: bool,
    pub install_info: Option<InstalledSteamGame>,
    pub support_tier: String, // "full" | "partial" | "official_only"
    pub multiplayer_mode: String,
    pub anti_cheat: String,
    pub rule: Option<GameRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogResponse {
    pub steam_scan: SteamScanResult,
    pub games: Vec<CatalogGameEntry>,
    pub rules_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionStateView {
    pub active: bool,
    pub in_match_locked: bool,
    pub role: Option<String>, // "host" | "client"
    pub appid: Option<u32>,
    pub active_channel_id: String,
    pub endpoint: Option<ResolvedEndpoint>,
    pub room_ticket: Option<String>,
    pub join_uri: Option<String>,
    pub console_command: Option<String>,
    pub ds_running: bool,
    pub ds_logs: Vec<String>,
    pub status_message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvironmentCheck {
    pub frpc_found: bool,
    pub frpc_path: Option<String>,
    pub frpc: FrpcStatus,
    pub ipv6: Ipv6DetectionResult,
    pub easytier: EasyTierStatus,
    pub ror2_ds: Ror2DsEnvironment,
    pub dst_ds: DstDsEnvironment,
    pub cs2: Cs2Environment,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateRor2RoomInput {
    pub room_name: String,
    pub password: String,
    pub max_players: u16,
    pub game_port: u16,
    pub query_port: u16,
    pub ds_dir: String,
    pub channel_id: String,
    pub start_ds_process: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateDstRoomInput {
    pub ds_dir: String,
    pub cluster_name: String,
    pub room_name: String,
    pub description: String,
    pub password: String,
    pub max_players: u16,
    pub game_mode: String,
    pub pvp: bool,
    pub cluster_token: String,
    pub enable_caves: bool,
    pub lan_only_cluster: bool,
    pub master_port: u16,
    pub caves_port: u16,
    pub channel_id: String,
    pub start_ds_process: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeploySteamDsInput {
    pub ds_appid: u32, // 1180760 (RoR2) or 343050 (DST)
    pub install_dir: String,
    pub validate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cs2ScriptActionInput {
    pub action: String, // "install_dry_run" | "install" | "sync_maps_generate" | "sync_maps_client"
    pub scripts_dir: Option<String>,
    pub ds_dir: Option<String>,
    pub maps: Option<String>,
    pub base_url: Option<String>,
    pub manifest_path: Option<String>,
    pub manifest_url: Option<String>,
    pub client_maps_dir: Option<String>,
    pub dry_run: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateGenericRoomInput {
    pub appid: u32,
    pub room_name: String,
    pub password: String,
    pub game_port: u16,
    #[serde(default)]
    pub extra_ports: Vec<(String, u16)>,
    pub channel_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinRoomInput {
    pub ticket_raw: String,
    pub channel_override: Option<String>,
    pub local_bind_port: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnableP2pHijackInput {
    pub appid: u32,
    pub room_name: String,
    pub role: String, // "host" | "client"
    pub enable_firewall_block: bool,
    pub block_legacy_ports: bool,
    pub game_exe_path: Option<String>,
    pub easytier_network_name: Option<String>,
    pub easytier_network_secret: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HijackSessionResponse {
    pub session: SessionStateView,
    pub hijack: HijackStatus,
}

pub struct AppState {
    pub job_guard: Arc<Option<JobGuard>>,
    pub tasks: Arc<TaskManager>,
    pub settings: Arc<Mutex<AppSettings>>,
    pub rules: Mutex<Vec<GameRule>>,
    pub last_metrics: Mutex<Vec<ChannelMetrics>>,
    pub selected_channel_id: Mutex<String>,
    pub in_match_locked: Mutex<bool>,
    pub active_role: Mutex<Option<String>>,
    pub active_appid: Mutex<Option<u32>>,
    pub active_endpoint: Mutex<Option<ResolvedEndpoint>>,
    pub active_ticket: Mutex<Option<String>>,
    pub active_join_uri: Mutex<Option<String>>,
    pub active_console_cmd: Mutex<Option<String>>,
    pub status_message: Mutex<String>,
    pub frp_provider: Mutex<Option<FrpChannelProvider>>,
    pub custom_frpc_handle: Mutex<CustomFrpcHandle>,
    pub ipv6_provider: Mutex<Ipv6ChannelProvider>,
    pub easytier_provider: Mutex<Option<EasyTierChannelProvider>>,
    pub local_echo: Mutex<Option<LocalEchoResponder>>,
    pub dst_ds: Mutex<DstServerHandle>,
    pub cs2_ds: Mutex<Cs2ServerHandle>,
}

impl AppState {
    pub fn new() -> Self {
        let settings = load_settings();
        let external_rules = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("rules").join("games")));
        let rules = load_rules(external_rules.as_deref());
        let default_channel = format!("frp-{}", settings.relay_node.id);
        let job_guard = Arc::new(JobGuard::new());

        Self {
            job_guard,
            tasks: Arc::new(TaskManager::new()),
            settings: Arc::new(Mutex::new(settings)),
            rules: Mutex::new(rules),
            last_metrics: Mutex::new(Vec::new()),
            selected_channel_id: Mutex::new(default_channel),
            in_match_locked: Mutex::new(false),
            active_role: Mutex::new(None),
            active_appid: Mutex::new(None),
            active_endpoint: Mutex::new(None),
            active_ticket: Mutex::new(None),
            active_join_uri: Mutex::new(None),
            active_console_cmd: Mutex::new(None),
            status_message: Mutex::new("就绪：选择游戏开始联机或先执行通道测速".into()),
            frp_provider: Mutex::new(None),
            custom_frpc_handle: Mutex::new(CustomFrpcHandle::new()),
            ipv6_provider: Mutex::new(Ipv6ChannelProvider::new()),
            easytier_provider: Mutex::new(None),
            local_echo: Mutex::new(None),
            dst_ds: Mutex::new(DstServerHandle::new()),
            cs2_ds: Mutex::new(Cs2ServerHandle::new()),
        }
    }

    async fn snapshot_session(&self) -> SessionStateView {
        let active_appid = *self.active_appid.lock().await;
        let (ds_running, ds_logs) = match active_appid {
            Some(DST_CLIENT_APPID) => {
                let mut ds = self.dst_ds.lock().await;
                let r = ds.is_running();
                let logs = ds.logs.lock().await.iter().cloned().collect();
                (r, logs)
            }
            Some(CS2_APPID) => {
                let mut ds = self.cs2_ds.lock().await;
                let r = ds.is_running();
                let logs = ds.logs.lock().await.iter().cloned().collect();
                (r, logs)
            }
            _ => (false, Vec::new()),
        };

        let role = self.active_role.lock().await.clone();
        SessionStateView {
            active: role.is_some(),
            in_match_locked: *self.in_match_locked.lock().await,
            role,
            appid: active_appid,
            active_channel_id: self.selected_channel_id.lock().await.clone(),
            endpoint: self.active_endpoint.lock().await.clone(),
            room_ticket: self.active_ticket.lock().await.clone(),
            join_uri: self.active_join_uri.lock().await.clone(),
            console_command: self.active_console_cmd.lock().await.clone(),
            ds_running,
            ds_logs,
            status_message: self.status_message.lock().await.clone(),
        }
    }

    async fn stop_all_channels(&self) {
        if let Some(mut frp) = self.frp_provider.lock().await.take() {
            let _ = frp.disconnect().await;
        }
        self.custom_frpc_handle.lock().await.stop().await;
        let _ = self.ipv6_provider.lock().await.disconnect().await;
        if let Some(mut et) = self.easytier_provider.lock().await.take() {
            let _ = et.disconnect().await;
        }
        if let Some(echo) = self.local_echo.lock().await.take() {
            echo.stop();
        }
    }

    async fn stop_all_servers(&self) {
        let _ = self.dst_ds.lock().await.stop().await;
        let _ = self.cs2_ds.lock().await.stop().await;
    }

    async fn connect_channel(
        &self,
        channel_id: &str,
        req: &ConnectRequest,
        settings: &AppSettings,
    ) -> Result<ResolvedEndpoint, String> {
        if channel_id.starts_with("manual-") {
            let cfg = settings
                .manual_channels
                .iter()
                .find(|c| manual_channel_id(&c.id) == channel_id)
                .ok_or_else(|| format!("未找到手动通道配置：{channel_id}"))?;
            resolve_manual_endpoint(cfg).map_err(|e| e.to_string())
        } else if channel_id.starts_with("cfrp-") {
            let profile = settings
                .custom_frpc_profiles
                .iter()
                .find(|p| custom_frpc_channel_id(&p.id) == channel_id)
                .ok_or_else(|| format!("未找到通用 frpc / 樱花配置：{channel_id}"))?;
            let override_port = if req.target_port > 0 {
                Some(req.target_port)
            } else {
                None
            };
            let (ep, _is_public) = self
                .custom_frpc_handle
                .lock()
                .await
                .start(
                    profile,
                    override_port,
                    req.frpc_path.as_deref(),
                    &self.job_guard,
                )
                .await
                .map_err(|e| e.to_string())?;
            Ok(ep)
        } else if channel_id.starts_with("frp-") {
            let mut provider =
                FrpChannelProvider::new(req.relay_node.clone(), self.job_guard.clone());
            let ep = provider.connect(req).await.map_err(|e| e.to_string())?;
            *self.frp_provider.lock().await = Some(provider);
            Ok(ep)
        } else if channel_id == "ipv6-direct" {
            let mut v6 = self.ipv6_provider.lock().await;
            v6.connect(req).await.map_err(|e| e.to_string())
        } else if channel_id == "vlan-easytier" || channel_id == "p2p-vlan-hijack" {
            let mut et = EasyTierChannelProvider::new(
                settings.easytier_relay_peer.clone(),
                req.enable_broadcast,
                self.job_guard.clone(),
            );
            let ep = et.connect(req).await.map_err(|e| e.to_string())?;
            *self.easytier_provider.lock().await = Some(et);
            Ok(ep)
        } else {
            Ok(ResolvedEndpoint {
                channel_id: "official-fallback".into(),
                local_or_remote_host: "127.0.0.1".into(),
                port: req.target_port,
                extra_ports: req.extra_ports.clone(),
                detail: "官方回退模式（仅本机监听）".into(),
            })
        }
    }
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    Ok(state.settings.lock().await.clone())
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, AppState>,
    new_settings: AppSettings,
) -> Result<String, String> {
    let saved_path = save_settings(&new_settings).map_err(|e| e.to_string())?;
    *state.settings.lock().await = new_settings;
    Ok(saved_path)
}

#[tauri::command]
pub async fn scan_catalog(state: State<'_, AppState>) -> Result<CatalogResponse, String> {
    let settings = state.settings.lock().await.clone();
    let rules = state.rules.lock().await.clone();
    let scan = scan_steam_libraries(&settings.extra_steam_libraries);

    let rules_map: HashMap<u32, GameRule> = rules
        .iter()
        .cloned()
        .map(|r| (r.meta.appid, r))
        .collect();

    let mut entries: Vec<CatalogGameEntry> = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    for installed in &scan.installed_games {
        seen_ids.insert(installed.appid);
        if let Some(rule) = rules_map.get(&installed.appid) {
            entries.push(CatalogGameEntry {
                appid: installed.appid,
                name: format!("{} ({})", rule.meta.name_zh, rule.meta.name_en),
                installed: true,
                install_info: Some(installed.clone()),
                support_tier: rule.classification.support_tier.clone(),
                multiplayer_mode: rule.classification.multiplayer_mode.clone(),
                anti_cheat: rule.classification.anti_cheat.clone(),
                rule: Some(rule.clone()),
            });
        } else {
            entries.push(CatalogGameEntry {
                appid: installed.appid,
                name: installed.name.clone(),
                installed: true,
                install_info: Some(installed.clone()),
                support_tier: "official_only".into(),
                multiplayer_mode: "official_server_only".into(),
                anti_cheat: "other".into(),
                rule: None,
            });
        }
    }

    for rule in &rules {
        if !seen_ids.contains(&rule.meta.appid) {
            entries.push(CatalogGameEntry {
                appid: rule.meta.appid,
                name: format!("{} ({})", rule.meta.name_zh, rule.meta.name_en),
                installed: false,
                install_info: None,
                support_tier: rule.classification.support_tier.clone(),
                multiplayer_mode: rule.classification.multiplayer_mode.clone(),
                anti_cheat: rule.classification.anti_cheat.clone(),
                rule: Some(rule.clone()),
            });
        }
    }

    entries.sort_by(|a, b| {
        let rank = |e: &CatalogGameEntry| -> u8 {
            let no_ac = e.anti_cheat == "none";
            match (e.support_tier.as_str(), no_ac, e.installed) {
                ("full", true, true) => 0,
                ("partial", true, true) => 1,
                ("full", true, false) => 2,
                ("partial", true, false) => 3,
                ("full", false, true) => 4,
                ("full", false, false) => 5,
                (_, _, true) => 6,
                _ => 7,
            }
        };
        // Prioritize no-anti-cheat featured games first (DST, RoR2, Valheim, Terraria, Stardew)
        let featured = |e: &CatalogGameEntry| -> u8 {
            match e.appid {
                DST_CLIENT_APPID => 0,
                632360 => 1,
                892970 => 2,
                105600 => 3,
                413150 => 4,
                548430 => 5,
                1966720 => 6,
                CS2_APPID => 9,
                _ => 8,
            }
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| featured(a).cmp(&featured(b)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok(CatalogResponse {
        steam_scan: scan,
        games: entries,
        rules_count: rules.len(),
    })
}

#[tauri::command]
pub async fn check_environment(state: State<'_, AppState>) -> Result<EnvironmentCheck, String> {
    let settings = state.settings.lock().await.clone();
    let (frpc, ipv6, easytier) = tokio::join!(
        inspect_frpc_status(Some(&settings.frpc_path)),
        detect_local_ipv6(),
        detect_easytier(Some(&settings.easytier_path))
    );
    let ror2_ds = inspect_ror2_ds_env(&settings.ror2_ds_dir, Some(&settings.steamcmd_path));
    let dst_ds = inspect_dst_ds_env(&settings.dst_ds_dir, Some(&settings.steamcmd_path));
    let cs2 = inspect_cs2_env(&settings.cs2_scripts_dir, &settings.cs2_ds_dir);

    Ok(EnvironmentCheck {
        frpc_found: frpc.installed,
        frpc_path: frpc.binary_path.clone(),
        frpc,
        ipv6,
        easytier,
        ror2_ds,
        dst_ds,
        cs2,
    })
}

// ============================================================================
// P2 Background Provisioning & One-Click Deploy Tasks (Progress + Cancel)
// ============================================================================

#[tauri::command]
pub async fn start_prepare_frpc(
    state: State<'_, AppState>,
    mirror_override: Option<String>,
) -> Result<String, String> {
    let settings_arc = state.settings.clone();
    let configured_mirror = {
        let s = settings_arc.lock().await;
        mirror_override
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| s.frp_mirror_url.clone())
    };
    let task_id = format!("frpc-{}", generate_random_token(6));
    let tasks = state.tasks.clone();
    let job_guard = state.job_guard.clone();
    let (cancel_flag, mut cancel_rx) = tasks
        .create_task(
            task_id.clone(),
            "frpc",
            "开始准备官方 frpc 0.69.1（下载 + SHA-256 校验 + 解压至应用数据目录）",
        )
        .await;

    let tid = task_id.clone();
    tokio::spawn(async move {
        match prepare_frpc_binary(
            &configured_mirror,
            &tid,
            &tasks,
            &cancel_flag,
            &mut cancel_rx,
            &job_guard,
        )
        .await
        {
            Ok((path, ver)) => {
                let path_str = path.to_string_lossy().to_string();
                {
                    let mut s = settings_arc.lock().await;
                    s.frpc_path = path_str.clone();
                    let _ = save_settings(&s);
                }
                tasks
                    .mark_completed(
                        &tid,
                        format!(
                            "官方 frpc ({}) 准备完成并已通过 SHA-256 校验",
                            ver.unwrap_or_else(|| "0.69.1".into())
                        ),
                        Some(path_str),
                    )
                    .await;
            }
            Err(e) if e.to_string() == "CANCELLED" => {
                tasks
                    .mark_cancelled(&tid, "已取消 frpc 自动准备".into())
                    .await;
            }
            Err(e) => {
                tasks
                    .mark_failed(&tid, e.to_string(), Some(frpc_fallback_hint()))
                    .await;
            }
        }
    });

    Ok(task_id)
}

#[tauri::command]
pub async fn start_prepare_easytier(
    state: State<'_, AppState>,
    mirror_override: Option<String>,
) -> Result<String, String> {
    let settings_arc = state.settings.clone();
    let configured_mirror = {
        let s = settings_arc.lock().await;
        mirror_override
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| s.easytier_mirror_url.clone())
    };
    let task_id = format!("easytier-{}", generate_random_token(6));
    let tasks = state.tasks.clone();
    let job_guard = state.job_guard.clone();
    let (cancel_flag, mut cancel_rx) = tasks
        .create_task(
            task_id.clone(),
            "easytier",
            "开始准备官方 EasyTier v2.6.4（下载 + SHA-256 校验 + 安全解压，跳过 WinDivert）",
        )
        .await;

    let tid = task_id.clone();
    tokio::spawn(async move {
        match prepare_easytier_binary(
            &configured_mirror,
            &tid,
            &tasks,
            &cancel_flag,
            &mut cancel_rx,
            &job_guard,
        )
        .await
        {
            Ok((path, ver)) => {
                let path_str = path.to_string_lossy().to_string();
                {
                    let mut s = settings_arc.lock().await;
                    s.easytier_path = path_str.clone();
                    let _ = save_settings(&s);
                }
                tasks
                    .mark_completed(
                        &tid,
                        format!(
                            "EasyTier ({}) 与 wintun.dll 准备完成（已自动跳过 WinDivert）",
                            ver.unwrap_or_else(|| "v2.6.4".into())
                        ),
                        Some(path_str),
                    )
                    .await;
            }
            Err(e) if e.to_string() == "CANCELLED" => {
                tasks
                    .mark_cancelled(&tid, "已取消 EasyTier 自动准备".into())
                    .await;
            }
            Err(e) => {
                tasks
                    .mark_failed(&tid, e.to_string(), Some(easytier_fallback_hint()))
                    .await;
            }
        }
    });

    Ok(task_id)
}

#[tauri::command]
pub async fn start_deploy_steam_ds(
    state: State<'_, AppState>,
    input: DeploySteamDsInput,
) -> Result<String, String> {
    if input.ds_appid == ROR2_DS_APPID {
        return Err(
            "RoR2 官方专用服 AppID 1180760 已于 2026-11 起停止分发服务器文件（2026-12-23 宿主机 SteamCMD 匿名安装实测 0 字节，仅有 EmptySteamDepot），当前无法部署。请改用《饥荒：联机版 (DST 343050)》或《CS2 (730)》一键部署。".into(),
        );
    }
    let (kind, game_label, expected_exes): (&'static str, &'static str, &'static [&'static str]) =
        match input.ds_appid {
            DST_DS_APPID => (
                "dst_ds",
                "饥荒联机版官方专用服 (343050)",
                &[
                    r"bin64\dontstarve_dedicated_server_nullrenderer_x64.exe",
                    r"bin\dontstarve_dedicated_server_nullrenderer.exe",
                ],
            ),
            896660 => ("valheim_ds", "英灵神殿官方专用服 (896660)", &["valheim_server.exe"]),
            105610 => ("terraria_ds", "泰拉瑞亚官方专用服 (105610)", &["TerrariaServer.exe"]),
            1026340 => ("barotrauma_ds", "潜渊症官方专用服 (1026340)", &["DedicatedServer.exe"]),
            _ => {
                return Err(format!(
                    "当前 SteamCMD 一键部署支持已验证的无反作弊专用服 AppID（DST: {DST_DS_APPID}、Valheim: 896660、Terraria: 105610、Barotrauma: 1026340）；CS2 (730) 请在 CS2 工作台使用 cs-lan-relay 脚本部署。"
                ));
            }
        };

    let settings_arc = state.settings.clone();
    let (steamcmd_custom, steamcmd_url) = {
        let s = settings_arc.lock().await;
        (s.steamcmd_path.clone(), s.steamcmd_download_url.clone())
    };

    let task_id = format!("deploy-{}-{}", input.ds_appid, generate_random_token(6));
    let tasks = state.tasks.clone();
    let job_guard = state.job_guard.clone();
    let (cancel_flag, mut cancel_rx) = tasks
        .create_task(
            task_id.clone(),
            kind,
            &format!("开始一键部署/更新 {game_label} -> {}", input.install_dir),
        )
        .await;

    let tid = task_id.clone();
    let install_dir = input.install_dir.clone();
    let ds_appid = input.ds_appid;
    let validate = input.validate;

    tokio::spawn(async move {
        let steamcmd_exe = match ensure_steamcmd(
            Some(&steamcmd_custom),
            &steamcmd_url,
            &tid,
            &tasks,
            &cancel_flag,
            &mut cancel_rx,
            &job_guard,
        )
        .await
        {
            Ok(exe) => {
                let mut s = settings_arc.lock().await;
                if s.steamcmd_path.trim().is_empty() {
                    s.steamcmd_path = exe.to_string_lossy().to_string();
                    let _ = save_settings(&s);
                }
                exe
            }
            Err(e) if e.to_string() == "CANCELLED" => {
                tasks
                    .mark_cancelled(&tid, "已取消 SteamCMD 准备".into())
                    .await;
                return;
            }
            Err(e) => {
                tasks
                    .mark_failed(&tid, e.to_string(), Some(steamcmd_fallback_hint()))
                    .await;
                return;
            }
        };

        match run_steamcmd_app_update(
            &steamcmd_exe,
            ds_appid,
            &install_dir,
            validate,
            expected_exes,
            &tid,
            &tasks,
            &cancel_flag,
            &mut cancel_rx,
            &job_guard,
        )
        .await
        {
            Ok(dir) => {
                let dir_str = dir.to_string_lossy().to_string();
                {
                    let mut s = settings_arc.lock().await;
                    if ds_appid == DST_DS_APPID {
                        s.dst_ds_dir = dir_str.clone();
                    }
                    let _ = save_settings(&s);
                }
                tasks
                    .mark_completed(
                        &tid,
                        format!("{game_label} 安装/更新完成！"),
                        Some(dir_str),
                    )
                    .await;
            }
            Err(e) if e.to_string() == "CANCELLED" => {
                tasks
                    .mark_cancelled(&tid, format!("已取消 {game_label} 下载/更新"))
                    .await;
            }
            Err(e) => {
                tasks
                    .mark_failed(&tid, e.to_string(), Some(steamcmd_fallback_hint()))
                    .await;
            }
        }
    });

    Ok(task_id)
}

#[tauri::command]
pub async fn start_cs2_script(
    state: State<'_, AppState>,
    input: Cs2ScriptActionInput,
) -> Result<String, String> {
    let settings = state.settings.lock().await.clone();
    let scripts_dir = input
        .scripts_dir
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| settings.cs2_scripts_dir.clone());
    let ds_dir = input
        .ds_dir
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| settings.cs2_ds_dir.clone());

    let cs2_env = inspect_cs2_env(&scripts_dir, &ds_dir);
    let (script_path, extra_args, label) = match input.action.as_str() {
        "install_dry_run" => (
            PathBuf::from(&cs2_env.install_script),
            vec![
                "-InstallDir".into(),
                ds_dir.clone(),
                "-DownloadSteamCmd".into(),
                "-DryRun".into(),
            ],
            "CS2 install_cs2.ps1 预检 (DryRun)",
        ),
        "install" => (
            PathBuf::from(&cs2_env.install_script),
            vec![
                "-InstallDir".into(),
                ds_dir.clone(),
                "-DownloadSteamCmd".into(),
            ],
            "复用 cs-lan-relay/server/install_cs2.ps1 部署/更新 CS2 专用服",
        ),
        "sync_maps_generate" => {
            let mut args = vec![
                "-Mode".into(),
                "Generate".into(),
                "-SourceDir".into(),
                PathBuf::from(&ds_dir)
                    .join("game")
                    .join("csgo")
                    .join("maps")
                    .to_string_lossy()
                    .to_string(),
            ];
            if let Some(m) = input.maps.filter(|s| !s.trim().is_empty()) {
                args.push("-Maps".into());
                args.push(m);
            }
            if let Some(u) = input.base_url.filter(|s| !s.trim().is_empty()) {
                args.push("-BaseUrl".into());
                args.push(u);
            }
            if let Some(mp) = input.manifest_path.filter(|s| !s.trim().is_empty()) {
                args.push("-ManifestPath".into());
                args.push(mp);
            }
            if input.dry_run.unwrap_or(false) {
                args.push("-DryRun".into());
            }
            (
                PathBuf::from(&cs2_env.sync_maps_script),
                args,
                "生成 CS2 私有 .vpk 地图 SHA-256 清单",
            )
        }
        "sync_maps_client" => {
            let target_dir = input
                .client_maps_dir
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "请指定客户端 game\\csgo\\maps 目录".to_string())?;
            let mut args = vec![
                "-Mode".into(),
                "Sync".into(),
                "-TargetDir".into(),
                target_dir,
            ];
            if let Some(mu) = input.manifest_url.filter(|s| !s.trim().is_empty()) {
                args.push("-ManifestUrl".into());
                args.push(mu);
            } else if let Some(mp) = input.manifest_path.filter(|s| !s.trim().is_empty()) {
                args.push("-ManifestPath".into());
                args.push(mp);
            }
            if input.dry_run.unwrap_or(false) {
                args.push("-DryRun".into());
            }
            (
                PathBuf::from(&cs2_env.sync_maps_script),
                args,
                "校验并同步 CS2 私有 .vpk 地图",
            )
        }
        other => return Err(format!("不支持的 CS2 脚本操作: {other}")),
    };

    let task_id = format!("cs2-{}", generate_random_token(6));
    let tasks = state.tasks.clone();
    let job_guard = state.job_guard.clone();
    let (cancel_flag, mut cancel_rx) = tasks
        .create_task(task_id.clone(), "cs2_action", label)
        .await;

    let tid = task_id.clone();
    let label_s = label.to_string();
    tokio::spawn(async move {
        match run_cs2_ps_script(
            &script_path,
            extra_args,
            &tid,
            &tasks,
            &cancel_flag,
            &mut cancel_rx,
            &job_guard,
        )
        .await
        {
            Ok(()) => {
                tasks
                    .mark_completed(&tid, format!("{label_s} 执行完成"), None)
                    .await;
            }
            Err(e) if e.to_string() == "CANCELLED" => {
                tasks
                    .mark_cancelled(&tid, format!("已取消：{label_s}"))
                    .await;
            }
            Err(e) => {
                tasks.mark_failed(&tid, e.to_string(), None).await;
            }
        }
    });

    Ok(task_id)
}

#[tauri::command]
pub async fn get_task_progress(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<Option<TaskProgress>, String> {
    Ok(state.tasks.get_task(&task_id).await)
}

#[tauri::command]
pub async fn list_tasks(state: State<'_, AppState>) -> Result<Vec<TaskProgress>, String> {
    Ok(state.tasks.list_tasks().await)
}

#[tauri::command]
pub async fn cancel_task(state: State<'_, AppState>, task_id: String) -> Result<bool, String> {
    Ok(state.tasks.cancel_task(&task_id).await)
}

// ============================================================================
// Channel Probe & Selection
// ============================================================================

#[tauri::command]
pub async fn probe_channels(
    state: State<'_, AppState>,
    remote_ipv6: Option<String>,
    remote_ipv6_probe_port: Option<u16>,
    easytier_peer_ip: Option<String>,
) -> Result<Vec<ChannelMetrics>, String> {
    let settings = state.settings.lock().await.clone();
    let target = ProbeTarget {
        relay_node: settings.relay_node.clone(),
        remote_ipv6,
        remote_ipv6_probe_port,
        easytier_peer_ip,
        frpc_path: Some(settings.frpc_path.clone()),
        easytier_path: Some(settings.easytier_path.clone()),
    };

    let frp = FrpChannelProvider::new(settings.relay_node.clone(), state.job_guard.clone());
    let ipv6 = Ipv6ChannelProvider::new();
    let easytier = EasyTierChannelProvider::new(
        settings.easytier_relay_peer.clone(),
        false,
        state.job_guard.clone(),
    );

    let (m_frp, m_v6, m_et) = tokio::join!(
        frp.probe(&target),
        ipv6.probe(&target),
        easytier.probe(&target)
    );

    let mut results = Vec::new();
    if let Ok(m) = m_frp {
        results.push(m);
    }
    if let Ok(m) = m_v6 {
        results.push(m);
    }
    if let Ok(m) = m_et {
        results.push(m);
    }

    // Probe all user-configured manual port-forwarding channels (SakuraFrp / Sunlogin / custom)
    for mc in &settings.manual_channels {
        results.push(probe_manual_channel(mc).await);
    }

    // Probe all user-configured custom frpc / SakuraFrp profiles
    for cf in &settings.custom_frpc_profiles {
        results.push(probe_custom_frpc(cf, Some(&settings.frpc_path)).await);
    }

    results.push(ChannelMetrics {
        channel_id: "official-fallback".into(),
        label: "官方直连 / Steam SDR 回退".into(),
        kind: ChannelKind::OfficialFallback,
        rtt_p50_ms: 0.0,
        rtt_p95_ms: 0.0,
        jitter_ms: 0.0,
        packet_loss_pct: 0.0,
        score: 9000.0,
        reachable: true,
        path_type: PathType::Official,
        detail: "不接管任何链路，由 Steam/游戏厂商官方匹配或大厅直连".into(),
    });

    results.sort_by(|a, b| {
        a.score
            .partial_cmp(&b.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let in_match = *state.in_match_locked.lock().await;
    if !in_match {
        if let Some(best) = results.iter().find(|m| m.reachable && m.score < 5000.0) {
            *state.selected_channel_id.lock().await = best.channel_id.clone();
        }
    }

    *state.last_metrics.lock().await = results.clone();
    Ok(results)
}

#[tauri::command]
pub async fn probe_single_channel(
    state: State<'_, AppState>,
    channel_id: String,
) -> Result<ChannelMetrics, String> {
    let settings = state.settings.lock().await.clone();
    if channel_id.starts_with("manual-") {
        let mc = settings
            .manual_channels
            .iter()
            .find(|c| manual_channel_id(&c.id) == channel_id)
            .ok_or_else(|| format!("未找到手动通道：{channel_id}"))?;
        return Ok(probe_manual_channel(mc).await);
    }
    if channel_id.starts_with("cfrp-") {
        let cf = settings
            .custom_frpc_profiles
            .iter()
            .find(|p| custom_frpc_channel_id(&p.id) == channel_id)
            .ok_or_else(|| format!("未找到通用 frpc 配置：{channel_id}"))?;
        return Ok(probe_custom_frpc(cf, Some(&settings.frpc_path)).await);
    }
    let target = ProbeTarget {
        relay_node: settings.relay_node.clone(),
        remote_ipv6: None,
        remote_ipv6_probe_port: None,
        easytier_peer_ip: None,
        frpc_path: Some(settings.frpc_path.clone()),
        easytier_path: Some(settings.easytier_path.clone()),
    };
    if channel_id.starts_with("frp-") {
        let frp = FrpChannelProvider::new(settings.relay_node.clone(), state.job_guard.clone());
        return frp.probe(&target).await.map_err(|e| e.to_string());
    }
    if channel_id == "ipv6-direct" {
        let ipv6 = Ipv6ChannelProvider::new();
        return ipv6.probe(&target).await.map_err(|e| e.to_string());
    }
    if channel_id == "vlan-easytier" {
        let et = EasyTierChannelProvider::new(
            settings.easytier_relay_peer.clone(),
            false,
            state.job_guard.clone(),
        );
        return et.probe(&target).await.map_err(|e| e.to_string());
    }
    Err(format!("不支持单条测速的通道 ID：{channel_id}"))
}

#[tauri::command]
pub async fn parse_frpc_toml(raw_toml: String) -> Result<ParsedFrpcTomlPreview, String> {
    parse_frpc_toml_preview(&raw_toml).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn select_channel(
    state: State<'_, AppState>,
    channel_id: String,
    force_during_match: Option<bool>,
) -> Result<SessionStateView, String> {
    let locked = *state.in_match_locked.lock().await;
    if locked && !force_during_match.unwrap_or(false) {
        return Err("当前正在对局中，为避免掉线已禁止自动切换；若确定要切线请先断开会话或点击手动确认切换。".into());
    }
    *state.selected_channel_id.lock().await = channel_id.clone();
    *state.status_message.lock().await = format!("已手动选择通道：{channel_id}");
    Ok(state.snapshot_session().await)
}

#[tauri::command]
pub async fn generate_easytier_profile(
    state: State<'_, AppState>,
    network_name: String,
    network_secret: String,
    is_host: bool,
    enable_broadcast: bool,
) -> Result<EasyTierGeneratedConfig, String> {
    let settings = state.settings.lock().await.clone();
    let peer = if settings.easytier_relay_peer.trim().is_empty() {
        None
    } else {
        Some(settings.easytier_relay_peer.as_str())
    };
    Ok(generate_easytier_config(
        &network_name,
        &network_secret,
        is_host,
        peer,
        enable_broadcast,
    ))
}

// ============================================================================
// Game Room Creation Wizards: RoR2, DST, CS2
// ============================================================================

#[tauri::command]
pub async fn preview_ror2_config(_input: Ror2DsConfig) -> Result<String, String> {
    Err(
        "RoR2 官方专用服 AppID 1180760 自 2026-11 起已停止提供服务器文件（2026-12-23 宿主机 SteamCMD 实测 0 字节 EmptySteamDepot），当前无法自建专用服。请使用官方 P2P 大厅，或改用 DST (343050) / CS2 (730) 一键部署。".into(),
    )
}

#[tauri::command]
pub async fn create_ror2_room(
    _state: State<'_, AppState>,
    _input: CreateRor2RoomInput,
) -> Result<SessionStateView, String> {
    Err(
        "RoR2 官方专用服 AppID 1180760 自 2026-11 起已停止提供服务器文件（2026-12-23 宿主机 SteamCMD 实测 0 字节 EmptySteamDepot），当前仅支持官方 P2P 大厅联机，不支持自建通道开服。请改用《饥荒：联机版 (DST 343050)》或《CS2 (730)》。".into(),
    )
}

#[tauri::command]
pub async fn preview_dst_config(input: DstClusterConfig) -> Result<String, String> {
    let (_dir, summary) = generate_dst_cluster_files(&input).map_err(|e| e.to_string())?;
    Ok(summary)
}

#[tauri::command]
pub async fn create_dst_room(
    state: State<'_, AppState>,
    input: CreateDstRoomInput,
) -> Result<SessionStateView, String> {
    state.stop_all_channels().await;
    state.stop_all_servers().await;
    let settings = state.settings.lock().await.clone();

    let cluster_cfg = DstClusterConfig {
        ds_dir: if input.ds_dir.trim().is_empty() {
            settings.dst_ds_dir.clone()
        } else {
            input.ds_dir.clone()
        },
        cluster_name: input.cluster_name.clone(),
        room_name: input.room_name.clone(),
        description: input.description.clone(),
        password: input.password.clone(),
        max_players: input.max_players,
        game_mode: input.game_mode.clone(),
        pvp: input.pvp,
        cluster_token: input.cluster_token.clone(),
        enable_caves: input.enable_caves,
        lan_only_cluster: input.lan_only_cluster,
        master_port: input.master_port,
        caves_port: input.caves_port,
    };

    let ds_status_note = if input.start_ds_process {
        let mut ds = state.dst_ds.lock().await;
        let dir = ds
            .start(&cluster_cfg, &state.job_guard)
            .await
            .map_err(|e| e.to_string())?;
        format!("DST 专用服已启动（集群：{dir}）")
    } else {
        let (dir, _) = generate_dst_cluster_files(&cluster_cfg).map_err(|e| e.to_string())?;
        format!(
            "已生成 DST 集群配置 {}（未勾选启动进程，仅建立通道）",
            dir.display()
        )
    };

    let v6_info = detect_local_ipv6().await;
    let mut ipv6_probe_port: Option<u16> = None;
    if v6_info.has_public_ipv6 {
        if let Ok(echo) = LocalEchoResponder::start("[::]:0").await {
            ipv6_probe_port = Some(echo.bound_addr.port());
            *state.local_echo.lock().await = Some(echo);
        }
    }

    let extra_ports = if input.enable_caves {
        vec![("caves".to_string(), input.caves_port)]
    } else {
        Vec::new()
    };

    let room_suffix = generate_random_token(6);
    let proxy_name = format!("sr-dst-{room_suffix}");
    let secret_key = generate_random_token(16);

    let req = ConnectRequest {
        role: "host".into(),
        proxy_name: proxy_name.clone(),
        secret_key: secret_key.clone(),
        target_port: input.master_port,
        local_bind_port: input.master_port,
        extra_ports: extra_ports.clone(),
        enable_broadcast: true, // DST supports LAN discovery via EasyTier UDP broadcast relay
        relay_node: settings.relay_node.clone(),
        remote_ipv6: None,
        easytier_network_name: Some(proxy_name.clone()),
        easytier_network_secret: Some(secret_key.clone()),
        frpc_path: Some(settings.frpc_path.clone()),
        easytier_path: Some(settings.easytier_path.clone()),
    };

    let endpoint = state
        .connect_channel(&input.channel_id, &req, &settings)
        .await?;

    let is_external_manual = input.channel_id.starts_with("manual-")
        || (input.channel_id.starts_with("cfrp-")
            && endpoint.local_or_remote_host != "127.0.0.1"
            && endpoint.local_or_remote_host != "localhost");

    let ticket = RoomTicket {
        version: 1,
        appid: DST_CLIENT_APPID,
        room_name: input.room_name.clone(),
        password: input.password.clone(),
        game_port: input.master_port,
        extra_ports,
        enable_broadcast: true,
        frp_server_addr: settings.relay_node.server_addr.clone(),
        frp_server_port: settings.relay_node.server_port,
        frp_auth_token: settings.relay_node.auth_token.clone(),
        frp_proxy_name: proxy_name.clone(),
        frp_secret_key: secret_key.clone(),
        host_ipv6: v6_info.preferred_address,
        host_ipv6_probe_port: ipv6_probe_port,
        easytier_network_name: Some(proxy_name),
        easytier_network_secret: Some(secret_key),
        preferred_channel: input.channel_id.clone(),
        manual_host: if is_external_manual {
            Some(endpoint.local_or_remote_host.clone())
        } else {
            None
        },
        manual_port: if is_external_manual {
            Some(endpoint.port)
        } else {
            None
        },
        manual_protocol: if is_external_manual {
            Some("udp".into())
        } else {
            None
        },
        manual_note: if is_external_manual {
            Some(endpoint.detail.clone())
        } else {
            None
        },
    };
    let encoded_ticket = encode_ticket(&ticket).map_err(|e| e.to_string())?;

    let join_uri = format!("steam://rungameid/{DST_CLIENT_APPID}");
    let console_cmd = format!(
        "c_connect(\"127.0.0.1\", {}, \"{}\")",
        input.master_port, input.password
    );

    *state.selected_channel_id.lock().await = input.channel_id;
    *state.in_match_locked.lock().await = true;
    *state.active_role.lock().await = Some("host".into());
    *state.active_appid.lock().await = Some(DST_CLIENT_APPID);
    *state.active_endpoint.lock().await = Some(endpoint.clone());
    *state.active_ticket.lock().await = Some(encoded_ticket);
    *state.active_join_uri.lock().await = Some(join_uri);
    *state.active_console_cmd.lock().await = Some(console_cmd);
    *state.status_message.lock().await = format!("{ds_status_note}；{}", endpoint.detail);

    Ok(state.snapshot_session().await)
}

#[tauri::command]
pub async fn create_cs2_room(
    state: State<'_, AppState>,
    input: Cs2RoomConfig,
) -> Result<SessionStateView, String> {
    state.stop_all_channels().await;
    state.stop_all_servers().await;
    let settings = state.settings.lock().await.clone();

    let mut cfg = input;
    if cfg.scripts_dir.trim().is_empty() {
        cfg.scripts_dir = settings.cs2_scripts_dir.clone();
    }
    if cfg.ds_dir.trim().is_empty() {
        cfg.ds_dir = settings.cs2_ds_dir.clone();
    }

    let steamcmd_dir = find_steamcmd_binary(Some(&settings.steamcmd_path))
        .and_then(|p| p.parent().map(|d| d.to_string_lossy().to_string()));

    let ds_status_note = if cfg.start_ds_process {
        let mut ds = state.cs2_ds.lock().await;
        let env_path = ds
            .start(&cfg, steamcmd_dir.as_deref(), &state.job_guard)
            .await
            .map_err(|e| e.to_string())?;
        format!("已通过 cs-lan-relay/server/start_cs2.ps1 启动 CS2 专用服（配置：{env_path}）")
    } else {
        let env_path =
            write_cs2_runtime_env(&cfg, steamcmd_dir.as_deref()).map_err(|e| e.to_string())?;
        format!(
            "已生成本地 CS2 运行时配置 {}（未勾选启动进程，仅建立通道）",
            env_path.display()
        )
    };

    let v6_info = detect_local_ipv6().await;
    let mut ipv6_probe_port: Option<u16> = None;
    if v6_info.has_public_ipv6 {
        if let Ok(echo) = LocalEchoResponder::start("[::]:0").await {
            ipv6_probe_port = Some(echo.bound_addr.port());
            *state.local_echo.lock().await = Some(echo);
        }
    }

    let room_suffix = generate_random_token(6);
    let proxy_name = format!("sr-cs2-{room_suffix}");
    let secret_key = generate_random_token(16);

    let req = ConnectRequest {
        role: "host".into(),
        proxy_name: proxy_name.clone(),
        secret_key: secret_key.clone(),
        target_port: cfg.port,
        local_bind_port: cfg.port,
        extra_ports: Vec::new(),
        enable_broadcast: false,
        relay_node: settings.relay_node.clone(),
        remote_ipv6: None,
        easytier_network_name: Some(proxy_name.clone()),
        easytier_network_secret: Some(secret_key.clone()),
        frpc_path: Some(settings.frpc_path.clone()),
        easytier_path: Some(settings.easytier_path.clone()),
    };

    let endpoint = state
        .connect_channel(&cfg.channel_id, &req, &settings)
        .await?;

    let is_external_manual = cfg.channel_id.starts_with("manual-")
        || (cfg.channel_id.starts_with("cfrp-")
            && endpoint.local_or_remote_host != "127.0.0.1"
            && endpoint.local_or_remote_host != "localhost");

    let ticket = RoomTicket {
        version: 1,
        appid: CS2_APPID,
        room_name: cfg.room_name.clone(),
        password: cfg.password.clone(),
        game_port: cfg.port,
        extra_ports: Vec::new(),
        enable_broadcast: false,
        frp_server_addr: settings.relay_node.server_addr.clone(),
        frp_server_port: settings.relay_node.server_port,
        frp_auth_token: settings.relay_node.auth_token.clone(),
        frp_proxy_name: proxy_name.clone(),
        frp_secret_key: secret_key.clone(),
        host_ipv6: v6_info.preferred_address,
        host_ipv6_probe_port: ipv6_probe_port,
        easytier_network_name: Some(proxy_name),
        easytier_network_secret: Some(secret_key),
        preferred_channel: cfg.channel_id.clone(),
        manual_host: if is_external_manual {
            Some(endpoint.local_or_remote_host.clone())
        } else {
            None
        },
        manual_port: if is_external_manual {
            Some(endpoint.port)
        } else {
            None
        },
        manual_protocol: if is_external_manual {
            Some("udp".into())
        } else {
            None
        },
        manual_note: if is_external_manual {
            Some(endpoint.detail.clone())
        } else {
            None
        },
    };
    let encoded_ticket = encode_ticket(&ticket).map_err(|e| e.to_string())?;

    let join_uri = format!(
        "steam://rungameid/730//+net_client_steamdatagram_enable_override -1 +password \"{}\" +connect 127.0.0.1:{}",
        cfg.password, cfg.port
    );
    let console_cmd = format!(
        "net_client_steamdatagram_enable_override -1; password \"{}\"; connect 127.0.0.1:{}",
        cfg.password, cfg.port
    );

    *state.selected_channel_id.lock().await = cfg.channel_id;
    *state.in_match_locked.lock().await = true;
    *state.active_role.lock().await = Some("host".into());
    *state.active_appid.lock().await = Some(CS2_APPID);
    *state.active_endpoint.lock().await = Some(endpoint.clone());
    *state.active_ticket.lock().await = Some(encoded_ticket);
    *state.active_join_uri.lock().await = Some(join_uri);
    *state.active_console_cmd.lock().await = Some(console_cmd);
    *state.status_message.lock().await = format!("{ds_status_note}；{}", endpoint.detail);

    Ok(state.snapshot_session().await)
}

/// Generic one-click tunnel creation for any no-anti-cheat direct/LAN/dedicated-server game rule
/// (Valheim, Terraria, Stardew Valley, Factorio, Barotrauma, etc.).
#[tauri::command]
pub async fn create_generic_room(
    state: State<'_, AppState>,
    input: CreateGenericRoomInput,
) -> Result<SessionStateView, String> {
    let rules = state.rules.lock().await.clone();
    let rule = rules
        .iter()
        .find(|r| r.meta.appid == input.appid)
        .ok_or_else(|| format!("未找到 AppID {} 的内置规则", input.appid))?;

    if rule.classification.support_tier == "official_only"
        || matches!(
            rule.classification.multiplayer_mode.as_str(),
            "steam_p2p_only" | "official_server_only"
        )
    {
        return Err(format!(
            "《{}》标注为仅官方通道（{}），不可建立自建联机通道。",
            rule.meta.name_zh, rule.classification.multiplayer_mode
        ));
    }

    if rule.classification.anti_cheat != "none" {
        return Err(format!(
            "安全红线：《{}》启用了 {} 反作弊，不允许通过通用直连向导接管通道。",
            rule.meta.name_zh, rule.classification.anti_cheat
        ));
    }

    state.stop_all_channels().await;
    state.stop_all_servers().await;
    let settings = state.settings.lock().await.clone();

    let default_port = rule
        .network
        .ports
        .first()
        .map(|p| p.default_port)
        .unwrap_or(27015);
    let game_port = if input.game_port > 0 {
        input.game_port
    } else {
        default_port
    };

    let mut extra_ports = input.extra_ports.clone();
    if extra_ports.is_empty() && rule.network.ports.len() > 1 {
        for p in rule.network.ports.iter().skip(1) {
            if p.required {
                extra_ports.push((p.name.clone(), p.default_port));
            }
        }
    }

    let v6_info = detect_local_ipv6().await;
    let mut ipv6_probe_port: Option<u16> = None;
    if v6_info.has_public_ipv6 {
        if let Ok(echo) = LocalEchoResponder::start("[::]:0").await {
            ipv6_probe_port = Some(echo.bound_addr.port());
            *state.local_echo.lock().await = Some(echo);
        }
    }

    let suffix = generate_random_token(6);
    let proxy_name = format!("sr-{}-{suffix}", rule.meta.slug);
    let secret_key = generate_random_token(16);

    let req = ConnectRequest {
        role: "host".into(),
        proxy_name: proxy_name.clone(),
        secret_key: secret_key.clone(),
        target_port: game_port,
        local_bind_port: game_port,
        extra_ports: extra_ports.clone(),
        enable_broadcast: rule.channels.vlan_requires_broadcast,
        relay_node: settings.relay_node.clone(),
        remote_ipv6: None,
        easytier_network_name: Some(proxy_name.clone()),
        easytier_network_secret: Some(secret_key.clone()),
        frpc_path: Some(settings.frpc_path.clone()),
        easytier_path: Some(settings.easytier_path.clone()),
    };

    let endpoint = state
        .connect_channel(&input.channel_id, &req, &settings)
        .await?;

    let is_external_manual = input.channel_id.starts_with("manual-")
        || (input.channel_id.starts_with("cfrp-")
            && endpoint.local_or_remote_host != "127.0.0.1"
            && endpoint.local_or_remote_host != "localhost");

    let primary_proto = rule
        .network
        .protocols
        .first()
        .cloned()
        .unwrap_or_else(|| "udp".into());

    let ticket = RoomTicket {
        version: 1,
        appid: input.appid,
        room_name: if input.room_name.trim().is_empty() {
            format!("{} 联机通道", rule.meta.name_zh)
        } else {
            input.room_name.clone()
        },
        password: input.password.clone(),
        game_port,
        extra_ports,
        enable_broadcast: rule.channels.vlan_requires_broadcast,
        frp_server_addr: settings.relay_node.server_addr.clone(),
        frp_server_port: settings.relay_node.server_port,
        frp_auth_token: settings.relay_node.auth_token.clone(),
        frp_proxy_name: proxy_name.clone(),
        frp_secret_key: secret_key.clone(),
        host_ipv6: v6_info.preferred_address,
        host_ipv6_probe_port: ipv6_probe_port,
        easytier_network_name: Some(proxy_name),
        easytier_network_secret: Some(secret_key),
        preferred_channel: input.channel_id.clone(),
        manual_host: if is_external_manual {
            Some(endpoint.local_or_remote_host.clone())
        } else {
            None
        },
        manual_port: if is_external_manual {
            Some(endpoint.port)
        } else {
            None
        },
        manual_protocol: if is_external_manual {
            Some(primary_proto)
        } else {
            None
        },
        manual_note: if is_external_manual {
            Some(endpoint.detail.clone())
        } else {
            None
        },
    };
    let encoded_ticket = encode_ticket(&ticket).map_err(|e| e.to_string())?;

    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("endpoint.host", endpoint.local_or_remote_host.clone());
    vars.insert("endpoint.port", endpoint.port.to_string());
    vars.insert("server.password", input.password.clone());

    let join_uri = rule
        .join_experience
        .uri_template
        .as_deref()
        .map(|tpl| render_template(tpl, &vars))
        .unwrap_or_else(|| format!("steam://rungameid/{}", input.appid));
    let console_cmd = rule
        .join_experience
        .console_command_template
        .as_deref()
        .map(|tpl| render_template(tpl, &vars))
        .or_else(|| Some(format!("{}:{}", endpoint.local_or_remote_host, endpoint.port)));

    *state.selected_channel_id.lock().await = input.channel_id;
    *state.in_match_locked.lock().await = true;
    *state.active_role.lock().await = Some("host".into());
    *state.active_appid.lock().await = Some(input.appid);
    *state.active_endpoint.lock().await = Some(endpoint.clone());
    *state.active_ticket.lock().await = Some(encoded_ticket);
    *state.active_join_uri.lock().await = Some(join_uri);
    *state.active_console_cmd.lock().await = console_cmd;
    *state.status_message.lock().await = format!(
        "已为《{}》一键打通联机通道：{}",
        rule.meta.name_zh, endpoint.detail
    );

    Ok(state.snapshot_session().await)
}

#[tauri::command]
pub async fn decode_room_ticket(ticket_raw: String) -> Result<RoomTicket, String> {
    decode_ticket(&ticket_raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn join_room_ticket(
    state: State<'_, AppState>,
    input: JoinRoomInput,
) -> Result<SessionStateView, String> {
    state.stop_all_channels().await;
    let ticket = decode_ticket(&input.ticket_raw).map_err(|e| e.to_string())?;
    let settings = state.settings.lock().await.clone();

    let mut node = settings.relay_node.clone();
    if !ticket.frp_server_addr.is_empty() {
        node.server_addr = ticket.frp_server_addr.clone();
        node.server_port = ticket.frp_server_port;
    }
    if !ticket.frp_auth_token.is_empty() {
        node.auth_token = ticket.frp_auth_token.clone();
    }

    let channel_id = input
        .channel_override
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| ticket.preferred_channel.clone());

    let rules = state.rules.lock().await.clone();
    let rule = rules.iter().find(|r| r.meta.appid == ticket.appid);

    if let Some(r) = rule {
        if matches!(
            r.classification.multiplayer_mode.as_str(),
            "steam_p2p_only" | "official_server_only"
        ) {
            return Err(format!(
                "《{}》当前仅支持官方联机通道（{}），不可通过自建通道加入。",
                r.meta.name_zh, r.classification.multiplayer_mode
            ));
        }
        if channel_id == "p2p-vlan-hijack" && r.classification.anti_cheat != "none" {
            return Err(format!(
                "反作弊红线：《{}》启用了 {}，禁止使用 P2P 通道劫持模式。",
                r.meta.name_zh, r.classification.anti_cheat
            ));
        }
    }

    let mut applied_hijack_fw = false;
    if channel_id == "p2p-vlan-hijack" {
        let snapshot = fetch_sdr_relay_snapshot(ticket.appid)
            .await
            .map_err(|e| e.to_string())?;
        apply_sdr_firewall_shield(ticket.appid, &snapshot, None, false)
            .await
            .map_err(|e| e.to_string())?;
        applied_hijack_fw = true;
    }

    let must_preserve_port = rule
        .map(|r| r.network.ports.iter().any(|p| p.must_preserve_port_number))
        .unwrap_or(false);
    let local_bind_port = if must_preserve_port {
        ticket.game_port
    } else {
        input.local_bind_port.unwrap_or(ticket.game_port)
    };
    let req = ConnectRequest {
        role: "client".into(),
        proxy_name: ticket.frp_proxy_name.clone(),
        secret_key: ticket.frp_secret_key.clone(),
        target_port: ticket.game_port,
        local_bind_port,
        extra_ports: ticket.extra_ports.clone(),
        enable_broadcast: ticket.enable_broadcast,
        relay_node: node.clone(),
        remote_ipv6: ticket.host_ipv6.clone(),
        easytier_network_name: ticket.easytier_network_name.clone(),
        easytier_network_secret: ticket.easytier_network_secret.clone(),
        frpc_path: Some(settings.frpc_path.clone()),
        easytier_path: Some(settings.easytier_path.clone()),
    };

    let endpoint = if let (Some(mh), Some(mp)) = (&ticket.manual_host, ticket.manual_port) {
        if channel_id.starts_with("manual-") || channel_id.starts_with("cfrp-") {
            ResolvedEndpoint {
                channel_id: channel_id.clone(),
                local_or_remote_host: mh.clone(),
                port: mp,
                extra_ports: ticket.extra_ports.clone(),
                detail: ticket.manual_note.clone().unwrap_or_else(|| {
                    format!(
                        "房主下发外部直连通道 ({}) -> {mh}:{mp}",
                        ticket.manual_protocol.as_deref().unwrap_or("UDP/TCP")
                    )
                }),
            }
        } else {
            match state.connect_channel(&channel_id, &req, &settings).await {
                Ok(ep) => ep,
                Err(e) => {
                    if applied_hijack_fw {
                        let _ = rollback_sdr_firewall_shield().await;
                    }
                    return Err(e);
                }
            }
        }
    } else {
        match state.connect_channel(&channel_id, &req, &settings).await {
            Ok(ep) => ep,
            Err(e) => {
                if applied_hijack_fw {
                    let _ = rollback_sdr_firewall_shield().await;
                }
                return Err(e);
            }
        }
    };

    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("endpoint.host", endpoint.local_or_remote_host.clone());
    vars.insert("endpoint.port", endpoint.port.to_string());
    vars.insert("server.password", ticket.password.clone());

    let join_uri = rule
        .and_then(|r| r.join_experience.uri_template.as_deref())
        .map(|tpl| render_template(tpl, &vars))
        .unwrap_or_else(|| format!("steam://rungameid/{}", ticket.appid));

    let console_cmd = rule
        .and_then(|r| r.join_experience.console_command_template.as_deref())
        .map(|tpl| render_template(tpl, &vars));

    *state.selected_channel_id.lock().await = channel_id;
    *state.in_match_locked.lock().await = true;
    *state.active_role.lock().await = Some("client".into());
    *state.active_appid.lock().await = Some(ticket.appid);
    *state.active_endpoint.lock().await = Some(endpoint.clone());
    *state.active_ticket.lock().await = Some(input.ticket_raw);
    *state.active_join_uri.lock().await = Some(join_uri);
    *state.active_console_cmd.lock().await = console_cmd;
    *state.status_message.lock().await =
        format!("已加入房间「{}」：{}", ticket.room_name, endpoint.detail);

    Ok(state.snapshot_session().await)
}

#[tauri::command]
pub async fn launch_steam_game(uri: String) -> Result<String, String> {
    open_steam_uri(&uri).map_err(|e| e.to_string())?;
    Ok(format!("已调用 Steam 启动：{uri}"))
}

#[tauri::command]
pub async fn stop_session(state: State<'_, AppState>) -> Result<SessionStateView, String> {
    state.stop_all_channels().await;
    state.stop_all_servers().await;
    let (removed_fw, _) = rollback_sdr_firewall_shield().await.unwrap_or((0, 0));

    *state.in_match_locked.lock().await = false;
    *state.active_role.lock().await = None;
    *state.active_appid.lock().await = None;
    *state.active_endpoint.lock().await = None;
    *state.active_ticket.lock().await = None;
    *state.active_join_uri.lock().await = None;
    *state.active_console_cmd.lock().await = None;
    *state.status_message.lock().await = if removed_fw > 0 {
        format!("已安全断开通道、回收全部子进程，并回滚清理 {removed_fw} 条 SDR 防火墙规则")
    } else {
        "已安全断开通道并回收全部子进程".into()
    };

    Ok(state.snapshot_session().await)
}

#[tauri::command]
pub async fn get_session_state(state: State<'_, AppState>) -> Result<SessionStateView, String> {
    Ok(state.snapshot_session().await)
}

#[tauri::command]
pub async fn reload_external_rules(
    state: State<'_, AppState>,
    rules_dir: Option<String>,
) -> Result<usize, String> {
    let dir_pb = rules_dir.map(PathBuf::from);
    let loaded = load_rules(dir_pb.as_deref());
    let count = loaded.len();
    *state.rules.lock().await = loaded;
    Ok(count)
}

// ============================================================================
// Steam P2P Channel Hijack (Force Direct + EasyTier Virtual LAN) & Rollback
// ============================================================================

#[tauri::command]
pub async fn fetch_sdr_relays(appid: Option<u32>) -> Result<SdrRelaySnapshot, String> {
    fetch_sdr_relay_snapshot(appid.unwrap_or(0))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_hijack_status() -> Result<HijackStatus, String> {
    Ok(inspect_hijack_status().await)
}

#[tauri::command]
pub async fn enable_p2p_hijack(
    state: State<'_, AppState>,
    input: EnableP2pHijackInput,
) -> Result<HijackSessionResponse, String> {
    let rules = state.rules.lock().await.clone();
    if let Some(rule) = rules.iter().find(|r| r.meta.appid == input.appid) {
        if rule.classification.anti_cheat != "none" {
            return Err(format!(
                "反作弊红线：《{}》启用了 {}，禁止使用 P2P 通道劫持。",
                rule.meta.name_zh, rule.classification.anti_cheat
            ));
        }
        if rule.classification.multiplayer_mode == "official_server_only" {
            return Err(format!(
                "《{}》为强制官方服务器联机，无法通过屏蔽 SDR 劫持至虚拟局域网。",
                rule.meta.name_zh
            ));
        }
    }

    state.stop_all_channels().await;
    state.stop_all_servers().await;
    let settings = state.settings.lock().await.clone();

    let mut fw_note = String::from("未启用防火墙屏蔽（仅拉起 EasyTier 虚拟局域网）");
    if input.enable_firewall_block {
        let snapshot = fetch_sdr_relay_snapshot(input.appid)
            .await
            .map_err(|e| e.to_string())?;
        let journal = apply_sdr_firewall_shield(
            input.appid,
            &snapshot,
            input.game_exe_path.as_deref(),
            input.block_legacy_ports,
        )
        .await
        .map_err(|e| e.to_string())?;
        fw_note = format!(
            "已添加 {} 条可回滚防火墙规则（屏蔽 {} 个官方 SDR 中继 IP UDP 27015-27200，保留 Steam CM 信令）",
            journal.rule_names.len(),
            journal.blocked_ip_count
        );
    }

    let suffix = generate_random_token(6);
    let net_name = input
        .easytier_network_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("sr-hijack-{}-{suffix}", input.appid));
    let net_secret = input
        .easytier_network_secret
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| generate_random_token(16));
    let role = if input.role == "client" {
        "client".to_string()
    } else {
        "host".to_string()
    };
    let channel_id = if input.enable_firewall_block {
        "p2p-vlan-hijack".to_string()
    } else {
        "vlan-easytier".to_string()
    };

    let req = ConnectRequest {
        role: role.clone(),
        proxy_name: net_name.clone(),
        secret_key: net_secret.clone(),
        target_port: 0,
        local_bind_port: 0,
        extra_ports: Vec::new(),
        enable_broadcast: false,
        relay_node: settings.relay_node.clone(),
        remote_ipv6: None,
        easytier_network_name: Some(net_name.clone()),
        easytier_network_secret: Some(net_secret.clone()),
        frpc_path: Some(settings.frpc_path.clone()),
        easytier_path: Some(settings.easytier_path.clone()),
    };

    let endpoint = match state.connect_channel(&channel_id, &req, &settings).await {
        Ok(ep) => ep,
        Err(e) => {
            if input.enable_firewall_block {
                let _ = rollback_sdr_firewall_shield().await;
            }
            return Err(format!(
                "EasyTier 虚拟网卡拉起失败，已自动回滚全部防火墙规则：{e}"
            ));
        }
    };

    let ticket = RoomTicket {
        version: 1,
        appid: input.appid,
        room_name: if input.room_name.trim().is_empty() {
            format!("P2P 虚拟局域网劫持 ({})", input.appid)
        } else {
            input.room_name.clone()
        },
        password: String::new(),
        game_port: 0,
        extra_ports: Vec::new(),
        enable_broadcast: false,
        frp_server_addr: String::new(),
        frp_server_port: 0,
        frp_auth_token: String::new(),
        frp_proxy_name: net_name.clone(),
        frp_secret_key: net_secret.clone(),
        host_ipv6: None,
        host_ipv6_probe_port: None,
        easytier_network_name: Some(net_name),
        easytier_network_secret: Some(net_secret),
        preferred_channel: channel_id.clone(),
        manual_host: None,
        manual_port: None,
        manual_protocol: None,
        manual_note: None,
    };
    let encoded_ticket = encode_ticket(&ticket).map_err(|e| e.to_string())?;

    *state.selected_channel_id.lock().await = channel_id;
    *state.in_match_locked.lock().await = true;
    *state.active_role.lock().await = Some(role);
    *state.active_appid.lock().await = Some(input.appid);
    *state.active_endpoint.lock().await = Some(endpoint.clone());
    *state.active_ticket.lock().await = Some(encoded_ticket);
    *state.active_join_uri.lock().await = Some(format!("steam://rungameid/{}", input.appid));
    *state.active_console_cmd.lock().await = None;
    *state.status_message.lock().await = format!("{fw_note}；{}", endpoint.detail);

    let session = state.snapshot_session().await;
    let hijack = inspect_hijack_status().await;
    Ok(HijackSessionResponse { session, hijack })
}

#[tauri::command]
pub async fn rollback_p2p_hijack(
    state: State<'_, AppState>,
) -> Result<HijackSessionResponse, String> {
    state.stop_all_channels().await;
    let (removed, remaining) = rollback_sdr_firewall_shield()
        .await
        .map_err(|e| e.to_string())?;

    *state.in_match_locked.lock().await = false;
    *state.active_role.lock().await = None;
    *state.active_appid.lock().await = None;
    *state.active_endpoint.lock().await = None;
    *state.active_ticket.lock().await = None;
    *state.active_join_uri.lock().await = None;
    *state.active_console_cmd.lock().await = None;
    *state.status_message.lock().await = if remaining == 0 {
        format!("已一键回滚：清除 {removed} 条 SDR 防火墙规则、停止 EasyTier 虚拟网卡，已恢复 Steam 官方默认路由")
    } else {
        format!("回滚部分完成：已清除 {removed} 条，仍余 {remaining} 条规则（请以管理员身份重试回滚）")
    };

    let session = state.snapshot_session().await;
    let hijack = inspect_hijack_status().await;
    Ok(HijackSessionResponse { session, hijack })
}
