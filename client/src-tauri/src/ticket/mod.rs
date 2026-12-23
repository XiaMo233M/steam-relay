//! Room Ticket (`SR1-<base64url>`) encoder & decoder for zero-friction friend joining.

use anyhow::{anyhow, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::Rng;
use serde::{Deserialize, Serialize};

pub const TICKET_PREFIX: &str = "SR1-";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomTicket {
    pub version: u8,
    pub appid: u32,
    pub room_name: String,
    pub password: String,
    pub game_port: u16,
    #[serde(default)]
    pub extra_ports: Vec<(String, u16)>,
    #[serde(default)]
    pub enable_broadcast: bool,
    pub frp_server_addr: String,
    pub frp_server_port: u16,
    pub frp_auth_token: String,
    pub frp_proxy_name: String,
    pub frp_secret_key: String,
    pub host_ipv6: Option<String>,
    pub host_ipv6_probe_port: Option<u16>,
    pub easytier_network_name: Option<String>,
    pub easytier_network_secret: Option<String>,
    pub preferred_channel: String,
    #[serde(default)]
    pub manual_host: Option<String>,
    #[serde(default)]
    pub manual_port: Option<u16>,
    #[serde(default)]
    pub manual_protocol: Option<String>,
    #[serde(default)]
    pub manual_note: Option<String>,
}

pub fn encode_ticket(ticket: &RoomTicket) -> Result<String> {
    let json = serde_json::to_vec(ticket)?;
    Ok(format!("{}{}", TICKET_PREFIX, URL_SAFE_NO_PAD.encode(json)))
}

pub fn decode_ticket(raw: &str) -> Result<RoomTicket> {
    let trimmed = raw.trim();
    let payload = trimmed
        .strip_prefix(TICKET_PREFIX)
        .ok_or_else(|| anyhow!("房间码格式无效，应以 `{TICKET_PREFIX}` 开头"))?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|e| anyhow!("房间码 Base64 解码失败: {e}"))?;
    let ticket: RoomTicket =
        serde_json::from_slice(&bytes).map_err(|e| anyhow!("房间码内容解析失败: {e}"))?;
    if ticket.version != 1 {
        return Err(anyhow!("不支持的房间码版本: {}", ticket.version));
    }
    Ok(ticket)
}

pub fn generate_random_token(len: usize) -> String {
    const CHARSET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::thread_rng();
    (0..len)
        .map(|_| {
            let idx = rng.gen_range(0..CHARSET.len());
            CHARSET[idx] as char
        })
        .collect()
}
