//! Declarative `rule.v1` loader, semantic validator, and safe template renderer.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub const BUILTIN_RULE_ROR2: &str = include_str!("../../../../rules/games/632360-risk-of-rain-2.toml");
pub const BUILTIN_RULE_DST: &str = include_str!("../../../../rules/games/322330-dont-starve-together.toml");
pub const BUILTIN_RULE_CS2: &str = include_str!("../../../../rules/games/730-counter-strike-2.toml");
pub const BUILTIN_RULE_VALHEIM: &str = include_str!("../../../../rules/games/892970-valheim.toml");
pub const BUILTIN_RULE_TERRARIA: &str = include_str!("../../../../rules/games/105600-terraria.toml");
pub const BUILTIN_RULE_STARDEW: &str = include_str!("../../../../rules/games/413150-stardew-valley.toml");
pub const BUILTIN_RULE_FACTORIO: &str = include_str!("../../../../rules/games/427520-factorio.toml");
pub const BUILTIN_RULE_BAROTRAUMA: &str = include_str!("../../../../rules/games/602960-barotrauma.toml");
pub const BUILTIN_RULE_DRG: &str = include_str!("../../../../rules/games/548430-deep-rock-galactic.toml");
pub const BUILTIN_RULE_LETHAL: &str = include_str!("../../../../rules/games/1966720-lethal-company.toml");
pub const BUILTIN_RULE_REPO: &str = include_str!("../../../../rules/games/3241660-repo.toml");
pub const BUILTIN_RULE_L4D2: &str = include_str!("../../../../rules/games/550-left-4-dead-2.toml");
pub const BUILTIN_RULE_UNTURNED: &str = include_str!("../../../../rules/games/304930-unturned.toml");
#[allow(dead_code)]
pub const BUILTIN_ROR2_SERVER_CFG: &str = include_str!("../../../../rules/templates/ror2/server.cfg.tmpl");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameRule {
    pub meta: RuleMeta,
    pub classification: RuleClassification,
    pub network: RuleNetwork,
    pub channels: RuleChannels,
    pub deployment: RuleDeployment,
    pub join_experience: RuleJoinExperience,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleMeta {
    pub schema_version: u32,
    pub appid: u32,
    pub slug: String,
    pub name_zh: String,
    pub name_en: String,
    pub updated_at: String,
    pub maintainers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleClassification {
    pub support_tier: String,
    pub multiplayer_mode: String,
    pub anti_cheat: String,
    pub anti_cheat_policy: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RulePort {
    pub name: String,
    pub protocol: String,
    pub default_port: u16,
    pub required: bool,
    pub must_preserve_port_number: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleNetwork {
    pub protocols: Vec<String>,
    pub ipv6_native: bool,
    pub lan_broadcast_port: Option<u16>,
    pub bypass_sdr_args: Option<String>,
    pub ports: Vec<RulePort>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleChannels {
    pub supported: Vec<String>,
    pub recommended_order: Vec<String>,
    pub frp_modes: Vec<String>,
    pub vlan_requires_broadcast: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequiredToken {
    pub id: String,
    pub name_zh: String,
    pub help_url: String,
    pub required_when: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleDeployment {
    pub has_official_ds: bool,
    pub ds_appid: Option<u32>,
    pub steamcmd_anonymous: Option<bool>,
    pub host_targets: Vec<String>,
    pub min_ram_mb: Option<u32>,
    pub min_disk_gb: Option<u32>,
    pub reuse_scripts_from: Option<String>,
    pub config_files: Option<Vec<String>>,
    pub start_template: Option<String>,
    pub save_dir_template: Option<String>,
    pub required_tokens: Option<Vec<RequiredToken>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleJoinExperience {
    pub method: String,
    pub uri_template: Option<String>,
    pub launch_args_template: Option<String>,
    pub console_command_template: Option<String>,
    pub pre_join_checks: Option<Vec<String>>,
    pub friend_steps_zh: Vec<String>,
}

pub fn validate_rule_semantics(rule: &GameRule) -> Result<()> {
    if rule.meta.schema_version != 1 {
        return Err(anyhow!("unsupported schema_version: {}", rule.meta.schema_version));
    }
    if matches!(
        rule.classification.anti_cheat.as_str(),
        "vac" | "eac" | "battleye"
    ) && rule.classification.anti_cheat_policy == "no_modification"
    {
        return Err(anyhow!(
            "anti-cheat game {} must enforce strict_no_injection_no_divert or official_only",
            rule.meta.appid
        ));
    }
    if rule.channels.frp_modes.iter().any(|m| m == "xtcp")
        && !rule.network.protocols.iter().any(|p| p == "tcp")
    {
        return Err(anyhow!(
            "game {} uses xtcp on UDP-only protocol",
            rule.meta.appid
        ));
    }
    if matches!(
        rule.classification.multiplayer_mode.as_str(),
        "steam_p2p_only" | "official_server_only"
    ) && rule
        .channels
        .supported
        .iter()
        .any(|c| c != "official_fallback")
    {
        return Err(anyhow!(
            "game {} is {} and cannot advertise non-official channels",
            rule.meta.appid,
            rule.classification.multiplayer_mode
        ));
    }
    if (rule.classification.multiplayer_mode == "steam_p2p_hijack_experimental"
        || rule.channels.supported.iter().any(|c| c == "p2p_vlan_hijack"))
        && rule.classification.anti_cheat != "none"
    {
        return Err(anyhow!(
            "anti-cheat game {} cannot enable p2p_vlan_hijack",
            rule.meta.appid
        ));
    }
    if rule.classification.anti_cheat_policy == "official_only"
        && (rule.classification.support_tier != "official_only"
            || rule
                .channels
                .supported
                .iter()
                .any(|c| c != "official_fallback"))
    {
        return Err(anyhow!(
            "game {} has anti_cheat_policy='official_only' and must only allow official_fallback",
            rule.meta.appid
        ));
    }
    if rule.classification.multiplayer_mode == "steam_p2p_hijack_experimental"
        && rule.classification.support_tier != "partial"
    {
        return Err(anyhow!(
            "game {} uses steam_p2p_hijack_experimental and must declare support_tier = 'partial'",
            rule.meta.appid
        ));
    }
    Ok(())
}

/// Load built-in rules and overlay any valid `.toml` rules found in optional external dir.
pub fn load_rules(external_dir: Option<&Path>) -> Vec<GameRule> {
    let mut map: HashMap<u32, GameRule> = HashMap::new();

    for raw in [
        BUILTIN_RULE_ROR2,
        BUILTIN_RULE_DST,
        BUILTIN_RULE_CS2,
        BUILTIN_RULE_VALHEIM,
        BUILTIN_RULE_TERRARIA,
        BUILTIN_RULE_STARDEW,
        BUILTIN_RULE_FACTORIO,
        BUILTIN_RULE_BAROTRAUMA,
        BUILTIN_RULE_DRG,
        BUILTIN_RULE_LETHAL,
        BUILTIN_RULE_REPO,
        BUILTIN_RULE_L4D2,
        BUILTIN_RULE_UNTURNED,
    ] {
        if let Ok(rule) = toml::from_str::<GameRule>(raw) {
            if validate_rule_semantics(&rule).is_ok() {
                map.insert(rule.meta.appid, rule);
            }
        }
    }

    if let Some(dir) = external_dir {
        if dir.is_dir() {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|s| s.to_str()) == Some("toml") {
                        if let Ok(raw) = fs::read_to_string(&p) {
                            if let Ok(rule) = toml::from_str::<GameRule>(&raw) {
                                if validate_rule_semantics(&rule).is_ok() {
                                    map.insert(rule.meta.appid, rule);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut list: Vec<GameRule> = map.into_values().collect();
    list.sort_by_key(|r| r.meta.appid);
    list
}

/// Safe template variable substitution (strips shell-breaking newlines/control chars).
pub fn render_template(template: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = template.to_string();
    for (k, v) in vars {
        let sanitized: String = v
            .chars()
            .filter(|c| !c.is_control() && *c != '\r' && *c != '\n')
            .collect();
        out = out.replace(&format!("{{{{{k}}}}}"), &sanitized);
    }
    out
}
