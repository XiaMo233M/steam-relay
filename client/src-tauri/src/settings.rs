//! Local persistent user settings (stored outside repository in OS config dir).

use crate::channels::custom_frpc::CustomFrpcProfile;
use crate::channels::manual::ManualChannelConfig;
use crate::channels::RelayNodeConfig;
use crate::deploy::cs2::{DEFAULT_CS2_DS_DIR, DEFAULT_CS2_SCRIPTS_DIR};
use crate::deploy::dst::DEFAULT_DST_DS_DIR;
use crate::deploy::steamcmd::STEAMCMD_OFFICIAL_URL;
use crate::deploy::DEFAULT_ROR2_DS_DIR;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

fn default_dst_ds_dir() -> String {
    DEFAULT_DST_DS_DIR.into()
}

fn default_cs2_ds_dir() -> String {
    DEFAULT_CS2_DS_DIR.into()
}

fn default_cs2_scripts_dir() -> String {
    DEFAULT_CS2_SCRIPTS_DIR.into()
}

fn default_steamcmd_download_url() -> String {
    STEAMCMD_OFFICIAL_URL.into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub relay_node: RelayNodeConfig,
    pub frpc_path: String,
    #[serde(default)]
    pub frp_mirror_url: String,
    pub easytier_path: String,
    #[serde(default)]
    pub easytier_mirror_url: String,
    pub steamcmd_path: String,
    #[serde(default = "default_steamcmd_download_url")]
    pub steamcmd_download_url: String,
    pub ror2_ds_dir: String,
    #[serde(default = "default_dst_ds_dir")]
    pub dst_ds_dir: String,
    #[serde(default = "default_cs2_ds_dir")]
    pub cs2_ds_dir: String,
    #[serde(default = "default_cs2_scripts_dir")]
    pub cs2_scripts_dir: String,
    pub extra_steam_libraries: Vec<String>,
    pub easytier_relay_peer: String,
    #[serde(default)]
    pub manual_channels: Vec<ManualChannelConfig>,
    #[serde(default)]
    pub custom_frpc_profiles: Vec<CustomFrpcProfile>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            relay_node: RelayNodeConfig::default(),
            frpc_path: String::new(),
            frp_mirror_url: String::new(),
            easytier_path: String::new(),
            easytier_mirror_url: String::new(),
            steamcmd_path: String::new(),
            steamcmd_download_url: STEAMCMD_OFFICIAL_URL.into(),
            ror2_ds_dir: DEFAULT_ROR2_DS_DIR.into(),
            dst_ds_dir: DEFAULT_DST_DS_DIR.into(),
            cs2_ds_dir: DEFAULT_CS2_DS_DIR.into(),
            cs2_scripts_dir: DEFAULT_CS2_SCRIPTS_DIR.into(),
            extra_steam_libraries: vec![r"D:\steam".into(), r"E:\SteamLibrary".into()],
            easytier_relay_peer: String::new(),
            manual_channels: Vec::new(),
            custom_frpc_profiles: Vec::new(),
        }
    }
}

fn settings_file_path() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("steam-relay").join("settings.json")
}

pub fn load_settings() -> AppSettings {
    let path = settings_file_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw) {
            return parsed;
        }
    }
    AppSettings::default()
}

pub fn save_settings(settings: &AppSettings) -> Result<String> {
    let path = settings_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, serde_json::to_string_pretty(settings)?)?;
    Ok(path.to_string_lossy().to_string())
}
