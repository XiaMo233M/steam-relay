//! Read-only Steam library scanner (`libraryfolders.vdf` + `appmanifest_*.acf`).
//! Never modifies Steam files, never reads Steam memory, never touches anti-cheat.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledSteamGame {
    pub appid: u32,
    pub name: String,
    pub install_dir: String,
    pub library_path: String,
    pub full_install_path: String,
    pub size_on_disk: u64,
    pub last_played: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteamScanResult {
    pub steam_root: Option<String>,
    pub libraries: Vec<String>,
    pub installed_games: Vec<InstalledSteamGame>,
    pub warnings: Vec<String>,
}

/// Detect Steam root installation path from Windows Registry + common fallback drives.
pub fn detect_steam_roots(extra_paths: &[String]) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_if_exists = |p: PathBuf| {
        if p.exists() {
            let norm = p.to_string_lossy().to_lowercase();
            if seen.insert(norm) {
                roots.push(p);
            }
        }
    };

    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        use winreg::RegKey;

        if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam") {
            if let Ok(path) = key.get_value::<String, _>("SteamPath") {
                push_if_exists(PathBuf::from(path.replace('/', "\\")));
            }
        }
        if let Ok(key) =
            RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\WOW6432Node\\Valve\\Steam")
        {
            if let Ok(path) = key.get_value::<String, _>("InstallPath") {
                push_if_exists(PathBuf::from(path));
            }
        }
    }

    for custom in extra_paths {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            push_if_exists(PathBuf::from(trimmed));
        }
    }

    // Common Windows Steam root & library fallbacks
    for candidate in [
        r"D:\steam",
        r"D:\Steam",
        r"C:\Program Files (x86)\Steam",
        r"C:\Steam",
        r"E:\Steam",
        r"E:\SteamLibrary",
        r"D:\SteamLibrary",
        r"F:\SteamLibrary",
    ] {
        push_if_exists(PathBuf::from(candidate));
    }

    roots
}

/// Parse Valve KeyValues (VDF/ACF) simple key-value pairs & nested `"path"` entries.
fn parse_vdf_library_paths(content: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in content.lines() {
        let tokens = extract_quoted_tokens(line);
        if tokens.len() >= 2 && tokens[0].eq_ignore_ascii_case("path") {
            let unescaped = tokens[1].replace("\\\\", "\\");
            let pb = PathBuf::from(unescaped);
            if pb.exists() {
                paths.push(pb);
            }
        }
    }
    paths
}

fn extract_quoted_tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_quote = false;
    let mut escape = false;
    let mut buf = String::new();

    for ch in line.chars() {
        if escape {
            buf.push(ch);
            escape = false;
            continue;
        }
        if ch == '\\' && in_quote {
            escape = true;
            continue;
        }
        if ch == '"' {
            if in_quote {
                out.push(buf.clone());
                buf.clear();
                in_quote = false;
            } else {
                in_quote = true;
            }
            continue;
        }
        if in_quote {
            buf.push(ch);
        }
    }
    out
}

fn parse_appmanifest(path: &Path, library_root: &Path) -> Option<InstalledSteamGame> {
    let content = fs::read_to_string(path).ok()?;
    let mut appid: Option<u32> = None;
    let mut name = String::new();
    let mut install_dir = String::new();
    let mut size_on_disk: u64 = 0;
    let mut last_played: u64 = 0;
    let mut depth: i32 = 0;

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed == "{" {
            depth += 1;
            continue;
        }
        if trimmed == "}" {
            depth -= 1;
            continue;
        }
        // Only read top-level AppState keys (depth == 1)
        if depth != 1 {
            continue;
        }
        let tokens = extract_quoted_tokens(trimmed);
        if tokens.len() < 2 {
            continue;
        }
        match tokens[0].to_lowercase().as_str() {
            "appid" => appid = tokens[1].parse::<u32>().ok(),
            "name" => name = tokens[1].clone(),
            "installdir" => install_dir = tokens[1].clone(),
            "sizeondisk" => size_on_disk = tokens[1].parse::<u64>().unwrap_or(0),
            "lastplayed" => last_played = tokens[1].parse::<u64>().unwrap_or(0),
            _ => {}
        }
    }

    let appid = appid?;
    // Filter out Steamworks Common Redistributables (228980) unless needed
    if name.is_empty() {
        name = format!("Steam App {appid}");
    }
    let full_install_path = library_root
        .join("steamapps")
        .join("common")
        .join(&install_dir);

    Some(InstalledSteamGame {
        appid,
        name,
        install_dir,
        library_path: library_root.to_string_lossy().to_string(),
        full_install_path: full_install_path.to_string_lossy().to_string(),
        size_on_disk,
        last_played,
    })
}

pub fn scan_steam_libraries(extra_paths: &[String]) -> SteamScanResult {
    let candidate_roots = detect_steam_roots(extra_paths);
    let mut library_dirs: Vec<PathBuf> = Vec::new();
    let mut seen_libs: HashSet<String> = HashSet::new();
    let mut warnings: Vec<String> = Vec::new();

    let mut add_lib = |p: PathBuf| {
        if p.join("steamapps").exists() {
            let key = p.to_string_lossy().to_lowercase();
            if seen_libs.insert(key) {
                library_dirs.push(p);
            }
        }
    };

    let steam_root = candidate_roots
        .iter()
        .find(|p| p.join("steam.exe").exists() || p.join("steamapps").join("libraryfolders.vdf").exists())
        .map(|p| p.to_string_lossy().to_string());

    for root in &candidate_roots {
        add_lib(root.clone());
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        if vdf.exists() {
            match fs::read_to_string(&vdf) {
                Ok(text) => {
                    for lib in parse_vdf_library_paths(&text) {
                        add_lib(lib);
                    }
                }
                Err(e) => warnings.push(format!("无法读取 {}: {}", vdf.display(), e)),
            }
        }
    }

    if library_dirs.is_empty() {
        warnings.push("未自动发现 Steam 库目录，可在设置中手动添加 SteamLibrary 路径。".into());
    }

    let mut games_by_id: BTreeMap<u32, InstalledSteamGame> = BTreeMap::new();

    for lib in &library_dirs {
        let steamapps = lib.join("steamapps");
        if let Ok(entries) = fs::read_dir(&steamapps) {
            for entry in entries.flatten() {
                let p = entry.path();
                let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if fname.starts_with("appmanifest_") && fname.ends_with(".acf") {
                    if let Some(game) = parse_appmanifest(&p, lib) {
                        games_by_id.entry(game.appid).or_insert(game);
                    }
                }
            }
        }
    }

    let mut installed_games: Vec<InstalledSteamGame> = games_by_id.into_values().collect();
    installed_games.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    SteamScanResult {
        steam_root,
        libraries: library_dirs
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect(),
        installed_games,
        warnings,
    }
}
