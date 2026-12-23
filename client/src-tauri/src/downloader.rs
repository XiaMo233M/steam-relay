//! Unified file download, pure-Rust FIPS 180-4 SHA-256 verification,
//! ZIP extraction, and cancellable background task tracking for steam-relay.
//! Zero extra Cargo dependencies required (uses Windows built-in curl.exe & tar.exe).

use crate::process_guard::{attach_child_to_job, JobGuard};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::{watch, Mutex};

/// Application persistent data directory (`%APPDATA%\steam-relay`).
pub fn app_data_dir() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("steam-relay")
}

/// Application managed binaries directory (`%APPDATA%\steam-relay\bin`).
pub fn app_bin_dir() -> PathBuf {
    app_data_dir().join("bin")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskProgress {
    pub task_id: String,
    pub kind: String,
    pub stage: String,
    pub percent: f32,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub message: String,
    pub logs: Vec<String>,
    pub error: Option<String>,
    pub fallback_hint: Option<String>,
    pub result_path: Option<String>,
    pub done: bool,
}

pub struct TaskManager {
    tasks: Mutex<HashMap<String, TaskProgress>>,
    cancels: Mutex<HashMap<String, (Arc<AtomicBool>, watch::Sender<bool>)>>,
}

impl TaskManager {
    pub fn new() -> Self {
        Self {
            tasks: Mutex::new(HashMap::new()),
            cancels: Mutex::new(HashMap::new()),
        }
    }

    pub async fn create_task(
        &self,
        task_id: String,
        kind: &str,
        initial_message: &str,
    ) -> (Arc<AtomicBool>, watch::Receiver<bool>) {
        let progress = TaskProgress {
            task_id: task_id.clone(),
            kind: kind.to_string(),
            stage: "queued".into(),
            percent: 0.0,
            downloaded_bytes: 0,
            total_bytes: 0,
            message: initial_message.into(),
            logs: vec![format!("[steam-relay] {initial_message}")],
            error: None,
            fallback_hint: None,
            result_path: None,
            done: false,
        };
        self.tasks.lock().await.insert(task_id.clone(), progress);

        let flag = Arc::new(AtomicBool::new(false));
        let (tx, rx) = watch::channel(false);
        self.cancels
            .lock()
            .await
            .insert(task_id, (flag.clone(), tx));
        (flag, rx)
    }

    pub async fn get_task(&self, task_id: &str) -> Option<TaskProgress> {
        self.tasks.lock().await.get(task_id).cloned()
    }

    pub async fn list_tasks(&self) -> Vec<TaskProgress> {
        let map = self.tasks.lock().await;
        map.values().cloned().collect()
    }

    pub async fn update<F>(&self, task_id: &str, updater: F)
    where
        F: FnOnce(&mut TaskProgress),
    {
        if let Some(t) = self.tasks.lock().await.get_mut(task_id) {
            updater(t);
        }
    }

    pub async fn push_log(&self, task_id: &str, line: String) {
        if let Some(t) = self.tasks.lock().await.get_mut(task_id) {
            if t.logs.len() >= 200 {
                t.logs.remove(0);
            }
            t.logs.push(line);
        }
    }

    pub async fn mark_completed(&self, task_id: &str, message: String, result_path: Option<String>) {
        self.update(task_id, |t| {
            t.stage = "completed".into();
            t.percent = 100.0;
            t.message = message.clone();
            t.result_path = result_path;
            t.done = true;
            if t.logs.len() >= 200 {
                t.logs.remove(0);
            }
            t.logs.push(format!("[完成] {message}"));
        })
        .await;
        self.cancels.lock().await.remove(task_id);
    }

    pub async fn mark_cancelled(&self, task_id: &str, message: String) {
        self.update(task_id, |t| {
            t.stage = "cancelled".into();
            t.message = message.clone();
            t.done = true;
            if t.logs.len() >= 200 {
                t.logs.remove(0);
            }
            t.logs.push(format!("[已取消] {message}"));
        })
        .await;
        self.cancels.lock().await.remove(task_id);
    }

    pub async fn mark_failed(&self, task_id: &str, error: String, fallback_hint: Option<String>) {
        self.update(task_id, |t| {
            t.stage = "failed".into();
            t.message = error.clone();
            t.error = Some(error.clone());
            t.fallback_hint = fallback_hint;
            t.done = true;
            if t.logs.len() >= 200 {
                t.logs.remove(0);
            }
            t.logs.push(format!("[失败] {error}"));
        })
        .await;
        self.cancels.lock().await.remove(task_id);
    }

    pub async fn cancel_task(&self, task_id: &str) -> bool {
        if let Some((flag, tx)) = self.cancels.lock().await.get(task_id) {
            flag.store(true, Ordering::SeqCst);
            let _ = tx.send(true);
            true
        } else {
            false
        }
    }
}

/// Build ordered candidate download URLs from user mirror config + default mirrors + official URL.
pub fn build_candidate_urls(
    configured: &str,
    official_url: &str,
    default_mirror_prefixes: &[&str],
) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        if trimmed.contains("{url}") {
            urls.push(trimmed.replace("{url}", official_url));
        } else if trimmed.ends_with(".zip")
            || trimmed.ends_with(".exe")
            || trimmed.ends_with(".tar.gz")
            || trimmed.ends_with(".7z")
        {
            urls.push(trimmed.to_string());
        } else {
            let prefix = trimmed.trim_end_matches('/');
            urls.push(format!("{prefix}/{official_url}"));
        }
    }

    for prefix in default_mirror_prefixes {
        let p = prefix.trim_end_matches('/');
        let candidate = format!("{p}/{official_url}");
        if !urls.contains(&candidate) {
            urls.push(candidate);
        }
    }

    if !urls.iter().any(|u| u == official_url) {
        urls.push(official_url.to_string());
    }
    urls
}

