//! Dedicated Server Orchestrators:
//! - `steamcmd`: automated SteamCMD download + AppID deploy/update with progress & cancel
//! - RoR2 Official Dedicated Server (AppID 1180760)
//! - `dst`: Don't Starve Together Official Dedicated Server (AppID 343050, Master + Caves)
//! - `cs2`: Counter-Strike 2 Dedicated Server (AppID 730, reusing `cs-lan-relay/server`)

pub mod cs2;
pub mod dst;
pub mod steamcmd;

use crate::deploy::steamcmd::find_steamcmd_binary;
use crate::process_guard::{attach_child_to_job, JobGuard};
use crate::rules::{render_template, BUILTIN_ROR2_SERVER_CFG};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

pub const DEFAULT_ROR2_DS_DIR: &str = r"E:\SteamRelayServers\ror2-ds";
pub const ROR2_DS_APPID: u32 = 1180760;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ror2DsConfig {
    pub ds_dir: String,
    pub room_name: String,
    pub password: String,
    pub max_players: u16,
    pub game_port: u16,
    pub query_port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ror2DsEnvironment {
    pub ds_dir: String,
    pub ds_exe_exists: bool,
    pub ds_exe_path: String,
    pub steamcmd_found: bool,
    pub steamcmd_path: Option<String>,
    pub install_command: String,
    pub config_path: String,
}

pub fn find_steamcmd(custom_path: Option<&str>) -> Option<PathBuf> {
    find_steamcmd_binary(custom_path)
}

pub fn inspect_ror2_ds_env(ds_dir: &str, steamcmd_custom: Option<&str>) -> Ror2DsEnvironment {
    let dir = if ds_dir.trim().is_empty() {
        DEFAULT_ROR2_DS_DIR.to_string()
    } else {
        ds_dir.trim().to_string()
    };
    let ds_path = PathBuf::from(&dir);
    let exe_path = ds_path.join("Risk of Rain 2.exe");
    let cfg_path = ds_path
        .join("Risk of Rain 2_Data")
        .join("Config")
        .join("server.cfg");
    let steamcmd = find_steamcmd(steamcmd_custom);
    let steamcmd_cmd = steamcmd
        .as_ref()
        .map(|p| format!("\"{}\"", p.display()))
        .unwrap_or_else(|| "steamcmd.exe".into());

    Ror2DsEnvironment {
        ds_dir: dir.clone(),
        ds_exe_exists: exe_path.is_file(),
        ds_exe_path: exe_path.to_string_lossy().to_string(),
        steamcmd_found: steamcmd.is_some(),
        steamcmd_path: steamcmd.map(|p| p.to_string_lossy().to_string()),
        install_command: format!(
            "{steamcmd_cmd} +force_install_dir \"{dir}\" +login anonymous +app_update {ROR2_DS_APPID} validate +quit"
        ),
        config_path: cfg_path.to_string_lossy().to_string(),
    }
}

#[allow(dead_code)]
pub fn generate_ror2_server_cfg(cfg: &Ror2DsConfig) -> Result<(PathBuf, String)> {
    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("server.name", cfg.room_name.clone());
    vars.insert("server.max_players", cfg.max_players.clamp(1, 16).to_string());
    vars.insert("server.password", cfg.password.clone());
    vars.insert("server.port", cfg.game_port.to_string());
    vars.insert("server.query_port", cfg.query_port.to_string());

    let content = render_template(BUILTIN_ROR2_SERVER_CFG, &vars);
    let cfg_dir = Path::new(&cfg.ds_dir)
        .join("Risk of Rain 2_Data")
        .join("Config");
    fs::create_dir_all(&cfg_dir)
        .with_context(|| format!("无法创建配置目录 {}", cfg_dir.display()))?;
    let cfg_file = cfg_dir.join("server.cfg");
    fs::write(&cfg_file, &content)
        .with_context(|| format!("无法写入 {}", cfg_file.display()))?;
    Ok((cfg_file, content))
}

#[allow(dead_code)]
pub struct Ror2ServerHandle {
    child: Option<Child>,
    pub logs: Arc<Mutex<VecDeque<String>>>,
    pub config_path: Option<String>,
}

#[allow(dead_code)]
impl Ror2ServerHandle {
    pub fn new() -> Self {
        Self {
            child: None,
            logs: Arc::new(Mutex::new(VecDeque::with_capacity(200))),
            config_path: None,
        }
    }

    pub async fn start(
        &mut self,
        cfg: &Ror2DsConfig,
        job_guard: &Arc<Option<JobGuard>>,
    ) -> Result<String> {
        self.stop().await?;

        let (cfg_path, _rendered) = generate_ror2_server_cfg(cfg)?;
        self.config_path = Some(cfg_path.to_string_lossy().to_string());

        let exe_path = Path::new(&cfg.ds_dir).join("Risk of Rain 2.exe");
        if !exe_path.is_file() {
            return Err(anyhow!(
                "已生成 {}，但未找到 RoR2 专用服程序 {}。请先用 SteamCMD 安装 AppID 1180760（参见向导中的安装命令）。",
                cfg_path.display(),
                exe_path.display()
            ));
        }

        let mut cmd = Command::new(&exe_path);
        cmd.current_dir(&cfg.ds_dir)
            .args([
                "-batchmode",
                "-nographics",
                "+exec",
                "server.cfg",
            ])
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
            .with_context(|| format!("启动 RoR2 专用服失败: {}", exe_path.display()))?;
        attach_child_to_job(job_guard, &child);

        {
            let mut log_buf = self.logs.lock().await;
            log_buf.clear();
            log_buf.push_back(format!(
                "[steam-relay] 已写入配置 {} 并启动 Risk of Rain 2 专用服 (UDP {})",
                cfg_path.display(),
                cfg.game_port
            ));
        }

        if let Some(stdout) = child.stdout.take() {
            let logs = self.logs.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let mut guard = logs.lock().await;
                    if guard.len() >= 200 {
                        guard.pop_front();
                    }
                    guard.push_back(line);
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let logs = self.logs.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let mut guard = logs.lock().await;
                    if guard.len() >= 200 {
                        guard.pop_front();
                    }
                    guard.push_back(format!("[stderr] {line}"));
                }
            });
        }

        self.child = Some(child);
        Ok(cfg_path.to_string_lossy().to_string())
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(ref mut c) = self.child {
            matches!(c.try_wait(), Ok(None))
        } else {
            false
        }
    }

    pub async fn stop(&mut self) -> Result<()> {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill().await;
            let _ = c.wait().await;
            let mut logs = self.logs.lock().await;
            logs.push_back("[steam-relay] RoR2 专用服已停止。".into());
        }
        Ok(())
    }
}

/// Launch a Steam URI (`steam://rungameid/...`) safely via OS shell.
pub fn open_steam_uri(uri: &str) -> Result<()> {
    if !uri.starts_with("steam://") {
        return Err(anyhow!("安全限制：仅允许启动 steam:// 协议链接"));
    }
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", uri])
            .spawn()
            .with_context(|| format!("启动 Steam URI 失败: {uri}"))?;
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(uri)
            .spawn()
            .with_context(|| format!("启动 Steam URI 失败: {uri}"))?;
    }
    Ok(())
}
