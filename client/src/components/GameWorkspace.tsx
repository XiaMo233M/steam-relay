import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ArrowRight,
  Check,
  CheckCircle2,
  Copy,
  Download,
  ExternalLink,
  FolderSync,
  Info,
  Network,
  Play,
  Plus,
  Radio,
  Server,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Square,
  Terminal,
  Ticket,
  XCircle,
  Zap,
} from "lucide-react";
import { api, isTauriRuntime } from "../api";
import type {
  AppSettings,
  CatalogGameEntry,
  ChannelMetrics,
  EasyTierGeneratedConfig,
  EnvironmentCheck,
  HijackStatus,
  RoomTicket,
  SessionStateView,
  TaskProgress,
} from "../types";
import { ChannelHijackPanel } from "./ChannelHijackPanel";
import { TaskProgressCard } from "./TaskProgressCard";

interface GameWorkspaceProps {
  game: CatalogGameEntry;
  settings: AppSettings | null;
  env: EnvironmentCheck | null;
  metrics: ChannelMetrics[];
  session: SessionStateView | null;
  onSessionUpdate: (s: SessionStateView) => void;
  onHijackStatusChange: (h: HijackStatus) => void;
  onSelectGame: (appid: number) => void;
  onSelectChannel: (channelId: string) => void;
  onOpenChannelSettings: () => void;
  onRefreshEnv: () => Promise<void>;
  onNotify: (msg: string, isError?: boolean) => void;
}

interface ChannelOptionItem {
  id: string;
  label: string;
  sublabel: string;
  badge: string;
  badgeCls: string;
}

interface ChannelAvailabilityRow {
  id: "frp" | "ipv6" | "easytier" | "official";
  name: string;
  available: boolean;
  statusLabel: string;
  reason: string;
}

function formatChannelName(id: string): string {
  switch (id) {
    case "p2p_vlan_hijack":
      return "P2P 虚拟局域网劫持";
    case "vlan_easytier":
      return "EasyTier 虚拟局域网";
    case "vlan_wireguard":
      return "WireGuard 虚拟网";
    case "frp":
      return "自建中转 / 樱花FRP / 手动通道";
    case "ipv6_via_local_proxy":
      return "公网 IPv6 (4-to-6)";
    case "ipv6_direct":
      return "公网 IPv6 直连";
    case "official_fallback":
      return "官方联机通道";
    default:
      return id;
  }
}

function formatMultiplayerMode(mode: string): string {
  switch (mode) {
    case "dedicated_server":
      return "支持独立专用服 / 自建直连";
    case "listen_direct":
      return "房主游戏内开房 + 直连通道";
    case "lan_broadcast":
      return "局域网广播发现";
    case "steam_p2p_hijack_experimental":
      return "Steam P2P 虚拟局域网劫持 (实验)";
    case "steam_p2p_only":
      return "仅官方 P2P 大厅";
    case "official_server_only":
      return "仅官方服务器 / 云中继";
    default:
      return mode;
  }
}

function buildNoDsChannelMatrix(game: CatalogGameEntry): ChannelAvailabilityRow[] {
  const rule = game.rule;
  const mpMode = rule?.classification.multiplayer_mode ?? game.multiplayer_mode;
  const supported = new Set(rule?.channels.supported ?? ["official_fallback"]);

  if (!rule || mpMode === "steam_p2p_only" || mpMode === "official_server_only") {
    const isAntiCheat = game.anti_cheat !== "none";
    return [
      {
        id: "frp",
        name: "自建中转 / 手动通道 / 樱花 FRP",
        available: false,
        statusLabel: "已禁止",
        reason: isAntiCheat
          ? `该游戏启用了 ${game.anti_cheat.toUpperCase()} 反作弊，严守安全红线，不接管联机链路。`
          : rule?.channels.notes ?? "该游戏走官方云中继或纯 P2P 大厅，无可控直连端口。",
      },
      {
        id: "ipv6",
        name: "公网 IPv6 直连 (4-to-6)",
        available: false,
        statusLabel: "不可用",
        reason: "无手动 IP:Port 直连入口，无法建立端口级 4-to-6 转发。",
      },
      {
        id: "easytier",
        name: "EasyTier 虚拟局域网",
        available: false,
        statusLabel: isAntiCheat ? "严禁劫持" : "不可用",
        reason: isAntiCheat
          ? "带反作弊的游戏明确标记为 official_only，禁止任何 P2P 劫持与防火墙干预。"
          : "该游戏不走局域网发现或可控直连，挂载虚拟网卡无法替代官方云中继。",
      },
      {
        id: "official",
        name: "Steam 官方通道",
        available: true,
        statusLabel: "唯一可用",
        reason: "直接通过 Steam 启动游戏，使用游戏内置官方联机。",
      },
    ];
  }

  if (mpMode === "steam_p2p_hijack_experimental") {
    return [
      {
        id: "frp",
        name: "frp / 手动端口转发",
        available: false,
        statusLabel: "不适用",
        reason: "Steamworks P2P 无固定服务端监听端口，纯端口转发无法直接承接好友邀请握手。",
      },
      {
        id: "ipv6",
        name: "公网 IPv6 (4-to-6)",
        available: false,
        statusLabel: "不适用",
        reason: "无手动输入 IP:Port 进房入口。",
      },
      {
        id: "easytier",
        name: "EasyTier 虚拟局域网 + SDR 屏蔽盾",
        available: true,
        statusLabel: "推荐使用",
        reason:
          "无反作弊且走 Steamworks P2P。通过可一键回滚的防火墙屏蔽慢速 SDR 中继，引导 P2P 直连走 EasyTier 10.14.0.x 通道。",
      },
      {
        id: "official",
        name: "Steam 官方 SDR（一键回退）",
        available: true,
        statusLabel: "兜底可用",
        reason: "随时点击「一键回滚」秒恢复 Steam 默认联机路由。",
      },
    ];
  }

  const frpOk = supported.has("frp");
  const v6Ok = supported.has("ipv6_direct") || supported.has("ipv6_via_local_proxy");
  const etOk = supported.has("vlan_easytier");
  const isLanOnly = mpMode === "lan_broadcast";

  return [
    {
      id: "frp",
      name: "自建中转 / 樱花 FRP / 手动通道",
      available: frpOk,
      statusLabel: frpOk ? "推荐可用" : "不可用",
      reason: frpOk
        ? "房主在游戏内开房后，可直接走默认 自建中转、樱花 FRP、向日葵或路由端口转发直连。"
        : "仅支持局域网 UDP 广播发现，纯端口转发无法跨网传递广播包。",
    },
    {
      id: "ipv6",
      name: "公网 IPv6 直连",
      available: v6Ok,
      statusLabel: v6Ok ? "可用" : "不可用",
      reason: v6Ok
        ? "双方具备公网 IPv6 时可零中转直连房主监听端口（自动兼容 IPv4 游戏）。"
        : isLanOnly
          ? "仅局域网广播发现模式无法跨公网 IPv6 发现房间。"
          : "当前规则未启用 IPv6 直连。",
    },
    {
      id: "easytier",
      name: "EasyTier 虚拟局域网 (10.14.0.x)",
      available: etOk,
      statusLabel: etOk ? (rule.channels.vlan_requires_broadcast ? "推荐可用" : "可用") : "不可用",
      reason: etOk
        ? "内置 EasyTier 组建 10.14.0.0/24 私有虚拟局域网，低延迟直连房主（不劫持默认路由）。"
        : "当前规则未启用 EasyTier。",
    },
    {
      id: "official",
      name: "官方通道（兜底）",
      available: true,
      statusLabel: "兜底可用",
      reason: "若自建通道受限，随时可回退游戏自带官方联机。",
    },
  ];
}