/// Best-effort Content-Length probe using `curl.exe -fsSLI`.
async fn probe_content_length(url: &str) -> u64 {
    let mut cmd = Command::new("curl.exe");
    cmd.args([
        "-fsSLI",
        "--connect-timeout",
        "8",
        "--max-time",
        "12",
        url,
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    if let Ok(out) = cmd.output().await {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut last_len = 0u64;
            for line in text.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("content-length") {
                        if let Ok(n) = v.trim().parse::<u64>() {
                            last_len = n;
                        }
                    }
                }
            }
            return last_len;
        }
    }
    0
}

/// Download file trying candidate URLs in sequence, updating TaskManager progress and supporting cancel.
pub async fn download_with_fallback(
    urls: &[String],
    dest_file: &Path,
    expected_sha256: Option<&str>,
    task_id: &str,
    tasks: &Arc<TaskManager>,
    cancel_flag: &Arc<AtomicBool>,
    cancel_rx: &mut watch::Receiver<bool>,
    job_guard: &Arc<Option<JobGuard>>,
) -> Result<String> {
    if let Some(parent) = dest_file.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("无法创建目录 {}", parent.display()))?;
    }

    let part_path = dest_file.with_extension("part");
    let mut last_err = String::from("无可用下载地址");

    for (idx, url) in urls.iter().enumerate() {
        if cancel_flag.load(Ordering::SeqCst) {
            let _ = fs::remove_file(&part_path);
            return Err(anyhow!("CANCELLED"));
        }

        let _ = fs::remove_file(&part_path);
        tasks
            .update(task_id, |t| {
                t.stage = "downloading".into();
                t.downloaded_bytes = 0;
                t.total_bytes = 0;
                t.percent = 0.0;
                t.message = format!("正在尝试下载源 ({}/{})...", idx + 1, urls.len());
            })
            .await;
        tasks
            .push_log(task_id, format!("[下载] 尝试地址: {url}"))
            .await;

        let total_bytes = probe_content_length(url).await;
        if total_bytes > 0 {
            tasks
                .update(task_id, |t| {
                    t.total_bytes = total_bytes;
                })
                .await;
        }

        let mut cmd = Command::new("curl.exe");
        cmd.args([
            "-fSL",
            "--connect-timeout",
            "15",
            "--max-time",
            "600",
            "--retry",
            "1",
            "-o",
        ])
        .arg(&part_path)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                last_err = format!("启动 curl.exe 失败: {e}");
                tasks.push_log(task_id, format!("[警告] {last_err}")).await;
                continue;
            }
        };
        attach_child_to_job(job_guard, &child);

        // Poll file growth and watch for cancellation
        let mut status_opt = None;
        loop {
            if cancel_flag.load(Ordering::SeqCst) {
                let _ = child.kill().await;
                let _ = child.wait().await;
                let _ = fs::remove_file(&part_path);
                return Err(anyhow!("CANCELLED"));
            }

            if let Ok(meta) = fs::metadata(&part_path) {
                let dl = meta.len();
                let pct = if total_bytes > 0 {
                    ((dl as f64 / total_bytes as f64) * 90.0).min(90.0) as f32
                } else {
                    0.0
                };
                tasks
                    .update(task_id, |t| {
                        t.downloaded_bytes = dl;
                        if total_bytes > 0 {
                            t.percent = pct;
                            t.message = format!(
                                "下载中 {:.1} MB / {:.1} MB",
                                dl as f64 / 1_048_576.0,
                                total_bytes as f64 / 1_048_576.0
                            );
                        } else if dl > 0 {
                            t.message = format!("下载中 {:.1} MB...", dl as f64 / 1_048_576.0);
                        }
                    })
                    .await;
            }

            match child.try_wait() {
                Ok(Some(st)) => {
                    status_opt = Some(st);
                    break;
                }
                Ok(None) => {}
                Err(e) => {
                    last_err = format!("等待下载进程失败: {e}");
                    break;
                }
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        let _ = fs::remove_file(&part_path);
                        return Err(anyhow!("CANCELLED"));
                    }
                }
            }
        }

        let Some(status) = status_opt else {
            let _ = fs::remove_file(&part_path);
            continue;
        };

        if !status.success() {
            last_err = format!("下载失败 (curl exit={status})，地址: {url}");
            tasks.push_log(task_id, format!("[警告] {last_err}")).await;
            let _ = fs::remove_file(&part_path);
            continue;
        }

        // SHA-256 verification
        if let Some(expected) = expected_sha256 {
            tasks
                .update(task_id, |t| {
                    t.stage = "verifying".into();
                    t.percent = 93.0;
                    t.message = "正在进行 SHA-256 完整性校验...".into();
                })
                .await;
            let actual = sha256_file(&part_path)?;
            if !actual.eq_ignore_ascii_case(expected.trim()) {
                last_err = format!(
                    "SHA-256 校验失败！期望 {}，实际 {}（来源：{}）",
                    expected.trim(),
                    actual,
                    url
                );
                tasks.push_log(task_id, format!("[校验失败] {last_err}")).await;
                let _ = fs::remove_file(&part_path);
                continue;
            }
            tasks
                .push_log(task_id, format!("[校验通过] SHA-256 = {actual}"))
                .await;
        }

        if dest_file.exists() {
            let _ = fs::remove_file(dest_file);
        }
        fs::rename(&part_path, dest_file).with_context(|| {
            format!(
                "无法移动下载文件 {} -> {}",
                part_path.display(),
                dest_file.display()
            )
        })?;
        return Ok(url.clone());
    }

    Err(anyhow!("所有下载源均失败：{last_err}"))
}

