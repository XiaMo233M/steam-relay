//! Automated SteamCMD provisioning and dedicated server install/update runner
//! (supports RoR2 AppID 1180760, DST AppID 343050, etc.) with real-time progress & cancel.

use crate::downloader::{
    app_bin_dir, build_candidate_urls, download_with_fallback, extract_zip, find_file_recursive,
    TaskManager,
};
use crate::process_guard::{attach_child_to_job, JobGuard};
use anyhow::{anyhow, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

pub const STEAMCMD_OFFICIAL_URL: &str =
    "https://steamcdn-a.akamaihd.net/client/installer/steamcmd.zip";

/// Locate `steamcmd.exe` in custom path, app data dir, or common host directories.
pub fn find_steamcmd_binary(custom_path: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = custom_path {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            let pb = PathBuf::from(trimmed);
            if pb.is_file() {
                return Some(pb);
            }
            if pb.join("steamcmd.exe").is_file() {
                return Some(pb.join("steamcmd.exe"));
            }
        }
    }

    let managed = app_bin_dir().join("steamcmd").join("steamcmd.exe");
    if managed.is_file() {
        return Some(managed);
    }

    for candidate in [
        r"E:\SteamCMD\steamcmd.exe",
        r"E:\SteamRelayServers\steamcmd\steamcmd.exe",
        r"E:\cs2-steamcmd\steamcmd.exe",
        r"E:\APP\steamcmd\steamcmd.exe",
        r"C:\steamcmd\steamcmd.exe",
        r"D:\steamcmd\steamcmd.exe",
    ] {
        let pb = PathBuf::from(candidate);
        if pb.is_file() {
            return Some(pb);
        }
    }

    if let Ok(path_var) = std::env::var("PATH") {
        for dir in path_var.split(';') {
            let full = PathBuf::from(dir).join("steamcmd.exe");
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

pub fn steamcmd_fallback_hint() -> String {
    let target = app_bin_dir().join("steamcmd");
    format!(
        "SteamCMD 自动获取失败回退方案：\n\
         1. 使用浏览器手动下载官方压缩包：{STEAMCMD_OFFICIAL_URL}\n\
         2. 解压 steamcmd.exe 到目录：{}\n\
         3. 或在「中继与环境设置 → SteamCMD 路径」中直接指向你已有的 steamcmd.exe，然后重新点击一键部署。",
        target.display()
    )
}

/// Ensure `steamcmd.exe` exists locally; if missing, download & extract into `%APPDATA%\steam-relay\bin\steamcmd\`.
pub async fn ensure_steamcmd(
    custom_path: Option<&str>,
    configured_download_url: &str,
    task_id: &str,
    tasks: &Arc<TaskManager>,
    cancel_flag: &Arc<AtomicBool>,
    cancel_rx: &mut watch::Receiver<bool>,
    job_guard: &Arc<Option<JobGuard>>,
) -> Result<PathBuf> {
    if let Some(existing) = find_steamcmd_binary(custom_path) {
        tasks
            .push_log(
                task_id,
                format!("[SteamCMD] 已检测到本地 SteamCMD: {}", existing.display()),
            )
            .await;
        return Ok(existing);
    }

    let steamcmd_dir = app_bin_dir().join("steamcmd");
    fs::create_dir_all(&steamcmd_dir)
        .with_context(|| format!("无法创建 SteamCMD 目录 {}", steamcmd_dir.display()))?;

    let zip_path = steamcmd_dir.join("steamcmd.zip");
    let urls = build_candidate_urls(configured_download_url, STEAMCMD_OFFICIAL_URL, &[]);

    tasks
        .update(task_id, |t| {
            t.stage = "downloading".into();
            t.message = "未检测到 SteamCMD，正在自动下载官方 SteamCMD...".into();
        })
        .await;

    download_with_fallback(
        &urls,
        &zip_path,
        None,
        task_id,
        tasks,
        cancel_flag,
        cancel_rx,
        job_guard,
    )
    .await?;

    if cancel_flag.load(Ordering::SeqCst) {
        let _ = fs::remove_file(&zip_path);
        return Err(anyhow!("CANCELLED"));
    }

    tasks
        .update(task_id, |t| {
            t.stage = "extracting".into();
            t.percent = 95.0;
            t.message = "正在解压 SteamCMD...".into();
        })
        .await;

    extract_zip(&zip_path, &steamcmd_dir).await?;
    let _ = fs::remove_file(&zip_path);

    let exe = find_file_recursive(&steamcmd_dir, "steamcmd.exe")
        .ok_or_else(|| anyhow!("解压完成后未在 {} 中找到 steamcmd.exe", steamcmd_dir.display()))?;

    tasks
        .push_log(
            task_id,
            format!("[SteamCMD] 自动准备完成: {}", exe.display()),
        )
        .await;
    Ok(exe)
}

/// Parse SteamCMD progress percentage from lines like:
/// `Update state (0x61) downloading, progress: 42.35 (1234 / 2915)`
pub fn parse_steamcmd_progress(line: &str) -> Option<(String, f32)> {
    let lower = line.to_ascii_lowercase();
    let idx = lower.find("progress:")?;
    let rest = line[idx + "progress:".len()..].trim_start();
    let num_str: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let pct = num_str.parse::<f32>().ok()?.clamp(0.0, 100.0);

    let stage = if lower.contains("verifying") {
        "verifying"
    } else if lower.contains("downloading") {
        "downloading"
    } else if lower.contains("preallocating") || lower.contains("reconfiguring") {
        "installing"
    } else {
        "installing"
    };
    Some((stage.to_string(), pct))
}

/// Run `steamcmd.exe +force_install_dir <dir> +login anonymous +app_update <appid> [validate] +quit`
/// with real-time stdout/stderr log streaming, progress updates, and instant cancel.
pub async fn run_steamcmd_app_update(
    steamcmd_exe: &Path,
    appid: u32,
    install_dir: &str,
    validate: bool,
    expected_rel_exes: &[&str],
    task_id: &str,
    tasks: &Arc<TaskManager>,
    cancel_flag: &Arc<AtomicBool>,
    cancel_rx: &mut watch::Receiver<bool>,
    job_guard: &Arc<Option<JobGuard>>,
) -> Result<PathBuf> {
    let normalized = install_dir.trim().trim_end_matches('\\').to_string();
    if normalized.is_empty() {
        return Err(anyhow!("目标安装目录不能为空"));
    }

    // Safety guard: never overwrite user's main Steam client game directory
    let lower_path = normalized.to_ascii_lowercase();
    if lower_path.contains(r"steamapps\common\") {
        return Err(anyhow!(
            "安全保护：禁止将专用服直接安装/校验到 Steam 客户端目录（{}），请使用独立目录如 E:\\SteamRelayServers\\...",
            normalized
        ));
    }

    let install_pb = PathBuf::from(&normalized);
    fs::create_dir_all(&install_pb)
        .with_context(|| format!("无法创建专用服目录 {}", install_pb.display()))?;

    // SteamCMD may exit on first run after self-updating; allow up to 2 attempts.
    for attempt in 1..=2 {
        if cancel_flag.load(Ordering::SeqCst) {
            return Err(anyhow!("CANCELLED"));
        }

        tasks
            .update(task_id, |t| {
                t.stage = "installing".into();
                if attempt == 1 {
                    t.percent = 5.0;
                    t.message = format!(
                        "正在调用 SteamCMD 下载/更新 AppID {appid} 到 {normalized}..."
                    );
                } else {
                    t.message = format!(
                        "SteamCMD 自更新完成后正在重试下载 AppID {appid}..."
                    );
                }
            })
            .await;

        let mut args: Vec<String> = vec![
            "+force_install_dir".into(),
            normalized.clone(),
            "+login".into(),
            "anonymous".into(),
            "+app_update".into(),
            appid.to_string(),
        ];
        if validate {
            args.push("validate".into());
        }
        args.push("+quit".into());

        tasks
            .push_log(
                task_id,
                format!(
                    "[执行 #{attempt}] \"{}\" {}",
                    steamcmd_exe.display(),
                    args.join(" ")
                ),
            )
            .await;

        let mut cmd = Command::new(steamcmd_exe);
        if let Some(parent) = steamcmd_exe.parent() {
            cmd.current_dir(parent);
        }
        cmd.args(&args)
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
            .with_context(|| format!("启动 SteamCMD 失败: {}", steamcmd_exe.display()))?;
        attach_child_to_job(job_guard, &child);

        let success_seen = Arc::new(AtomicBool::new(false));

        let stdout_task = if let Some(stdout) = child.stdout.take() {
            let tasks_c = tasks.clone();
            let tid = task_id.to_string();
            let success_c = success_seen.clone();
            Some(tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim().to_string();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if trimmed.contains("Success! App") && trimmed.contains("fully installed") {
                        success_c.store(true, Ordering::SeqCst);
                    }
                    if let Some((stage, pct)) = parse_steamcmd_progress(&trimmed) {
                        tasks_c
                            .update(&tid, |t| {
                                t.stage = stage;
                                t.percent = pct.max(t.percent);
                                t.message = format!("SteamCMD (AppID {appid}): {pct:.1}%");
                            })
                            .await;
                    }
                    tasks_c.push_log(&tid, trimmed).await;
                }
            }))
        } else {
            None
        };

        let stderr_task = if let Some(stderr) = child.stderr.take() {
            let tasks_c = tasks.clone();
            let tid = task_id.to_string();
            Some(tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim().to_string();
                    if !trimmed.is_empty() {
                        tasks_c.push_log(&tid, format!("[stderr] {trimmed}")).await;
                    }
                }
            }))
        } else {
            None
        };

        let exit_status = tokio::select! {
            res = child.wait() => res?,
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err(anyhow!("CANCELLED"));
                }
                child.wait().await?
            }
        };

        if let Some(h) = stdout_task {
            let _ = h.await;
        }
        if let Some(h) = stderr_task {
            let _ = h.await;
        }

        if cancel_flag.load(Ordering::SeqCst) {
            return Err(anyhow!("CANCELLED"));
        }

        let exe_ready = expected_rel_exes.is_empty()
            || expected_rel_exes
                .iter()
                .any(|rel| install_pb.join(rel).is_file());

        if (exit_status.success() || success_seen.load(Ordering::SeqCst)) && exe_ready {
            return Ok(install_pb);
        }

        // First run of fresh SteamCMD frequently exits with code 7 after updating itself
        let code = exit_status.code().unwrap_or(-1);
        if attempt == 1 && (code == 7 || code == 0) {
            tasks
                .push_log(
                    task_id,
                    format!("[SteamCMD] 首次运行自更新完成 (exit={code})，自动进行第二次校验下载..."),
                )
                .await;
            continue;
        }

        return Err(anyhow!(
            "SteamCMD 执行未成功 (exit={code})。请查看日志确认网络连通性或目标磁盘剩余空间后重试。"
        ));
    }

    Err(anyhow!("SteamCMD 多次尝试后仍未完成安装"))
}
