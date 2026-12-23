use anyhow::{anyhow, Context, Result};
use clap::{Parser, Subcommand};
use regex::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(name = "rule-validator", version = "0.1.0", about = "Validate and bundle steam-relay rule.v1 TOML files")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Validate all game rule TOML files against schema and security rules
    Check {
        /// Path to rule.v1.schema.json
        #[arg(long, default_value = "rules/schema/rule.v1.schema.json")]
        schema: PathBuf,
        /// Directory containing *.toml game rule files
        #[arg(long, default_value = "rules/games")]
        games_dir: PathBuf,
    },
    /// Validate and bundle all rules into a single JSON file
    Bundle {
        #[arg(long, default_value = "rules/schema/rule.v1.schema.json")]
        schema: PathBuf,
        #[arg(long, default_value = "rules/games")]
        games_dir: PathBuf,
        #[arg(long, default_value = "rules/rules-bundle.json")]
        out: PathBuf,
    },
}

#[derive(Debug)]
struct ValidationReport {
    file: PathBuf,
    appid: Option<u64>,
    slug: Option<String>,
    errors: Vec<String>,
}

fn load_schema(schema_path: &Path) -> Result<jsonschema::Validator> {
    let raw = fs::read_to_string(schema_path)
        .with_context(|| format!("failed to read schema {}", schema_path.display()))?;
    let schema_json: Value = serde_json::from_str(&raw)
        .with_context(|| format!("invalid JSON in schema {}", schema_path.display()))?;
    jsonschema::validator_for(&schema_json).map_err(|e| anyhow!("invalid JSON Schema: {e}"))
}

fn check_forbidden_tokens(haystack: &str, anti_cheat: &str, field_name: &str, errors: &mut Vec<String>) {
    let lower = haystack.to_lowercase();
    let universal_dangerous = ["| iex", "invoke-expression", "; rm -rf", "&& rm ", "powershell -enc"];
    for pat in universal_dangerous {
        if lower.contains(pat) {
            errors.push(format!("security: field `{field_name}` contains forbidden shell pattern `{pat}`"));
        }
    }

    if matches!(anti_cheat, "vac" | "eac" | "battleye") {
        let ac_forbidden = ["windivert", "inject", "dll", "hook", "modify_files", "cheat"];
        for pat in ac_forbidden {
            if lower.contains(pat) {
                errors.push(format!(
                    "anti-cheat redline: `{field_name}` references `{pat}` under anti_cheat=`{anti_cheat}`"
                ));
            }
        }
    }
}

fn render_mock_template(template: &str, field_name: &str, errors: &mut Vec<String>) {
    let mut vars = HashMap::new();
    vars.insert("endpoint.host", "127.0.0.1");
    vars.insert("endpoint.port", "27015");
    vars.insert("server.password", "TestPass123");
    vars.insert("server.name", "TestRoom");
    vars.insert("server.max_players", "4");
    vars.insert("server.port", "27015");
    vars.insert("server.query_port", "27016");
    vars.insert("cluster_name", "Cluster_1");

    let mut rendered = template.to_string();
    for (k, v) in &vars {
        rendered = rendered.replace(&format!("{{{{{k}}}}}"), v);
    }

    let re = Regex::new(r"\{\{[^}]+\}\}").unwrap();
    for m in re.find_iter(&rendered) {
        errors.push(format!(
            "template smoke test failed in `{field_name}`: unresolved placeholder `{}`",
            m.as_str()
        ));
    }
}

