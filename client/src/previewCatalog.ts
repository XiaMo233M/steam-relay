import rulesBundle from "../../rules/rules-bundle.json";
import type { AppSettings, CatalogGameEntry, CatalogResponse, GameRule } from "./types";

interface RawRulesBundle {
  rules: GameRule[];
}

export function buildBrowserPreviewCatalog(): CatalogResponse {
  const raw = rulesBundle as unknown as RawRulesBundle;
  const rules = Array.isArray(raw?.rules) ? raw.rules : [];

  const games: CatalogGameEntry[] = rules.map((r) => ({
    appid: r.meta.appid,
    name: r.meta.name_zh || r.meta.name_en,
    installed: false,
    install_info: null,
    support_tier: r.classification.support_tier,
    multiplayer_mode: r.classification.multiplayer_mode,
    anti_cheat: r.classification.anti_cheat,
    rule: r,
  }));

  games.sort((a, b) => {
    const rank = (g: CatalogGameEntry) => {
      const noAc = g.anti_cheat === "none";
      if (g.support_tier === "full" && noAc) return 0;
      if (g.support_tier === "partial" && noAc) return 1;
      if (g.support_tier === "full") return 2;
      if (g.support_tier === "partial") return 3;
      return 4;
    };
    return rank(a) - rank(b) || a.name.localeCompare(b.name, "zh-CN");
  });

  return {
    steam_scan: {
      steam_root: null,
      libraries: [],
      installed_games: [],
      warnings: ["浏览器预览模式：未连接 Tauri 本地引擎，仅展示内置真实规则目录。"],
    },
    games,
    rules_count: rules.length,
  };
}

export function buildDefaultPreviewSettings(): AppSettings {
  return {
    relay_node: {
      id: "frp-default",
      name: "自建中转 (relay.example.com SUDP)",
      server_addr: "relay.example.com",
      server_port: 443,
      auth_token: "",
      probe_proxy_name: "sr-probe-a",
      probe_secret_key: "",
      transport: "tcp",
    },
    frpc_path: "",
    frp_mirror_url: "",
    easytier_path: "",
    easytier_mirror_url: "",
    steamcmd_path: "",
    steamcmd_download_url: "https://steamcdn-a.akamaihd.net/client/installer/steamcmd.zip",
    ror2_ds_dir: "E:\\SteamRelayServers\\ror2-ds",
    dst_ds_dir: "E:\\SteamRelayServers\\dst-ds",
    cs2_ds_dir: "E:\\cs2-ds",
    cs2_scripts_dir: "cs-lan-relay\\server",
    extra_steam_libraries: [],
    easytier_relay_peer: "",
    manual_channels: [],
    custom_frpc_profiles: [],
  };
}
