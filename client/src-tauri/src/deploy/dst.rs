//! Don't Starve Together Dedicated Server (AppID 343050 / Client 322330) One-Click Wizard.
//! Generates `cluster.ini`, `cluster_token.txt`, `Master/server.ini`, optional `Caves/server.ini`
//! and `Caves/worldgenoverride.lua`, and manages Master + Caves child processes under JobGuard.

use crate::deploy::steamcmd::find_steamcmd_binary;
use crate::process_guard::{attach_child_to_job, JobGuard};
use crate::ticket::generate_random_token;
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

pub const DEFAULT_DST_DS_DIR: &str = r"E:\SteamRelayServers\dst-ds";
pub const DST_DS_APPID: u32 = 343050;
pub const DST_CLIENT_APPID: u32 = 322330;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DstClusterConfig {
    pub ds_dir: String,
    pub cluster_name: String,
    pub room_name: String,
    pub description: String,
    pub password: String,
    pub max_players: u16,
    pub game_mode: String, // "survival" | "endless" | "wilderness"
    pub pvp: bool,
    pub cluster_token: String,
    pub enable_caves: bool,
    pub lan_only_cluster: bool,
    pub master_port: u16,
    pub caves_port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DstDsEnvironment {
    pub ds_dir: String,
    pub ds_exe_exists: bool,
    pub ds_exe_path: String,
    pub steamcmd_found: bool,
    pub steamcmd_path: Option<String>,
    pub default_cluster_root: String,
    pub token_help_url: String,
}

pub fn dst_klei_root() -> PathBuf {
    let profile = std::env::var("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    profile.join("Documents").join("Klei")
}

pub fn dst_cluster_root() -> PathBuf {
    dst_klei_root().join("DoNotStarveTogether")
}

pub fn find_dst_ds_exe(ds_dir: &Path) -> Option<PathBuf> {
    let x64 = ds_dir
        .join("bin64")
        .join("dontstarve_dedicated_server_nullrenderer_x64.exe");
    if x64.is_file() {
        return Some(x64);
    }
    let x86 = ds_dir
        .join("bin")
        .join("dontstarve_dedicated_server_nullrenderer.exe");
    if x86.is_file() {
        return Some(x86);
    }
    None
}

pub fn inspect_dst_ds_env(ds_dir: &str, steamcmd_custom: Option<&str>) -> DstDsEnvironment {
    let dir = if ds_dir.trim().is_empty() {
        DEFAULT_DST_DS_DIR.to_string()
    } else {
        ds_dir.trim().to_string()
    };
    let ds_pb = PathBuf::from(&dir);
    let exe = find_dst_ds_exe(&ds_pb);
    let expected_exe = ds_pb
        .join("bin64")
        .join("dontstarve_dedicated_server_nullrenderer_x64.exe");
    let steamcmd = find_steamcmd_binary(steamcmd_custom);

    DstDsEnvironment {
        ds_dir: dir,
        ds_exe_exists: exe.is_some(),
        ds_exe_path: exe
            .unwrap_or(expected_exe)
            .to_string_lossy()
            .to_string(),
        steamcmd_found: steamcmd.is_some(),
        steamcmd_path: steamcmd.map(|p| p.to_string_lossy().to_string()),
        default_cluster_root: dst_cluster_root().to_string_lossy().to_string(),
        token_help_url: "https://accounts.klei.com/account/game/servers?game=DontStarveTogether"
            .into(),
    }
}

fn sanitize_cluster_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if clean.is_empty() {
        "SteamRelayCluster".into()
    } else {
        clean
    }
}

/// Generate `cluster.ini`, `cluster_token.txt`, `Master/server.ini`, and optional `Caves/` files.
pub fn generate_dst_cluster_files(cfg: &DstClusterConfig) -> Result<(PathBuf, String)> {
    if cfg.enable_caves && cfg.master_port == cfg.caves_port {
        return Err(anyhow!(
            "开启洞穴时 Master 端口 ({}) 与 Caves 端口 ({}) 不能相同，建议使用默认 Master 10999 / Caves 11000。",
            cfg.master_port,
            cfg.caves_port
        ));
    }
    let cluster_name = sanitize_cluster_name(&cfg.cluster_name);
    let cluster_dir = dst_cluster_root().join(&cluster_name);
    let master_dir = cluster_dir.join("Master");
    fs::create_dir_all(&master_dir)
        .with_context(|| format!("无法创建 DST Master 目录 {}", master_dir.display()))?;

    let cluster_key = format!("srkey-{}", generate_random_token(12));
    let game_mode = match cfg.game_mode.as_str() {
        "endless" | "wilderness" | "survival" => cfg.game_mode.as_str(),
        _ => "survival",
    };

    if !cfg.cluster_token.trim().is_empty() {
        fs::write(
            cluster_dir.join("cluster_token.txt"),
            cfg.cluster_token.trim(),
        )?;
    }
    let has_token = cluster_dir.join("cluster_token.txt").is_file();
    let offline_cluster = cfg.lan_only_cluster && !has_token;

    let cluster_ini = format!(
        r#"[GAMEPLAY]
game_mode = {game_mode}
max_players = {max_players}
pvp = {pvp}
pause_when_empty = true

[NETWORK]
lan_only_cluster = {lan_only}
cluster_intention = cooperative
cluster_description = {desc}
cluster_name = {room_name}
offline_cluster = {offline_cluster}
cluster_password = {password}

[MISC]
console_enabled = true

[SHARD]
shard_enabled = {shard_enabled}
bind_ip = 127.0.0.1
master_ip = 127.0.0.1
master_port = 10888
cluster_key = {cluster_key}
"#,
        max_players = cfg.max_players.clamp(1, 16),
        pvp = if cfg.pvp { "true" } else { "false" },
        lan_only = if cfg.lan_only_cluster { "true" } else { "false" },
        offline_cluster = if offline_cluster { "true" } else { "false" },
        desc = cfg.description.replace(['\r', '\n'], " "),
        room_name = cfg.room_name.replace(['\r', '\n'], " "),
        password = cfg.password.replace(['\r', '\n'], ""),
        shard_enabled = if cfg.enable_caves { "true" } else { "false" },
    );
    fs::write(cluster_dir.join("cluster.ini"), &cluster_ini)?;

    let master_ini = format!(
        r#"[NETWORK]
server_port = {master_port}

[SHARD]
is_master = true

[STEAM]
master_server_port = 27016
authentication_port = 8766

[ACCOUNT]
encode_user_path = true
"#,
        master_port = cfg.master_port
    );
    fs::write(master_dir.join("server.ini"), &master_ini)?;

    let mut summary = format!(
        "# 集群目录: {}\n\n## cluster.ini\n{}\n## Master/server.ini\n{}",
        cluster_dir.display(),
        cluster_ini,
        master_ini
    );

    if cfg.enable_caves {
        let caves_dir = cluster_dir.join("Caves");
        fs::create_dir_all(&caves_dir)
            .with_context(|| format!("无法创建 DST Caves 目录 {}", caves_dir.display()))?;
        let caves_ini = format!(
            r#"[NETWORK]
server_port = {caves_port}

[SHARD]
is_master = false
name = Caves
id = 2

[STEAM]
master_server_port = 27017
authentication_port = 8767

[ACCOUNT]
encode_user_path = true
"#,
            caves_port = cfg.caves_port
        );
        fs::write(caves_dir.join("server.ini"), &caves_ini)?;

        let cave_override = caves_dir.join("worldgenoverride.lua");
        if !cave_override.exists() {
            fs::write(
                &cave_override,
                "return {\n  override_enabled = true,\n  worldgen_preset = \"DST_CAVE\",\n  settings_preset = \"DST_CAVE\",\n  preset = \"DST_CAVE\",\n}\n",
            )?;
        }
        summary.push_str(&format!("\n## Caves/server.ini\n{caves_ini}"));
    }

    Ok((cluster_dir, summary))
}

pub struct DstServerHandle {
    master_child: Option<Child>,
    caves_child: Option<Child>,
    pub logs: Arc<Mutex<VecDeque<String>>>,
}

impl DstServerHandle {
    pub fn new() -> Self {
        Self {
            master_child: None,
            caves_child: None,
            logs: Arc::new(Mutex::new(VecDeque::with_capacity(200))),
        }
    }

    fn spawn_shard(
        exe_path: &Path,
        cluster_name: &str,
        shard: &str,
        logs: Arc<Mutex<VecDeque<String>>>,
        job_guard: &Arc<Option<JobGuard>>,
    ) -> Result<Child> {
        let klei_root = dst_klei_root().to_string_lossy().to_string();
        let mut cmd = Command::new(exe_path);
        if let Some(dir) = exe_path.parent() {
            cmd.current_dir(dir);
        }
        cmd.args([
            "-console",
            "-persistent_storage_root",
            &klei_root,
            "-conf_dir",
            "DoNotStarveTogether",
            "-cluster",
            cluster_name,
            "-shard",
            shard,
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
            .with_context(|| format!("启动 DST {shard} 分片失败: {}", exe_path.display()))?;
        attach_child_to_job(job_guard, &child);

        let tag = shard.to_string();
        if let Some(stdout) = child.stdout.take() {
            let l = logs.clone();
            let t = tag.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let mut guard = l.lock().await;
                    if guard.len() >= 200 {
                        guard.pop_front();
                    }
                    guard.push_back(format!("[DST:{t}] {line}"));
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let l = logs;
            let t = tag;
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let mut guard = l.lock().await;
                    if guard.len() >= 200 {
                        guard.pop_front();
                    }
                    guard.push_back(format!("[DST:{t}:err] {line}"));
                }
            });
        }

        Ok(child)
    }

    pub async fn start(
        &mut self,
        cfg: &DstClusterConfig,
        job_guard: &Arc<Option<JobGuard>>,
    ) -> Result<String> {
        self.stop().await?;

        let (cluster_dir, _) = generate_dst_cluster_files(cfg)?;
        let token_path = cluster_dir.join("cluster_token.txt");
        if !cfg.lan_only_cluster && !token_path.is_file() {
            return Err(anyhow!(
                "未填写 Klei cluster_token.txt（已创建配置到 {}）。请从 Klei 官网复制 Token 填入向导，或勾选「仅局域网模式」。",
                cluster_dir.display()
            ));
        }

        let exe_path = find_dst_ds_exe(Path::new(&cfg.ds_dir)).ok_or_else(|| {
            anyhow!(
                "已生成集群配置 {}，但未在 {} 找到 DST 专用服程序。请先点击「一键部署/更新 DST 专用服 (343050)」。",
                cluster_dir.display(),
                cfg.ds_dir
            )
        })?;

        let cluster_name = sanitize_cluster_name(&cfg.cluster_name);
        {
            let mut log_buf = self.logs.lock().await;
            log_buf.clear();
            log_buf.push_back(format!(
                "[steam-relay] 启动 DST 集群 `{cluster_name}` (Master UDP {}{})",
                cfg.master_port,
                if cfg.enable_caves {
                    format!(", Caves UDP {}", cfg.caves_port)
                } else {
                    String::new()
                }
            ));
        }

        let master = Self::spawn_shard(
            &exe_path,
            &cluster_name,
            "Master",
            self.logs.clone(),
            job_guard,
        )?;
        self.master_child = Some(master);

        if cfg.enable_caves {
            let caves = Self::spawn_shard(
                &exe_path,
                &cluster_name,
                "Caves",
                self.logs.clone(),
                job_guard,
            )?;
            self.caves_child = Some(caves);
        }

        Ok(cluster_dir.to_string_lossy().to_string())
    }

    pub fn is_running(&mut self) -> bool {
        let m = self
            .master_child
            .as_mut()
            .map(|c| matches!(c.try_wait(), Ok(None)))
            .unwrap_or(false);
        let cv = self
            .caves_child
            .as_mut()
            .map(|c| matches!(c.try_wait(), Ok(None)))
            .unwrap_or(false);
        m || cv
    }

    pub async fn stop(&mut self) -> Result<()> {
        if let Some(mut c) = self.caves_child.take() {
            let _ = c.kill().await;
            let _ = c.wait().await;
        }
        if let Some(mut m) = self.master_child.take() {
            let _ = m.kill().await;
            let _ = m.wait().await;
        }
        let mut logs = self.logs.lock().await;
        if !logs.is_empty() {
            logs.push_back("[steam-relay] DST 专用服 (Master/Caves) 已停止。".into());
        }
        Ok(())
    }
}