export function GameWorkspace({
  game,
  settings,
  env,
  metrics,
  session,
  onSessionUpdate,
  onHijackStatusChange,
  onSelectGame,
  onSelectChannel,
  onOpenChannelSettings,
  onRefreshEnv,
  onNotify,
}: GameWorkspaceProps) {
  const [mode, setMode] = useState<"host" | "join">("host");

  // Generic One-Click Tunnel form state (Valheim / Terraria / Stardew / Factorio / Barotrauma / etc.)
  const [genericRoomName, setGenericRoomName] = useState("");
  const [genericPassword, setGenericPassword] = useState("");
  const [genericPort, setGenericPort] = useState(2456);
  const [genericDsDir, setGenericDsDir] = useState("");
  const [genericDsTaskId, setGenericDsTaskId] = useState<string | null>(null);

  // DST host form state (AppID 322330 / DS 343050)
  const [dstDsDir, setDstDsDir] = useState(
    settings?.dst_ds_dir ?? "E:\\SteamRelayServers\\dst-ds"
  );
  const [dstClusterName, setDstClusterName] = useState("SteamRelayCluster");
  const [dstRoomName, setDstRoomName] = useState("小圈子饥荒联机房");
  const [dstDesc, setDstDesc] = useState("steam-relay 一键部署专用服");
  const [dstPassword, setDstPassword] = useState("dstfriends");
  const [dstMaxPlayers, setDstMaxPlayers] = useState(6);
  const [dstGameMode, setDstGameMode] = useState<"survival" | "endless" | "wilderness">("survival");
  const [dstPvp, setDstPvp] = useState(false);
  const [dstToken, setDstToken] = useState("");
  const [dstEnableCaves, setDstEnableCaves] = useState(true);
  const [dstLanOnly, setDstLanOnly] = useState(true);
  const [dstMasterPort, setDstMasterPort] = useState(10999);
  const [dstCavesPort, setDstCavesPort] = useState(11000);
  const [dstStartProcess, setDstStartProcess] = useState(true);
  const [dstPreview, setDstPreview] = useState<string | null>(null);

  // CS2 host & map sync state
  const [cs2DsDir, setCs2DsDir] = useState(settings?.cs2_ds_dir ?? "E:\\cs2-ds");
  const [cs2ScriptsDir, setCs2ScriptsDir] = useState(
    settings?.cs2_scripts_dir ?? "cs-lan-relay\\server"
  );
  const [cs2RoomName, setCs2RoomName] = useState("小圈子 CS2 私有服");
  const [cs2Password, setCs2Password] = useState("cs2friends");
  const [cs2Gslt, setCs2Gslt] = useState("");
  const [cs2Map, setCs2Map] = useState("de_dust2");
  const [cs2WorkshopId, setCs2WorkshopId] = useState("");
  const [cs2MaxPlayers, setCs2MaxPlayers] = useState(10);
  const [cs2Port, setCs2Port] = useState(27015);
  const [cs2SvLan, setCs2SvLan] = useState(false);
  const [cs2VacSecure, setCs2VacSecure] = useState(true);
  const [cs2StartProcess, setCs2StartProcess] = useState(true);
  const [cs2MapsFilter, setCs2MapsFilter] = useState("");
  const [cs2BaseUrl, setCs2BaseUrl] = useState("");
  const [cs2ManifestUrl, setCs2ManifestUrl] = useState("");
  const [cs2ClientMapsDir, setCs2ClientMapsDir] = useState("");

  // Background task IDs
  const [dstDeployTaskId, setDstDeployTaskId] = useState<string | null>(null);
  const [cs2TaskId, setCs2TaskId] = useState<string | null>(null);
  const [etDlTaskId, setEtDlTaskId] = useState<string | null>(null);

  // Join room state
  const [ticketRaw, setTicketRaw] = useState("");
  const [decodedTicket, setDecodedTicket] = useState<RoomTicket | null>(null);
  const [channelOverride, setChannelOverride] = useState<string>("");

  // EasyTier helper state
  const [etEnableBroadcast, setEtEnableBroadcast] = useState(true);
  const [etConfig, setEtConfig] = useState<EasyTierGeneratedConfig | null>(null);

  const [busy, setBusy] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const inTauri = isTauriRuntime();

  useEffect(() => {
    if (settings) {
      setDstDsDir(settings.dst_ds_dir);
      setCs2DsDir(settings.cs2_ds_dir);
      setCs2ScriptsDir(settings.cs2_scripts_dir);
    }
  }, [settings]);

  useEffect(() => {
    const primaryPort = game.rule?.network.ports[0]?.default_port ?? 2456;
    const slug = game.rule?.meta.slug ?? String(game.appid);
    setGenericRoomName(`${game.rule?.meta.name_zh ?? game.name} 好友联机房`);
    setGenericPort(primaryPort);
    setGenericDsDir(`E:\\SteamRelayServers\\${slug}-ds`);
    setGenericDsTaskId(null);

    if (game.appid === 730 && game.install_info?.full_install_path && !cs2ClientMapsDir) {
      setCs2ClientMapsDir(`${game.install_info.full_install_path}\\game\\csgo\\maps`);
    }
    setEtEnableBroadcast(game.rule?.channels.vlan_requires_broadcast ?? false);
  }, [game, cs2ClientMapsDir]);

  const copyText = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      setTimeout(() => setCopiedKey(null), 1800);
    } catch {
      onNotify("复制到剪贴板失败", true);
    }
  };

  const activeChannelId =
    session?.active_channel_id ?? metrics.find((m) => m.reachable)?.channel_id ?? "frp-default";

  // Build unified selectable channels (Default relay + EasyTier + IPv6 + Manual Channels + Custom frpc)
  const channelOptions = useMemo<ChannelOptionItem[]>(() => {
    const supported = new Set(game.rule?.channels.supported ?? []);
    const list: ChannelOptionItem[] = [];

    if (supported.has("frp")) {
      list.push({
        id: "frp-default",
        label: settings?.relay_node.name || "自建中转 (relay.example.com)",
        sublabel: `${settings?.relay_node.server_addr ?? "relay.example.com"}:${settings?.relay_node.server_port ?? 443} · SUDP`,
        badge: "默认中转",
        badgeCls: "bg-sky-50 text-sky-700 border-sky-200",
      });
    }
    if (supported.has("vlan_easytier")) {
      list.push({
        id: "vlan-easytier",
        label: "EasyTier 虚拟局域网",
        sublabel: "10.14.0.0/24 私有虚拟网",
        badge: "直连/P2P",
        badgeCls: "bg-indigo-50 text-indigo-700 border-indigo-200",
      });
    }
    if (supported.has("ipv6_direct") || supported.has("ipv6_via_local_proxy")) {
      list.push({
        id: "ipv6-direct",
        label: "公网 IPv6 直连",
        sublabel: "零中转 4-to-6 自动兼容",
        badge: "IPv6",
        badgeCls: "bg-emerald-50 text-emerald-700 border-emerald-200",
      });
    }
    if (supported.has("frp") && settings) {
      for (const mc of settings.manual_channels) {
        list.push({
          id: `manual-${mc.id}`,
          label: mc.name,
          sublabel: `${mc.protocol.toUpperCase()} · ${mc.remote_host}:${mc.remote_port}`,
          badge:
            mc.provider_tag === "sakura_frp"
              ? "樱花FRP"
              : mc.provider_tag === "sunlogin"
                ? "向日葵"
                : "手动通道",
          badgeCls: "bg-teal-50 text-teal-700 border-teal-200",
        });
      }
      for (const fp of settings.custom_frpc_profiles) {
        list.push({
          id: `cfrp-${fp.id}`,
          label: fp.name,
          sublabel:
            fp.mode === "raw_toml"
              ? "导入 frpc.toml 托管"
              : `${fp.server_addr}:${fp.server_port} · ${fp.proxy_type.toUpperCase()}`,
          badge: fp.preset === "sakura_frp" ? "樱花frpc" : "自定义frpc",
          badgeCls: "bg-violet-50 text-violet-700 border-violet-200",
        });
      }
    }

    return list;
  }, [game.rule?.channels.supported, settings]);

  const handleTaskComplete = useCallback(
    async (task: TaskProgress) => {
      if (task.stage === "completed") {
        onNotify(task.message);
        await onRefreshEnv();
      } else if (task.stage === "failed") {
        onNotify(task.message, true);
      } else if (task.stage === "cancelled") {
        onNotify(task.message);
      }
    },
    [onNotify, onRefreshEnv]
  );

  // ---- Generic One-Click Tunnel Action (Valheim, Terraria, Stardew, Factorio, Barotrauma...) ----
  const handleCreateGenericRoom = async () => {
    setBusy(true);
    try {
      const extraPorts: [string, number][] = (game.rule?.network.ports ?? [])
        .slice(1)
        .map((p) => [p.name, p.default_port]);
      const next = await api.createGenericRoom({
        appid: game.appid,
        room_name: genericRoomName || `${game.name} 好友联机房`,
        password: genericPassword,
        game_port: genericPort,
        extra_ports: extraPorts,
        channel_id: activeChannelId,
      });
      onSessionUpdate(next);
      onNotify(`《${game.name}》联机通道已打通，房间码已生成！`);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const handleDeployGenericDs = async () => {
    const dsAppId = game.rule?.deployment.ds_appid;
    if (!dsAppId) return;
    try {
      const tid = await api.startDeploySteamDs({
        ds_appid: dsAppId,
        install_dir: genericDsDir,
        validate: true,
      });
      setGenericDsTaskId(tid);
      onNotify(`已启动《${game.name}》专用服 (AppID ${dsAppId}) 部署任务`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  // ---- DST Actions ----
  const handleDeployDstDs = async () => {
    try {
      const tid = await api.startDeploySteamDs({
        ds_appid: 343050,
        install_dir: dstDsDir,
        validate: true,
      });
      setDstDeployTaskId(tid);
      onNotify("已启动 DST 专用服 (343050) 一键部署任务");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handlePreviewDstCfg = async () => {
    setBusy(true);
    try {
      const out = await api.previewDstConfig({
        ds_dir: dstDsDir,
        cluster_name: dstClusterName,
        room_name: dstRoomName,
        description: dstDesc,
        password: dstPassword,
        max_players: dstMaxPlayers,
        game_mode: dstGameMode,
        pvp: dstPvp,
        cluster_token: dstToken,
        enable_caves: dstEnableCaves,
        lan_only_cluster: dstLanOnly,
        master_port: dstMasterPort,
        caves_port: dstCavesPort,
      });
      setDstPreview(out);
      onNotify("已生成 DST 集群配置 (cluster.ini / Master / Caves)");
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const handleCreateDstRoom = async () => {
    setBusy(true);
    try {
      const next = await api.createDstRoom({
        ds_dir: dstDsDir,
        cluster_name: dstClusterName,
        room_name: dstRoomName,
        description: dstDesc,
        password: dstPassword,
        max_players: dstMaxPlayers,
        game_mode: dstGameMode,
        pvp: dstPvp,
        cluster_token: dstToken,
        enable_caves: dstEnableCaves,
        lan_only_cluster: dstLanOnly,
        master_port: dstMasterPort,
        caves_port: dstCavesPort,
        channel_id: activeChannelId,
        start_ds_process: dstStartProcess,
      });
      onSessionUpdate(next);
      onNotify("DST 专用服与联机通道已启动，房间码已生成！");
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  // ---- CS2 Actions ----
  const handleRunCs2Script = async (
    action: "install_dry_run" | "install" | "sync_maps_generate" | "sync_maps_client",
    dryRun = false
  ) => {
    try {
      const tid = await api.startCs2Script({
        action,
        scripts_dir: cs2ScriptsDir,
        ds_dir: cs2DsDir,
        maps: cs2MapsFilter || null,
        base_url: cs2BaseUrl || null,
        manifest_url: cs2ManifestUrl || null,
        client_maps_dir: cs2ClientMapsDir || null,
        dry_run: dryRun,
      });
      setCs2TaskId(tid);
      onNotify(`已启动 cs-lan-relay 脚本任务 (${action})`);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleCreateCs2Room = async () => {
    setBusy(true);
    try {
      const next = await api.createCs2Room({
        scripts_dir: cs2ScriptsDir,
        ds_dir: cs2DsDir,
        room_name: cs2RoomName,
        password: cs2Password,
        gslt: cs2Gslt,
        map_name: cs2Map,
        workshop_map_id: cs2WorkshopId,
        max_players: cs2MaxPlayers,
        port: cs2Port,
        sv_lan: cs2SvLan,
        vac_secure: cs2VacSecure,
        channel_id: activeChannelId,
        start_ds_process: cs2StartProcess,
      });
      onSessionUpdate(next);
      onNotify("CS2 专用服与通道已启动，房间码已生成！");
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  // ---- Join / Shared Actions ----
  const handleDecodeTicket = async (val: string) => {
    setTicketRaw(val);
    if (!val.trim().startsWith("SR1-")) {
      setDecodedTicket(null);
      return;
    }
    try {
      const t = await api.decodeRoomTicket(val);
      setDecodedTicket(t);
    } catch {
      setDecodedTicket(null);
    }
  };

  const handleJoinRoom = async () => {
    setBusy(true);
    try {
      const next = await api.joinRoomTicket({
        ticket_raw: ticketRaw,
        channel_override: channelOverride || null,
        local_bind_port: null,
      });
      onSessionUpdate(next);
      if (next.console_command) {
        await copyText("console", next.console_command);
      }
      onNotify("已建立联机通道，连接地址已就绪！");
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const handleLaunchGame = async (uri: string) => {
    try {
      const res = await api.launchSteamGame(uri);
      onNotify(res);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleStopSession = async () => {
    setBusy(true);
    try {
      const next = await api.stopSession();
      onSessionUpdate(next);
      onNotify("已安全关闭房间并停止所有通道子进程");
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const handlePrepareEasyTierQuick = async () => {
    try {
      const tid = await api.startPrepareEasyTier(settings?.easytier_mirror_url ?? null);
      setEtDlTaskId(tid);
      onNotify("开始自动下载并校验 EasyTier v2.6.4...");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleGenEasyTier = async () => {
    try {
      const secretSeed =
        game.appid === 322330
          ? dstPassword
          : game.appid === 730
            ? cs2Password
            : genericPassword;
      const cfg = await api.generateEasyTierProfile({
        networkName: `sr-${game.rule?.meta.slug ?? game.appid}`,
        networkSecret: secretSeed || "sr-friends-secret",
        isHost: mode === "host",
        enableBroadcast: etEnableBroadcast,
      });
      setEtConfig(cfg);
      onNotify("已生成 EasyTier 私有虚拟网配置（仅 10.14.0.0/24，不劫持默认路由）");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const isOfficialOnly =
    !game.rule ||
    game.support_tier === "official_only" ||
    game.multiplayer_mode === "steam_p2p_only" ||
    game.multiplayer_mode === "official_server_only";
  const hasOfficialDs = Boolean(game.rule?.deployment.has_official_ds);
  const supportsEasyTier = Boolean(game.rule?.channels.supported.includes("vlan_easytier"));
  const isHijackMode = game.multiplayer_mode === "steam_p2p_hijack_experimental";
  const noDsMatrix = !hasOfficialDs ? buildNoDsChannelMatrix(game) : [];

  const tierLabel =
    game.support_tier === "full"
      ? { text: "一键直通支持", cls: "bg-emerald-50 text-emerald-700 border-emerald-200" }
      : isHijackMode
        ? { text: "P2P 虚拟网劫持", cls: "bg-indigo-50 text-indigo-700 border-indigo-200" }
        : game.support_tier === "partial"
          ? { text: "部分支持", cls: "bg-amber-50 text-amber-700 border-amber-200" }
          : { text: "仅官方通道", cls: "bg-slate-100 text-slate-600 border-slate-200" };

  return (
    <div className="flex-1 overflow-y-auto px-7 py-6">
      <div className="mx-auto max-w-5xl space-y-5">
        {/* Hero Card */}
        <div className="rounded-3xl border border-slate-200/80 bg-white p-6 shadow-[0_6px_24px_-10px_rgba(15,23,42,0.08)]">
          <div className="flex flex-wrap items-start justify-between gap-4">
            <div className="space-y-2">
              <div className="flex flex-wrap items-center gap-2">
                <h1 className="text-2xl font-bold tracking-tight text-slate-900">{game.name}</h1>
                <span
                  className={`rounded-full border px-3 py-0.5 text-xs font-semibold ${tierLabel.cls}`}
                >
                  {tierLabel.text}
                </span>
                {game.anti_cheat === "none" ? (
                  <span className="inline-flex items-center gap-1 rounded-full border border-emerald-200 bg-emerald-50/70 px-2.5 py-0.5 text-xs font-medium text-emerald-700">
                    <ShieldCheck className="h-3.5 w-3.5" />
                    无反作弊 · 安心联机
                  </span>
                ) : (
                  <span className="inline-flex items-center gap-1 rounded-full border border-rose-200 bg-rose-50 px-2.5 py-0.5 text-xs font-semibold text-rose-700">
                    <ShieldAlert className="h-3.5 w-3.5" />
                    {game.anti_cheat.toUpperCase()} 反作弊（禁止劫持）
                  </span>
                )}
                {!game.installed && (
                  <span className="rounded-full border border-slate-200 bg-slate-100 px-2.5 py-0.5 text-xs text-slate-500">
                    本机未安装
                  </span>
                )}
              </div>

              <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-slate-500">
                <span className="font-mono">AppID {game.appid}</span>
                <span>联机方式：{formatMultiplayerMode(game.multiplayer_mode)}</span>
                {game.rule && game.rule.network.ports.length > 0 && (
                  <span className="inline-flex flex-wrap items-center gap-1.5">
                    <span>端口：</span>
                    {game.rule.network.ports.map((p) => (
                      <span
                        key={p.name}
                        className="rounded-lg bg-slate-100 px-2 py-0.5 font-mono text-[11px] font-medium text-slate-700"
                      >
                        {p.default_port}/{p.protocol.toUpperCase()}
                      </span>
                    ))}
                  </span>
                )}
              </div>
            </div>

            <button
              onClick={() => handleLaunchGame(`steam://rungameid/${game.appid}`)}
              className="inline-flex items-center gap-2 rounded-2xl border border-slate-200 bg-slate-50 px-4 py-2 text-xs font-semibold text-slate-700 shadow-sm transition hover:border-sky-300 hover:bg-sky-50 hover:text-sky-700"
            >
              <Play className="h-3.5 w-3.5 text-emerald-600" />
              通过 Steam 启动
            </button>
          </div>

          {/* Inline Channel Picker Strip for Non-Official, Non-Hijack Games */}
          {!isOfficialOnly && !isHijackMode && (
            <div className="mt-5 border-t border-slate-100 pt-4">
              <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-700">
                  <Radio className="h-3.5 w-3.5 text-sky-600" />
                  <span>选择联机通道（自建中转 / 樱花FRP / 向日葵手动通道 / 虚拟局域网）</span>
                </div>
                <button
                  onClick={onOpenChannelSettings}
                  className="inline-flex items-center gap-1 rounded-xl border border-sky-200 bg-sky-50 px-2.5 py-1 text-[11px] font-semibold text-sky-700 transition hover:bg-sky-100"
                >
                  <Plus className="h-3 w-3" />
                  添加樱花FRP / 手动通道
                </button>
              </div>

              <div className="flex flex-wrap gap-2">
                {channelOptions.map((ch) => {
                  const isActive = activeChannelId === ch.id;
                  const metric = metrics.find((m) => m.channel_id === ch.id);
                  return (
                    <button
                      key={ch.id}
                      onClick={() => onSelectChannel(ch.id)}
                      className={`group flex items-center gap-2.5 rounded-2xl border px-3.5 py-2 text-left transition ${
                        isActive
                          ? "border-sky-400 bg-sky-50/90 shadow-sm ring-2 ring-sky-200/70"
                          : "border-slate-200/90 bg-slate-50/60 hover:border-slate-300 hover:bg-white"
                      }`}
                    >
                      <div className="space-y-0.5">
                        <div className="flex items-center gap-1.5">
                          <span
                            className={`rounded-full border px-1.5 py-0.5 text-[10px] font-semibold ${ch.badgeCls}`}
                          >
                            {ch.badge}
                          </span>
                          <span className="text-xs font-semibold text-slate-800">{ch.label}</span>
                        </div>
                        <div className="font-mono text-[11px] text-slate-500">
                          {ch.sublabel}
                          {metric && metric.rtt_p50_ms > 0
                            ? ` · ${metric.rtt_p50_ms.toFixed(0)}ms`
                            : ""}
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </div>

        {/* ==================== Official-Only / Anti-Cheat Protected View ==================== */}
        {isOfficialOnly ? (
          <div className="space-y-5">
            {game.anti_cheat !== "none" ? (
              <div className="rounded-3xl border border-rose-200 bg-rose-50/70 p-6 shadow-sm">
                <div className="flex items-start gap-3.5">
                  <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-2xl bg-rose-100 text-rose-600">
                    <ShieldAlert className="h-5 w-5" />
                  </div>
                  <div className="space-y-1.5">
                    <h2 className="text-base font-semibold text-rose-900">
                      《{game.name}》含 {game.anti_cheat.toUpperCase()} 反作弊 · 已锁定仅官方联机
                    </h2>
                    <p className="text-xs leading-relaxed text-rose-800/90">
                      {game.rule?.channels.notes ??
                        "为严格保障账号安全，steam-relay 不处理含反作弊保护的游戏，严禁修改游戏文件、注入进程或劫持其 P2P/官方服务器流量。请直接点击右上角「通过 Steam 启动」走官方服务器联机。"}
                    </p>
                  </div>
                </div>
              </div>
            ) : (
              <div className="rounded-3xl border border-amber-200/80 bg-amber-50/70 p-6 shadow-sm">
                <div className="flex items-start gap-3.5">
                  <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-2xl bg-amber-100 text-amber-700">
                    <Info className="h-5 w-5" />
                  </div>
                  <div className="space-y-1.5">
                    <h2 className="text-base font-semibold text-amber-950">
                      《{game.name}》原版仅支持官方云中继 / 官方联机
                    </h2>
                    <p className="text-xs leading-relaxed text-amber-900/90">
                      {game.rule?.channels.notes ??
                        "该游戏暂未接入支持自建直连/局域网通道的规则。为坚守零注入、不改游戏文件原则，不会对其进行透明抓包劫持。"}
                    </p>
                  </div>
                </div>
              </div>
            )}

            <NoDsChannelMatrixCard
              title="通道真实可用性说明（绝不虚标、不碰反作弊）"
              subtitle="下列各通道是否对本游戏真正生效："
              rows={noDsMatrix}
            />

            {/* Quick switch to popular no-AC one-click games */}
            <div className="rounded-3xl border border-sky-200/80 bg-white p-6 shadow-sm space-y-3.5">
              <div>
                <h3 className="text-sm font-semibold text-slate-900">
                  试试无反作弊、可一键打通联机通道的热门游戏
                </h3>
                <p className="mt-0.5 text-xs text-slate-500">
                  以下游戏均已核实 AppID 与真实联机端口，支持自建中转、樱花 FRP、向日葵手动通道或 EasyTier 虚拟局域网：
                </p>
              </div>
              <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
                {[
                  { appid: 892970, name: "英灵神殿 (Valheim)", desc: "2456 UDP · 一键直通" },
                  { appid: 105600, name: "泰拉瑞亚 (Terraria)", desc: "7777 TCP · 一键直通" },
                  { appid: 413150, name: "星露谷物语", desc: "24642 UDP · 房主直连" },
                  { appid: 322330, name: "饥荒：联机版", desc: "10999/11000 · 专用服向导" },
                  { appid: 548430, name: "深岩银河 (DRG)", desc: "P2P 虚拟局域网劫持" },
                  { appid: 1966720, name: "致命公司", desc: "P2P 虚拟局域网劫持" },
                ].map((item) => (
                  <button
                    key={item.appid}
                    onClick={() => onSelectGame(item.appid)}
                    className="group flex items-center justify-between rounded-2xl border border-slate-200/90 bg-slate-50/70 p-3.5 text-left transition hover:border-sky-300 hover:bg-sky-50/70"
                  >
                    <div>
                      <div className="text-xs font-semibold text-slate-800 group-hover:text-sky-700">
                        {item.name}
                      </div>
                      <div className="mt-0.5 text-[11px] text-slate-500">{item.desc}</div>
                    </div>
                    <ArrowRight className="h-4 w-4 text-slate-400 transition group-hover:translate-x-0.5 group-hover:text-sky-600" />
                  </button>
                ))}
              </div>
            </div>
          </div>
        ) : (
          /* ==================== Custom-Channel Supported Games ==================== */
          <div className="space-y-5">
            {/* Compact info chips */}
            <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
              <div className="rounded-2xl border border-slate-200/80 bg-white p-4 shadow-sm">
                <div className="text-xs font-medium text-slate-500">推荐通道顺序</div>
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {game.rule!.channels.recommended_order.map((ch, idx) => (
                    <span
                      key={ch}
                      className="rounded-xl bg-slate-100 px-2.5 py-1 text-xs font-medium text-slate-700"
                    >
                      {idx + 1}. {formatChannelName(ch)}
                    </span>
                  ))}
                </div>
              </div>
              <div className="rounded-2xl border border-slate-200/80 bg-white p-4 shadow-sm">
                <div className="text-xs font-medium text-slate-500">联机说明</div>
                <p className="mt-1.5 text-xs leading-relaxed text-slate-600">
                  {game.rule!.channels.notes ??
                    "支持通过自建中转、樱花 FRP、手动端口转发或 EasyTier 虚拟局域网一键打通联机。"}
                </p>
              </div>
            </div>

            {!hasOfficialDs && !isHijackMode && (
              <NoDsChannelMatrixCard
                title="无独立专用服 · 通道可用性概览"
                subtitle="无需安装专用服，房主在游戏内开房后直接一键打通通道即可："
                rows={noDsMatrix}
              />
            )}

            {/* Active Session Panel */}
            {session?.active && (
              <div className="space-y-3.5 rounded-3xl border border-emerald-200 bg-emerald-50/75 p-5 shadow-sm">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-sm font-semibold text-emerald-900">
                    <span className="h-2.5 w-2.5 rounded-full bg-emerald-500 animate-pulse" />
                    <span>
                      联机通道运行中（{session.role === "host" ? "房主模式" : "好友加入模式"} · AppID{" "}
                      {session.appid} · {session.active_channel_id}）
                    </span>
                  </div>
                  <button
                    onClick={handleStopSession}
                    disabled={busy}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-rose-600 px-3.5 py-1.5 text-xs font-semibold text-white shadow-sm transition hover:bg-rose-500 disabled:opacity-50"
                  >
                    <Square className="h-3 w-3" />
                    停止并清理通道
                  </button>
                </div>

                {session.endpoint && (
                  <div className="rounded-2xl border border-emerald-200/80 bg-white p-4 text-xs shadow-sm">
                    <div className="flex items-center justify-between">
                      <span className="font-medium text-slate-500">当前联机连接地址</span>
                      <button
                        onClick={() =>
                          copyText(
                            "endpoint",
                            `${session.endpoint!.local_or_remote_host}:${session.endpoint!.port}`
                          )
                        }
                        className="inline-flex items-center gap-1 font-medium text-sky-600 hover:text-sky-700"
                      >
                        {copiedKey === "endpoint" ? (
                          <Check className="h-3.5 w-3.5" />
                        ) : (
                          <Copy className="h-3.5 w-3.5" />
                        )}
                        {copiedKey === "endpoint" ? "已复制地址" : "复制地址"}
                      </button>
                    </div>
                    <div className="mt-1 font-mono text-base font-semibold text-sky-700">
                      {session.endpoint.local_or_remote_host}:{session.endpoint.port}
                      {session.endpoint.extra_ports.length > 0 && (
                        <span className="ml-2 text-xs font-normal text-slate-500">
                          (+{" "}
                          {session.endpoint.extra_ports
                            .map(([n, p]) => `${n}:${p}`)
                            .join(", ")}
                          )
                        </span>
                      )}
                    </div>
                    <div className="mt-1 text-slate-500">{session.endpoint.detail}</div>
                  </div>
                )}

                {session.room_ticket && (
                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between text-xs font-medium text-emerald-900">
                      <span>房间码（发给朋友粘贴即可一键打通）</span>
                      <button
                        onClick={() => copyText("ticket", session.room_ticket!)}
                        className="inline-flex items-center gap-1 font-semibold text-sky-700 hover:text-sky-600"
                      >
                        {copiedKey === "ticket" ? (
                          <Check className="h-3.5 w-3.5" />
                        ) : (
                          <Copy className="h-3.5 w-3.5" />
                        )}
                        {copiedKey === "ticket" ? "已复制房间码" : "复制房间码"}
                      </button>
                    </div>
                    <div className="break-all rounded-2xl border border-emerald-200/80 bg-white p-3 font-mono text-[11px] text-emerald-800">
                      {session.room_ticket}
                    </div>
                  </div>
                )}

                <div className="flex flex-wrap gap-2.5">
                  {session.join_uri && (
                    <button
                      onClick={() => handleLaunchGame(session.join_uri!)}
                      className="inline-flex items-center gap-1.5 rounded-xl bg-sky-600 px-4 py-2 text-xs font-semibold text-white shadow-sm hover:bg-sky-500"
                    >
                      <Play className="h-3.5 w-3.5" />
                      启动游戏并进房
                    </button>
                  )}
                  {session.console_command && (
                    <button
                      onClick={() => copyText("cmd", session.console_command!)}
                      className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3.5 py-2 text-xs font-semibold text-slate-700 shadow-sm hover:bg-slate-50"
                    >
                      {copiedKey === "cmd" ? (
                        <Check className="h-3.5 w-3.5 text-emerald-600" />
                      ) : (
                        <Copy className="h-3.5 w-3.5" />
                      )}
                      复制直连命令
                    </button>
                  )}
                </div>

                {session.ds_logs.length > 0 && (
                  <div className="rounded-2xl border border-slate-200 bg-slate-900 p-3">
                    <div className="mb-1 flex items-center gap-1.5 text-[11px] text-slate-400">
                      <Terminal className="h-3 w-3" />
                      <span>专用服实时日志（{session.ds_running ? "运行中" : "已停止"}）</span>
                    </div>
                    <pre className="max-h-36 overflow-y-auto font-mono text-[11px] text-slate-200 whitespace-pre-wrap">
                      {session.ds_logs.join("\n")}
                    </pre>
                  </div>
                )}
              </div>
            )}

            {/* Mode Segmented Switch */}
            <div className="inline-flex rounded-2xl border border-slate-200/90 bg-white p-1 shadow-sm">
              <button
                onClick={() => setMode("host")}
                className={`inline-flex items-center gap-2 rounded-xl px-4 py-2 text-xs font-semibold transition ${
                  mode === "host"
                    ? "bg-sky-600 text-white shadow-sm"
                    : "text-slate-600 hover:bg-slate-50 hover:text-slate-900"
                }`}
              >
                <Server className="h-3.5 w-3.5" />
                我要建房 / 一键打通通道（房主）
              </button>
              <button
                onClick={() => setMode("join")}
                className={`inline-flex items-center gap-2 rounded-xl px-4 py-2 text-xs font-semibold transition ${
                  mode === "join"
                    ? "bg-sky-600 text-white shadow-sm"
                    : "text-slate-600 hover:bg-slate-50 hover:text-slate-900"
                }`}
              >
                <Ticket className="h-3.5 w-3.5" />
                粘贴房间码加入（好友）
              </button>
            </div>

            {mode === "host" ? (
              game.appid === 322330 ? (
                /* ==================== DST One-Click Deploy & Master+Caves Wizard ==================== */
                <div className="space-y-4 rounded-3xl border border-slate-200/80 bg-white p-6 shadow-sm">
                  <div>
                    <h3 className="text-base font-semibold text-slate-900">
                      《饥荒：联机版》一键部署 & 开服向导（专用服 AppID 343050）
                    </h3>
                    <p className="mt-1 text-xs text-slate-500">
                      自动复用本机 SteamCMD 下载/校验 343050，一键生成 cluster.ini / Master(10999) / Caves(11000)，并自动映射当前所选通道。
                    </p>
                  </div>

                  <div className="space-y-2.5 rounded-2xl border border-sky-200/80 bg-sky-50/60 p-4 text-xs">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="space-y-0.5">
                        <div className="font-semibold text-sky-900">
                          DST 专用服状态：
                          {env?.dst_ds.ds_exe_exists ? (
                            <span className="text-emerald-700">
                              已就绪 ({env.dst_ds.ds_exe_path})
                            </span>
                          ) : (
                            <span className="text-amber-700">尚未安装（约 4.7 GB，SteamCMD 匿名下载）</span>
                          )}
                        </div>
                        <div className="text-[11px] text-slate-600">
                          存档目录：{env?.dst_ds.default_cluster_root ?? "%USERPROFILE%\\Documents\\Klei\\DoNotStarveTogether"}\{dstClusterName}
                        </div>
                      </div>
                      <button
                        onClick={handleDeployDstDs}
                        disabled={!inTauri}
                        className="inline-flex items-center gap-1.5 rounded-xl bg-sky-600 px-3.5 py-2 font-semibold text-white shadow-sm hover:bg-sky-500 disabled:opacity-50"
                      >
                        <Download className="h-3.5 w-3.5" />
                        {env?.dst_ds.ds_exe_exists ? "更新 / 校验专用服" : "一键部署 DST 专用服"}
                      </button>
                    </div>
                    <input
                      value={dstDsDir}
                      onChange={(e) => setDstDsDir(e.target.value)}
                      className="w-full rounded-xl border border-sky-200 bg-white px-3 py-1.5 font-mono text-xs text-slate-700 focus:border-sky-400 focus:outline-none"
                    />
                    <TaskProgressCard
                      taskId={dstDeployTaskId}
                      onComplete={handleTaskComplete}
                      onDismiss={() => setDstDeployTaskId(null)}
                    />
                  </div>

                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">集群目录名 (Cluster)</span>
                      <input
                        value={dstClusterName}
                        onChange={(e) => setDstClusterName(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">房间名称</span>
                      <input
                        value={dstRoomName}
                        onChange={(e) => setDstRoomName(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">进房密码</span>
                      <input
                        value={dstPassword}
                        onChange={(e) => setDstPassword(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                  </div>

                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-4">
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">游戏模式</span>
                      <select
                        value={dstGameMode}
                        onChange={(e) =>
                          setDstGameMode(e.target.value as "survival" | "endless" | "wilderness")
                        }
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      >
                        <option value="survival">生存 (survival)</option>
                        <option value="endless">无尽 (endless)</option>
                        <option value="wilderness">荒野 (wilderness)</option>
                      </select>
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">最大人数</span>
                      <input
                        type="number"
                        min={1}
                        max={16}
                        value={dstMaxPlayers}
                        onChange={(e) => setDstMaxPlayers(Number(e.target.value) || 6)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">Master 端口</span>
                      <input
                        type="number"
                        value={dstMasterPort}
                        onChange={(e) => setDstMasterPort(Number(e.target.value) || 10999)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">Caves 端口</span>
                      <input
                        type="number"
                        value={dstCavesPort}
                        onChange={(e) => setDstCavesPort(Number(e.target.value) || 11000)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                  </div>

                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                    <label className="block">
                      <div className="flex items-center justify-between">
                        <span className="text-xs font-medium text-slate-600">
                          Klei Cluster Token（仅存本机）
                        </span>
                        <a
                          href="https://accounts.klei.com/account/game/servers?game=DontStarveTogether"
                          target="_blank"
                          rel="noreferrer"
                          className="inline-flex items-center gap-1 text-[11px] font-medium text-sky-600 hover:underline"
                        >
                          免费申请 Token <ExternalLink className="h-3 w-3" />
                        </a>
                      </div>
                      <input
                        type="password"
                        placeholder="pds-g^KU_...（离线局域网可留空）"
                        value={dstToken}
                        onChange={(e) => setDstToken(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">房间简介</span>
                      <input
                        value={dstDesc}
                        onChange={(e) => setDstDesc(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                  </div>

                  <div className="flex flex-wrap items-center gap-5 text-xs text-slate-700">
                    <label className="inline-flex cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        checked={dstEnableCaves}
                        onChange={(e) => setDstEnableCaves(e.target.checked)}
                        className="rounded border-slate-300 text-sky-600"
                      />
                      开启洞穴 (Master {dstMasterPort} + Caves {dstCavesPort})
                    </label>
                    <label className="inline-flex cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        checked={dstLanOnly}
                        onChange={(e) => setDstLanOnly(e.target.checked)}
                        className="rounded border-slate-300 text-sky-600"
                      />
                      仅局域网集群
                    </label>
                    <label className="inline-flex cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        checked={dstPvp}
                        onChange={(e) => setDstPvp(e.target.checked)}
                        className="rounded border-slate-300 text-sky-600"
                      />
                      开启 PvP
                    </label>
                    <label className="inline-flex cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        checked={dstStartProcess}
                        onChange={(e) => setDstStartProcess(e.target.checked)}
                        className="rounded border-slate-300 text-sky-600"
                      />
                      同时启动本机专用服进程
                    </label>
                  </div>

                  <div className="flex flex-wrap items-center gap-3 pt-1">
                    <button
                      onClick={handleCreateDstRoom}
                      disabled={busy || !inTauri}
                      className="inline-flex items-center gap-2 rounded-2xl bg-gradient-to-r from-sky-600 to-indigo-600 px-6 py-2.5 text-sm font-semibold text-white shadow-md shadow-sky-200 transition hover:from-sky-500 hover:to-indigo-500 disabled:opacity-50"
                    >
                      <Zap className="h-4 w-4" />
                      {busy ? "启动中..." : `一键打通联机通道（${activeChannelId}）`}
                    </button>
                    <button
                      onClick={handlePreviewDstCfg}
                      disabled={busy || !inTauri}
                      className="rounded-2xl border border-slate-200 bg-white px-4 py-2.5 text-xs font-medium text-slate-700 shadow-sm hover:bg-slate-50 disabled:opacity-50"
                    >
                      仅生成配置预览
                    </button>
                  </div>

                  {dstPreview && (
                    <pre className="max-h-52 overflow-y-auto rounded-2xl border border-slate-200 bg-slate-900 p-3.5 font-mono text-xs text-emerald-300 whitespace-pre-wrap">
                      {dstPreview}
                    </pre>
                  )}
                </div>
              ) : game.appid === 730 ? (
                /* ==================== CS2 Rule & cs-lan-relay Script Integration ==================== */
                <div className="space-y-4 rounded-3xl border border-slate-200/80 bg-white p-6 shadow-sm">
                  <div>
                    <h3 className="text-base font-semibold text-slate-900">
                      《CS2》官方独立专用服与私有地图向导（复用 cs-lan-relay 脚本）
                    </h3>
                    <p className="mt-1 text-xs text-slate-500">
                      仅托管官方独立专用服与合法 +connect 参数，绝不注入、不修改客户端文件。
                    </p>
                  </div>

                  <div className="space-y-2.5 rounded-2xl border border-sky-200/80 bg-sky-50/60 p-4 text-xs">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="space-y-0.5">
                        <div className="font-semibold text-sky-900">
                          脚本目录 ({cs2ScriptsDir})：
                          {env?.cs2.scripts_found ? (
                            <span className="text-emerald-700">已就绪</span>
                          ) : (
                            <span className="text-amber-700">未检测到脚本</span>
                          )}
                        </div>
                        <div className="text-slate-600">
                          CS2 专用服 ({cs2DsDir})：
                          {env?.cs2.cs2_exe_exists ? (
                            <span className="text-emerald-700">cs2.exe 已就绪</span>
                          ) : (
                            <span className="text-amber-700">未安装（需 ≥ 90 GB 磁盘空间）</span>
                          )}
                        </div>
                      </div>
                      <div className="flex flex-wrap gap-2">
                        <button
                          onClick={() => handleRunCs2Script("install_dry_run")}
                          disabled={!inTauri}
                          className="rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-medium text-slate-700 shadow-sm hover:bg-slate-50 disabled:opacity-50"
                        >
                          预检脚本 (DryRun)
                        </button>
                        <button
                          onClick={() => handleRunCs2Script("install")}
                          disabled={!inTauri}
                          className="inline-flex items-center gap-1.5 rounded-xl bg-sky-600 px-3 py-1.5 font-semibold text-white shadow-sm hover:bg-sky-500 disabled:opacity-50"
                        >
                          <Download className="h-3.5 w-3.5" />
                          安装 / 更新专用服
                        </button>
                      </div>
                    </div>
                    <TaskProgressCard
                      taskId={cs2TaskId}
                      onComplete={handleTaskComplete}
                      onDismiss={() => setCs2TaskId(null)}
                    />
                  </div>

                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">房间名称</span>
                      <input
                        value={cs2RoomName}
                        onChange={(e) => setCs2RoomName(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">进服密码</span>
                      <input
                        value={cs2Password}
                        onChange={(e) => setCs2Password(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <div className="flex items-center justify-between">
                        <span className="text-xs font-medium text-slate-600">Steam GSLT (730)</span>
                        <a
                          href="https://steamcommunity.com/dev/managegameservers"
                          target="_blank"
                          rel="noreferrer"
                          className="inline-flex items-center gap-1 text-[11px] font-medium text-sky-600 hover:underline"
                        >
                          申请 <ExternalLink className="h-3 w-3" />
                        </a>
                      </div>
                      <input
                        type="password"
                        placeholder="仅存本机"
                        value={cs2Gslt}
                        onChange={(e) => setCs2Gslt(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                  </div>

                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-4">
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">地图名</span>
                      <input
                        value={cs2Map}
                        onChange={(e) => setCs2Map(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">创意工坊 ID</span>
                      <input
                        value={cs2WorkshopId}
                        placeholder="留空走本地地图"
                        onChange={(e) => setCs2WorkshopId(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">最大人数</span>
                      <input
                        type="number"
                        min={2}
                        max={32}
                        value={cs2MaxPlayers}
                        onChange={(e) => setCs2MaxPlayers(Number(e.target.value) || 10)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">UDP 端口</span>
                      <input
                        type="number"
                        value={cs2Port}
                        onChange={(e) => setCs2Port(Number(e.target.value) || 27015)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                  </div>

                  <div className="flex flex-wrap items-center gap-5 text-xs text-slate-700">
                    <label className="inline-flex cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        checked={cs2VacSecure}
                        onChange={(e) => setCs2VacSecure(e.target.checked)}
                        className="rounded border-slate-300 text-sky-600"
                      />
                      启用 VAC (-secure)
                    </label>
                    <label className="inline-flex cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        checked={cs2SvLan}
                        onChange={(e) => setCs2SvLan(e.target.checked)}
                        className="rounded border-slate-300 text-sky-600"
                      />
                      sv_lan 1（纯虚拟局域网免 GSLT）
                    </label>
                    <label className="inline-flex cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        checked={cs2StartProcess}
                        onChange={(e) => setCs2StartProcess(e.target.checked)}
                        className="rounded border-slate-300 text-sky-600"
                      />
                      同时启动专用服进程
                    </label>
                  </div>

                  <button
                    onClick={handleCreateCs2Room}
                    disabled={busy || !inTauri}
                    className="inline-flex items-center gap-2 rounded-2xl bg-gradient-to-r from-sky-600 to-indigo-600 px-6 py-2.5 text-sm font-semibold text-white shadow-md shadow-sky-200 transition hover:from-sky-500 hover:to-indigo-500 disabled:opacity-50"
                  >
                    <Zap className="h-4 w-4" />
                    {busy ? "启动中..." : `一键开服（${activeChannelId}）`}
                  </button>

                  {/* Private .vpk Map Sync Panel */}
                  <div className="space-y-2.5 rounded-2xl border border-slate-200/80 bg-slate-50/70 p-4 text-xs">
                    <div className="flex items-center gap-1.5 font-semibold text-slate-800">
                      <FolderSync className="h-4 w-4 text-sky-600" />
                      <span>私有 .vpk 地图 SHA-256 同步（复用 sync_maps.ps1）</span>
                    </div>
                    <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                      <input
                        value={cs2MapsFilter}
                        placeholder="地图过滤如 my_map.vpk"
                        onChange={(e) => setCs2MapsFilter(e.target.value)}
                        className="rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-mono text-xs text-slate-700"
                      />
                      <input
                        value={cs2BaseUrl}
                        placeholder="房主分发 BaseUrl（可选）"
                        onChange={(e) => setCs2BaseUrl(e.target.value)}
                        className="rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-mono text-xs text-slate-700"
                      />
                      <input
                        value={cs2ManifestUrl}
                        placeholder="Manifest URL（可选）"
                        onChange={(e) => setCs2ManifestUrl(e.target.value)}
                        className="rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-mono text-xs text-slate-700"
                      />
                    </div>
                    <div className="flex flex-wrap items-center gap-2">
                      <input
                        value={cs2ClientMapsDir}
                        placeholder="客户端 game\csgo\maps 目录"
                        onChange={(e) => setCs2ClientMapsDir(e.target.value)}
                        className="flex-1 min-w-[220px] rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-mono text-xs text-slate-700"
                      />
                      <button
                        onClick={() => handleRunCs2Script("sync_maps_generate", false)}
                        disabled={!inTauri}
                        className="rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-medium text-slate-700 hover:bg-slate-100 disabled:opacity-50"
                      >
                        生成清单
                      </button>
                      <button
                        onClick={() => handleRunCs2Script("sync_maps_client", true)}
                        disabled={!inTauri}
                        className="rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-medium text-slate-700 hover:bg-slate-100 disabled:opacity-50"
                      >
                        预检同步
                      </button>
                      <button
                        onClick={() => handleRunCs2Script("sync_maps_client", false)}
                        disabled={!inTauri}
                        className="rounded-xl bg-emerald-600 px-3 py-1.5 font-semibold text-white hover:bg-emerald-500 disabled:opacity-50"
                      >
                        同步地图
                      </button>
                    </div>
                  </div>
                </div>
              ) : isHijackMode ? (
                /* ==================== Steam P2P Virtual LAN Hijack (RoR2 / DRG / Lethal Company) ==================== */
                <ChannelHijackPanel
                  game={game}
                  settings={settings}
                  env={env}
                  onSessionUpdate={onSessionUpdate}
                  onHijackStatusChange={onHijackStatusChange}
                  onRefreshEnv={onRefreshEnv}
                  onNotify={onNotify}
                />
              ) : (
                /* ==================== Generic One-Click Tunnel Wizard (Valheim / Terraria / Stardew / Factorio / Barotrauma) ==================== */
                <div className="space-y-4 rounded-3xl border border-slate-200/80 bg-white p-6 shadow-sm">
                  <div className="flex flex-wrap items-start justify-between gap-3">
                    <div>
                      <div className="flex items-center gap-2">
                        <Sparkles className="h-4.5 w-4.5 text-sky-600" />
                        <h3 className="text-base font-semibold text-slate-900">
                          《{game.name}》一键打通联机通道
                        </h3>
                      </div>
                      <p className="mt-1 text-xs text-slate-500">
                        {hasOfficialDs
                          ? "支持在游戏内直接开房，或使用官方专用服；点击下方按钮即可通过所选通道（自建中转 / 樱花FRP / 向日葵手动通道 / 虚拟网）生成房间码发给好友。"
                          : "无需安装独立专用服！先在游戏内创建联机房，再点击下方按钮一键打通所选联机通道并生成房间码。"}
                      </p>
                    </div>
                  </div>

                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">房间备注名</span>
                      <input
                        value={genericRoomName}
                        onChange={(e) => setGenericRoomName(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3.5 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">游戏监听端口</span>
                      <input
                        type="number"
                        value={genericPort}
                        onChange={(e) => setGenericPort(Number(e.target.value) || 2456)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3.5 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                    <label className="block">
                      <span className="text-xs font-medium text-slate-600">房间密码（可选）</span>
                      <input
                        value={genericPassword}
                        placeholder="若游戏内设了密码可填此备注"
                        onChange={(e) => setGenericPassword(e.target.value)}
                        className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3.5 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                    </label>
                  </div>

                  {/* Optional Official DS Deploy Bar for Valheim / Terraria / Barotrauma */}
                  {hasOfficialDs && game.rule?.deployment.ds_appid && (
                    <div className="space-y-2 rounded-2xl border border-slate-200/80 bg-slate-50/70 p-4 text-xs">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div>
                          <div className="font-semibold text-slate-800">
                            可选：部署官方独立专用服（AppID {game.rule.deployment.ds_appid} · 约{" "}
                            {game.rule.deployment.min_disk_gb ?? 2} GB）
                          </div>
                          <div className="text-[11px] text-slate-500">
                            若只想房主游戏内直接建房，可跳过此步直接点击下方「一键打通联机通道」。
                          </div>
                        </div>
                        <button
                          onClick={handleDeployGenericDs}
                          disabled={!inTauri}
                          className="inline-flex items-center gap-1.5 rounded-xl border border-sky-200 bg-white px-3 py-1.5 font-medium text-sky-700 shadow-sm hover:bg-sky-50 disabled:opacity-50"
                        >
                          <Download className="h-3.5 w-3.5" />
                          SteamCMD 部署专用服
                        </button>
                      </div>
                      <input
                        value={genericDsDir}
                        onChange={(e) => setGenericDsDir(e.target.value)}
                        className="w-full rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-mono text-xs text-slate-700"
                      />
                      <TaskProgressCard
                        taskId={genericDsTaskId}
                        onComplete={handleTaskComplete}
                        onDismiss={() => setGenericDsTaskId(null)}
                      />
                    </div>
                  )}

                  <div className="flex flex-wrap items-center gap-3 pt-1">
                    <button
                      onClick={handleCreateGenericRoom}
                      disabled={busy || !inTauri}
                      className="inline-flex items-center gap-2 rounded-2xl bg-gradient-to-r from-sky-600 to-indigo-600 px-6 py-2.5 text-sm font-semibold text-white shadow-md shadow-sky-200 transition hover:from-sky-500 hover:to-indigo-500 disabled:opacity-50"
                    >
                      <Zap className="h-4 w-4" />
                      {busy ? "正在打通通道..." : `一键打通联机通道（${activeChannelId}）`}
                    </button>
                    <button
                      onClick={onOpenChannelSettings}
                      className="rounded-2xl border border-slate-200 bg-white px-4 py-2.5 text-xs font-medium text-slate-700 shadow-sm hover:border-sky-300 hover:text-sky-700"
                    >
                      切换 / 配置樱花FRP或手动通道
                    </button>
                  </div>

                  {game.rule && game.rule.join_experience.friend_steps_zh.length > 0 && (
                    <div className="space-y-1.5 rounded-2xl border border-slate-200/80 bg-slate-50/70 p-4 text-xs text-slate-600">
                      <div className="font-semibold text-slate-800">联机操作步骤：</div>
                      {game.rule.join_experience.friend_steps_zh.map((step, i) => (
                        <div key={i}>
                          {i + 1}. {step}
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )
            ) : (
              /* ==================== Join Room Ticket Panel ==================== */
              <div className="space-y-4 rounded-3xl border border-slate-200/80 bg-white p-6 shadow-sm">
                <div>
                  <h3 className="text-base font-semibold text-slate-900">粘贴房间码一键加入</h3>
                  <p className="mt-1 text-xs text-slate-500">
                    自动识别房主发来的自建中转、樱花 FRP / 向日葵手动通道、公网 IPv6 或 EasyTier 虚拟局域网配置并输出直连地址。
                  </p>
                </div>

                <textarea
                  rows={3}
                  placeholder="在此粘贴房主发来的 SR1-... 房间码"
                  value={ticketRaw}
                  onChange={(e) => handleDecodeTicket(e.target.value)}
                  className="w-full rounded-2xl border border-slate-200 bg-slate-50/70 p-3.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                />

                {decodedTicket && (
                  <div className="space-y-1.5 rounded-2xl border border-sky-200 bg-sky-50/70 p-4 text-xs">
                    <div className="font-semibold text-sky-900">
                      房间预览：{decodedTicket.room_name}（AppID {decodedTicket.appid}）
                    </div>
                    {decodedTicket.manual_host && decodedTicket.manual_port ? (
                      <div className="font-mono text-teal-700">
                        手动/转发入口：{decodedTicket.manual_host}:{decodedTicket.manual_port} (
                        {(decodedTicket.manual_protocol ?? "udp").toUpperCase()})
                        {decodedTicket.manual_note ? ` · ${decodedTicket.manual_note}` : ""}
                      </div>
                    ) : (
                      <div className="text-slate-700">
                        中转节点：{decodedTicket.frp_server_addr}:{decodedTicket.frp_server_port} ·
                        代理 {decodedTicket.frp_proxy_name}
                      </div>
                    )}
                    <div className="text-slate-500">
                      推荐通道：{decodedTicket.preferred_channel} · 房主 IPv6：
                      {decodedTicket.host_ipv6 ?? "未提供"}
                    </div>
                  </div>
                )}

                <div className="flex flex-wrap items-center gap-3">
                  <select
                    value={channelOverride}
                    onChange={(e) => setChannelOverride(e.target.value)}
                    className="rounded-xl border border-slate-200 bg-slate-50/70 px-3.5 py-2 text-xs text-slate-700 focus:border-sky-400 focus:bg-white focus:outline-none"
                  >
                    <option value="">自动使用房主推荐通道</option>
                    {game.rule!.channels.supported.includes("frp") && (
                      <option value="frp-default">强制走默认自建中转 (SUDP)</option>
                    )}
                    {(game.rule!.channels.supported.includes("ipv6_direct") ||
                      game.rule!.channels.supported.includes("ipv6_via_local_proxy")) && (
                      <option value="ipv6-direct">强制走公网 IPv6 直连</option>
                    )}
                    {game.rule!.channels.supported.includes("p2p_vlan_hijack") && (
                      <option value="p2p-vlan-hijack">强制 P2P 虚拟局域网劫持</option>
                    )}
                    {supportsEasyTier && (
                      <option value="vlan-easytier">强制走 EasyTier 虚拟局域网</option>
                    )}
                    {settings?.manual_channels.map((mc) => (
                      <option key={mc.id} value={`manual-${mc.id}`}>
                        手动通道：{mc.name}
                      </option>
                    ))}
                    {settings?.custom_frpc_profiles.map((fp) => (
                      <option key={fp.id} value={`cfrp-${fp.id}`}>
                        自定义 frpc：{fp.name}
                      </option>
                    ))}
                  </select>
                  <button
                    onClick={handleJoinRoom}
                    disabled={busy || !ticketRaw.trim() || !inTauri}
                    className="inline-flex items-center gap-1.5 rounded-2xl bg-emerald-600 px-5 py-2 text-xs font-semibold text-white shadow-sm transition hover:bg-emerald-500 disabled:opacity-50"
                  >
                    <Play className="h-3.5 w-3.5" />
                    {busy ? "建立通道中..." : "一键加入并打通通道"}
                  </button>
                </div>

                <div className="space-y-1 rounded-2xl border border-slate-200/80 bg-slate-50/70 p-4 text-xs text-slate-600">
                  <div className="font-semibold text-slate-800">好友进房步骤：</div>
                  {game.rule!.join_experience.friend_steps_zh.map((step, i) => (
                    <div key={i}>
                      {i + 1}. {step}
                    </div>
                  ))}
                </div>
              </div>
            )}

            {/* EasyTier Helper Card */}
            {supportsEasyTier && (
              <div className="space-y-3 rounded-3xl border border-slate-200/80 bg-white p-5 shadow-sm">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2 text-xs font-semibold text-slate-800">
                    <Network className="h-4 w-4 text-indigo-600" />
                    <span>EasyTier 虚拟局域网通道（安装包内置 · 支持 UDP 广播中继）</span>
                  </div>
                  <div className="flex items-center gap-2">
                    {env && !env.easytier.installed && (
                      <button
                        onClick={handlePrepareEasyTierQuick}
                        disabled={!inTauri}
                        className="inline-flex items-center gap-1 rounded-xl bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white shadow-sm hover:bg-indigo-500 disabled:opacity-50"
                      >
                        <Download className="h-3 w-3" />
                        下载兜底 EasyTier
                      </button>
                    )}
                    <button
                      onClick={handleGenEasyTier}
                      disabled={!inTauri}
                      className="rounded-xl border border-slate-200 bg-slate-50 px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-100 disabled:opacity-50"
                    >
                      生成当前游戏配置
                    </button>
                  </div>
                </div>

                {env && (
                  <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-slate-500">
                    <span>
                      状态：
                      {env.easytier.installed
                        ? `已就绪 (${env.easytier.version ?? "ok"} · ${env.easytier.source_label} · wintun=${env.easytier.wintun_present ? "OK" : "缺失"})`
                        : "未检测到"}
                    </span>
                    <label className="inline-flex cursor-pointer items-center gap-1.5 text-slate-700 shrink-0">
                      <input
                        type="checkbox"
                        checked={etEnableBroadcast}
                        onChange={(e) => setEtEnableBroadcast(e.target.checked)}
                        className="rounded border-slate-300 text-indigo-600"
                      />
                      启用 UDP 广播中继
                    </label>
                  </div>
                )}

                <TaskProgressCard
                  taskId={etDlTaskId}
                  onComplete={handleTaskComplete}
                  onDismiss={() => setEtDlTaskId(null)}
                />

                {etConfig && (
                  <div className="space-y-2">
                    <div className="flex items-center justify-between text-[11px] text-slate-500">
                      <span>
                        虚拟 IP: <code className="text-indigo-700">{etConfig.virtual_ip}</code> (
                        {etConfig.subnet})
                      </span>
                      <button
                        onClick={() => copyText("et-toml", etConfig.config_toml)}
                        className="font-medium text-sky-600 hover:text-sky-700"
                      >
                        {copiedKey === "et-toml" ? "已复制 TOML" : "复制 TOML"}
                      </button>
                    </div>
                    <pre className="max-h-40 overflow-y-auto rounded-2xl border border-slate-200 bg-slate-900 p-3 font-mono text-[11px] text-slate-200">
                      {etConfig.config_toml}
                    </pre>
                  </div>
                )}
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

function NoDsChannelMatrixCard({
  title,
  subtitle,
  rows,
}: {
  title: string;
  subtitle: string;
  rows: ChannelAvailabilityRow[];
}) {
  return (
    <div className="space-y-3 rounded-3xl border border-slate-200/80 bg-white p-5 shadow-sm">
      <div>
        <div className="text-xs font-semibold text-slate-800">{title}</div>
        <div className="mt-0.5 text-[11px] text-slate-500">{subtitle}</div>
      </div>
      <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
        {rows.map((row) => (
          <div
            key={row.id}
            className={`rounded-2xl border p-3.5 text-xs ${
              row.available
                ? "border-emerald-200/90 bg-emerald-50/50"
                : "border-slate-200/80 bg-slate-50/70"
            }`}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="inline-flex items-center gap-1.5 font-semibold text-slate-800">
                {row.available ? (
                  <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-600" />
                ) : (
                  <XCircle className="h-3.5 w-3.5 shrink-0 text-rose-500" />
                )}
                {row.name}
              </span>
              <span
                className={`shrink-0 rounded-full border px-2 py-0.5 text-[10px] font-semibold ${
                  row.available
                    ? "border-emerald-200 bg-white text-emerald-700"
                    : "border-rose-200 bg-rose-50 text-rose-600"
                }`}
              >
                {row.statusLabel}
              </span>
            </div>
            <p className="mt-1.5 leading-relaxed text-[11px] text-slate-600">{row.reason}</p>
          </div>
        ))}
      </div>
    </div>
  );
}