/// Extract a `.zip` archive into `dest_dir` using built-in `tar.exe` with PowerShell fallback.
pub async fn extract_zip(zip_path: &Path, dest_dir: &Path) -> Result<()> {
    fs::create_dir_all(dest_dir)
        .with_context(|| format!("无法创建解压目标目录 {}", dest_dir.display()))?;

    let mut tar_cmd = Command::new("tar.exe");
    tar_cmd
        .arg("-xf")
        .arg(zip_path)
        .arg("-C")
        .arg(dest_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        tar_cmd.creation_flags(CREATE_NO_WINDOW);
    }

    if let Ok(out) = tar_cmd.output().await {
        if out.status.success() {
            return Ok(());
        }
    }

    // Fallback to PowerShell Expand-Archive
    let zip_s = zip_path.to_string_lossy().replace('\'', "''");
    let dst_s = dest_dir.to_string_lossy().replace('\'', "''");
    let ps_script = format!(
        "Expand-Archive -LiteralPath '{zip_s}' -DestinationPath '{dst_s}' -Force"
    );
    let mut ps_cmd = Command::new("powershell.exe");
    ps_cmd
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_script])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        ps_cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let out = ps_cmd.output().await.context("调用 PowerShell 解压失败")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(anyhow!("解压 ZIP 失败: {}", stderr.trim()));
    }
    Ok(())
}

/// Recursively locate a file by case-insensitive filename under `root`.
pub fn find_file_recursive(root: &Path, target_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(root).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                if name.eq_ignore_ascii_case(target_name) {
                    return Some(path);
                }
            }
        } else if path.is_dir() {
            subdirs.push(path);
        }
    }
    for sub in subdirs {
        if let Some(found) = find_file_recursive(&sub, target_name) {
            return Some(found);
        }
    }
    None
}

// ============================================================================
// Pure-Rust FIPS 180-4 SHA-256 (zero external crate dependency)
// ============================================================================

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bits: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.h, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            Self::compress(&mut self.h, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let total_bits = self.total_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            Self::compress(&mut self.h, &block);
            self.buf = [0u8; 64];
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.h, &block);

        let mut out = String::with_capacity(64);
        for word in self.h {
            out.push_str(&format!("{word:08x}"));
        }
        out
    }
}

/// Compute lowercase hex SHA-256 of a file on disk using streaming 64 KB buffer.
pub fn sha256_file(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("无法打开文件计算校验和: {}", path.display()))?;
    let mut reader = BufReader::with_capacity(65536, file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}