fn validate_rule_file(path: &Path, validator: &jsonschema::Validator) -> Result<(ValidationReport, Option<Value>)> {
    let mut report = ValidationReport {
        file: path.to_path_buf(),
        appid: None,
        slug: None,
        errors: Vec::new(),
    };

    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read rule file {}", path.display()))?;
    let toml_val: toml::Value = match toml::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            report.errors.push(format!("TOML parse error: {e}"));
            return Ok((report, None));
        }
    };
    let json_val: Value = serde_json::to_value(&toml_val)?;

    // 1. JSON Schema validation
    for err in validator.iter_errors(&json_val) {
        report.errors.push(format!("schema error at {}: {}", err.instance_path, err));
    }

    // 2. Semantic & red-line checks
    let appid = json_val.pointer("/meta/appid").and_then(|v| v.as_u64());
    let slug = json_val.pointer("/meta/slug").and_then(|v| v.as_str()).map(|s| s.to_string());
    report.appid = appid;
    report.slug = slug.clone();

    if let (Some(id), Some(s)) = (appid, &slug) {
        let expected_name = format!("{id}-{s}.toml");
        let actual_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if actual_name != expected_name {
            report.errors.push(format!(
                "filename mismatch: expected `{expected_name}`, got `{actual_name}`"
            ));
        }
    }

    let anti_cheat = json_val
        .pointer("/classification/anti_cheat")
        .and_then(|v| v.as_str())
        .unwrap_or("none");
    let anti_cheat_policy = json_val
        .pointer("/classification/anti_cheat_policy")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    if matches!(anti_cheat, "vac" | "eac" | "battleye") && anti_cheat_policy == "no_modification" {
        report.errors.push(format!(
            "anti-cheat policy: anti_cheat=`{anti_cheat}` must use `strict_no_injection_no_divert` or `official_only`"
        ));
    }
    if anti_cheat_policy == "official_only" {
        let tier_now = json_val
            .pointer("/classification/support_tier")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let sup_now: Vec<&str> = json_val
            .pointer("/channels/supported")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        if tier_now != "official_only" || sup_now.iter().any(|c| *c != "official_fallback") {
            report.errors.push(
                "anti-cheat official_only policy: must set support_tier=`official_only` and channels.supported=[`official_fallback`]"
                    .into(),
            );
        }
    }

    let protocols: Vec<&str> = json_val
        .pointer("/network/protocols")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    let frp_modes: Vec<&str> = json_val
        .pointer("/channels/frp_modes")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();

    if frp_modes.contains(&"xtcp") && !protocols.contains(&"tcp") {
        report.errors.push(
            "frp protocol mismatch: `xtcp` only supports TCP; UDP-only games must use `sudp`, `udp`, or `vlan_easytier`".into()
        );
    }

    let supported: HashSet<&str> = json_val
        .pointer("/channels/supported")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    if let Some(rec) = json_val.pointer("/channels/recommended_order").and_then(|v| v.as_array()) {
        for item in rec.iter().filter_map(|x| x.as_str()) {
            if !supported.contains(item) {
                report.errors.push(format!(
                    "channels mismatch: recommended_order contains `{item}` which is not in `channels.supported`"
                ));
            }
        }
    }

    let mp_mode = json_val
        .pointer("/classification/multiplayer_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let support_tier = json_val
        .pointer("/classification/support_tier")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if matches!(mp_mode, "steam_p2p_only" | "official_server_only") {
        let non_official: Vec<&&str> = supported
            .iter()
            .filter(|c| **c != "official_fallback")
            .collect();
        if !non_official.is_empty() {
            report.errors.push(format!(
                "honest-channel check: multiplayer_mode=`{mp_mode}` must only list `official_fallback` in channels.supported"
            ));
        }
    }
    if mp_mode == "steam_p2p_hijack_experimental" || supported.contains("p2p_vlan_hijack") {
        if anti_cheat != "none" {
            report.errors.push(format!(
                "anti-cheat redline: p2p_vlan_hijack / steam_p2p_hijack_experimental is forbidden for anti_cheat=`{anti_cheat}`"
            ));
        }
        if mp_mode == "steam_p2p_hijack_experimental" && support_tier != "partial" {
            report.errors.push(format!(
                "honest-tier check: steam_p2p_hijack_experimental must use support_tier=`partial`, got `{support_tier}`"
            ));
        }
        if mp_mode == "steam_p2p_hijack_experimental" {
            let invalid: Vec<&&str> = supported
                .iter()
                .filter(|c| {
                    !matches!(
                        **c,
                        "p2p_vlan_hijack" | "vlan_easytier" | "vlan_wireguard" | "official_fallback"
                    )
                })
                .collect();
            if !invalid.is_empty() {
                report.errors.push(
                    "honest-channel check: steam_p2p_hijack_experimental cannot advertise frp/ipv6 port-forwarding channels"
                        .into(),
                );
            }
        }
    }

    // 3. Template rendering smoke tests & security audit
    for (ptr, label) in [
        ("/deployment/start_template", "deployment.start_template"),
        ("/deployment/save_dir_template", "deployment.save_dir_template"),
        ("/join_experience/uri_template", "join_experience.uri_template"),
        ("/join_experience/launch_args_template", "join_experience.launch_args_template"),
        ("/join_experience/console_command_template", "join_experience.console_command_template"),
    ] {
        if let Some(tpl) = json_val.pointer(ptr).and_then(|v| v.as_str()) {
            check_forbidden_tokens(tpl, anti_cheat, label, &mut report.errors);
            render_mock_template(tpl, label, &mut report.errors);
        }
    }

    Ok((report, Some(json_val)))
}

fn validate_all(schema_path: &Path, games_dir: &Path) -> Result<Vec<Value>> {
    let validator = load_schema(schema_path)?;
    let mut entries: Vec<PathBuf> = fs::read_dir(games_dir)
        .with_context(|| format!("failed to read games dir {}", games_dir.display()))?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("toml"))
        .collect();
    entries.sort();

    if entries.is_empty() {
        return Err(anyhow!("no .toml rule files found in {}", games_dir.display()));
    }

    let mut seen_appids: HashSet<u64> = HashSet::new();
    let mut all_valid = true;
    let mut bundled = Vec::new();

    for path in entries {
        let (mut report, json_opt) = validate_rule_file(&path, &validator)?;
        if let Some(id) = report.appid {
            if !seen_appids.insert(id) {
                report.errors.push(format!("duplicate appid `{id}` across rule files"));
            }
        }
        if report.errors.is_empty() {
            println!(
                "[PASS] {} (appid={}, slug={})",
                report.file.display(),
                report.appid.unwrap_or(0),
                report.slug.as_deref().unwrap_or("")
            );
            if let Some(v) = json_opt {
                bundled.push(v);
            }
        } else {
            all_valid = false;
            eprintln!("[FAIL] {}", report.file.display());
            for err in &report.errors {
                eprintln!("  - {err}");
            }
        }
    }

    if !all_valid {
        return Err(anyhow!("one or more game rules failed validation"));
    }

    Ok(bundled)
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Check { schema, games_dir } => {
            let bundled = validate_all(&schema, &games_dir)?;
            println!("Validated {} rule(s) successfully.", bundled.len());
        }
        Commands::Bundle { schema, games_dir, out } => {
            let bundled = validate_all(&schema, &games_dir)?;
            let bundle_obj = serde_json::json!({
                "schema_version": 1,
                "count": bundled.len(),
                "rules": bundled,
            });
            fs::write(&out, serde_json::to_string_pretty(&bundle_obj)?)?;
            println!("Wrote {} validated rule(s) to {}", bundled.len(), out.display());
        }
    }
    Ok(())
}
