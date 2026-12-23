import { useCallback, useState } from "react";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Download,
  FileCode2,
  FolderCog,
  PackageCheck,
  Plus,
  Radio,
  Save,
  Server,
  ShieldCheck,
  Sparkles,
  Trash2,
  Upload,
  X,
  XCircle,
} from "lucide-react";
import { api, isTauriRuntime } from "../api";
import type {
  AppSettings,
  ChannelMetrics,
  CustomFrpcProfile,
  EnvironmentCheck,
  ManualChannelConfig,
  ParsedFrpcTomlPreview,
  TaskProgress,
} from "../types";
import { TaskProgressCard } from "./TaskProgressCard";

export type SettingsTab = "channels" | "components" | "paths";

interface SettingsModalProps {
  settings: AppSettings;
  env: EnvironmentCheck | null;
  initialTab?: SettingsTab;
  onSave: (s: AppSettings, closeAfter?: boolean) => Promise<void>;
  onSelectChannel?: (channelId: string) => void;
  onRefreshEnv: () => Promise<void>;
  onNotify: (msg: string, isError?: boolean) => void;
  onClose: () => void;
}

const PROVIDER_LABELS: Record<string, { label: string; cls: string }> = {
  sakura_frp: { label: "樱花 FRP", cls: "bg-pink-50 text-pink-700 border-pink-200" },
  sunlogin: { label: "向日葵", cls: "bg-amber-50 text-amber-700 border-amber-200" },
  port_forward: { label: "端口转发", cls: "bg-teal-50 text-teal-700 border-teal-200" },
  custom: { label: "手动通道", cls: "bg-slate-100 text-slate-700 border-slate-200" },
};

function makeId(prefix: string): string {
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
}

export function SettingsModal({
  settings,
  env,
  initialTab = "channels",
  onSave,
  onSelectChannel,
  onRefreshEnv,
  onNotify,
  onClose,
}: SettingsModalProps) {
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [draft, setDraft] = useState<AppSettings>(() => JSON.parse(JSON.stringify(settings)));
  const [extraLibsText, setExtraLibsText] = useState(settings.extra_steam_libraries.join("\n"));
  const [saving, setSaving] = useState(false);

  // Quick SakuraFrp / external host:port registration
  const [quickEndpoint, setQuickEndpoint] = useState("");
  const [quickProto, setQuickProto] = useState<"udp" | "tcp" | "both">("udp");
  const [quickLocalPort, setQuickLocalPort] = useState("2456");

  // Full manual channel form
  const [mName, setMName] = useState("");
  const [mProvider, setMProvider] = useState<"sakura_frp" | "sunlogin" | "port_forward" | "custom">(
    "sakura_frp"
  );
  const [mProtocol, setMProtocol] = useState<"udp" | "tcp" | "both">("udp");
  const [mHost, setMHost] = useState("");
  const [mRemotePort, setMRemotePort] = useState("2456");
  const [mLocalPort, setMLocalPort] = useState("2456");
  const [mToken, setMToken] = useState("");
  const [mNote, setMNote] = useState("");

  // Custom frpc profile form
  const [fMode, setFMode] = useState<"form" | "raw_toml">("form");
  const [fPreset, setFPreset] = useState<"sakura_frp" | "self_hosted" | "generic_frpc">(
    "sakura_frp"
  );
  const [fName, setFName] = useState("");
  const [fServerAddr, setFServerAddr] = useState("");
  const [fServerPort, setFServerPort] = useState("7000");
  const [fAuthToken, setFAuthToken] = useState("");
  const [fTransport, setFTransport] = useState<"tcp" | "quic" | "kcp">("tcp");
  const [fProxyType, setFProxyType] = useState<
    "udp" | "tcp" | "sudp" | "stcp" | "visitor_sudp" | "visitor_stcp"
  >("udp");
  const [fProxyName, setFProxyName] = useState("game-tunnel");
  const [fLocalPort, setFLocalPort] = useState("2456");
  const [fRemotePort, setFRemotePort] = useState("24560");
  const [fSecretKey, setFSecretKey] = useState("");
  const [fServerName, setFServerName] = useState("");
  const [fBindPort, setFBindPort] = useState("2456");
  const [fRawToml, setFRawToml] = useState("");
  const [fNote, setFNote] = useState("");
  const [tomlPreview, setTomlPreview] = useState<ParsedFrpcTomlPreview | null>(null);

  // Per-channel health probe state
  const [probeMap, setProbeMap] = useState<Record<string, ChannelMetrics>>({});
  const [probingId, setProbingId] = useState<string | null>(null);

  // Sidecar download fallback tasks
  const [frpcTaskId, setFrpcTaskId] = useState<string | null>(null);
  const [etTaskId, setEtTaskId] = useState<string | null>(null);

  const inTauri = isTauriRuntime();

  const buildPayload = useCallback(
    (source: AppSettings): AppSettings => {
      const libs = extraLibsText
        .split(/\r?\n/)
        .map((x) => x.trim())
        .filter(Boolean);
      return { ...source, extra_steam_libraries: libs };
    },
    [extraLibsText]
  );

  const handleSave = async () => {
    setSaving(true);
    try {
      await onSave(buildPayload(draft), true);
      onClose();
    } finally {
      setSaving(false);
    }
  };

  const handleProbeChannel = async (channelId: string, nextDraft?: AppSettings) => {
    if (!inTauri) {
      onNotify("浏览器预览模式无法执行真实网络探针，请在桌面客户端中测试。", true);
      return;
    }
    setProbingId(channelId);
    try {
      // Persist draft first so Rust probe reads latest host/port/token
      await onSave(buildPayload(nextDraft ?? draft), false);
      const res = await api.probeSingleChannel(channelId);
      setProbeMap((prev) => ({ ...prev, [channelId]: res }));
      onNotify(`${res.label}：${res.detail}`, !res.reachable);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setProbingId(null);
    }
  };

  const handleQuickRegisterSakura = () => {
    const raw = quickEndpoint.trim().replace(/^https?:\/\//i, "");
    const idx = raw.lastIndexOf(":");
    if (idx <= 0 || idx === raw.length - 1) {
      onNotify("请输入正确的「外网地址:端口」，例如 cn-hk-bgp.natfrp.cloud:24567", true);
      return;
    }
    const host = raw.slice(0, idx).replace(/^\[|\]$/g, "").trim();
    const port = Number(raw.slice(idx + 1).trim());
    if (!host || !Number.isInteger(port) || port < 1 || port > 65535) {
      onNotify("端口必须是 1~65535 之间的整数", true);
      return;
    }
    const localPort = Number(quickLocalPort) || port;
    const item: ManualChannelConfig = {
      id: makeId("sakura"),
      name: `樱花 FRP (${host}:${port})`,
      provider_tag: "sakura_frp",
      protocol: quickProto,
      remote_host: host,
      remote_port: port,
      local_port: localPort,
      token: "",
      note: "由樱花 FRP 客户端隧道外网地址一键登记",
    };
    setDraft((prev) => ({
      ...prev,
      manual_channels: [...prev.manual_channels, item],
    }));
    setQuickEndpoint("");
    onNotify(`已登记手动通道「${item.name}」，点击底部「保存设置」或直接「测速」生效`);
  };

  const handleAddManualChannel = () => {
    const host = mHost.trim();
    const rPort = Number(mRemotePort);
    const lPort = Number(mLocalPort) || rPort;
    if (!host) {
      onNotify("请填写外部主机名或 IP", true);
      return;
    }
    if (!Number.isInteger(rPort) || rPort < 1 || rPort > 65535) {
      onNotify("外部端口必须为 1~65535 整数", true);
      return;
    }
    const item: ManualChannelConfig = {
      id: makeId("mc"),
      name:
        mName.trim() ||
        `${PROVIDER_LABELS[mProvider]?.label ?? "手动通道"} (${host}:${rPort})`,
      provider_tag: mProvider,
      protocol: mProtocol,
      remote_host: host,
      remote_port: rPort,
      local_port: lPort,
      token: mToken.trim(),
      note: mNote.trim(),
    };
    setDraft((prev) => ({
      ...prev,
      manual_channels: [...prev.manual_channels, item],
    }));
    setMName("");
    setMHost("");
    setMToken("");
    setMNote("");
    onNotify(`已添加手动通道「${item.name}」`);
  };

  const handleDeleteManual = (id: string) => {
    setDraft((prev) => ({
      ...prev,
      manual_channels: prev.manual_channels.filter((x) => x.id !== id),
    }));
  };

  const handleParseToml = async () => {
    if (!fRawToml.trim()) {
      onNotify("请先粘贴或上传 frpc.toml 配置内容", true);
      return;
    }
    if (!inTauri) {
      onNotify("已加载 frpc.toml 内容（桌面客户端中将执行完整 TOML 语法解析校验）");
      return;
    }
    try {
      const preview = await api.parseFrpcToml(fRawToml);
      setTomlPreview(preview);
      if (preview.valid) {
        if (!fName.trim() && preview.server_addr) {
          setFName(`frpc (${preview.server_addr}:${preview.server_port ?? 7000})`);
        }
        onNotify(preview.summary);
      } else {
        onNotify(preview.summary, true);
      }
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleImportTomlFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const text = await file.text();
    setFRawToml(text);
    setFMode("raw_toml");
    if (!fName.trim()) {
      setFName(file.name.replace(/\.(toml|ini)$/i, ""));
    }
    if (inTauri) {
      try {
        const preview = await api.parseFrpcToml(text);
        setTomlPreview(preview);
        onNotify(`已导入 ${file.name}：${preview.summary}`, !preview.valid);
      } catch (err) {
        onNotify(String(err), true);
      }
    } else {
      onNotify(`已导入 ${file.name}`);
    }
    e.target.value = "";
  };

  const handleAddCustomFrpc = () => {
    if (fMode === "raw_toml") {
      if (!fRawToml.trim()) {
        onNotify("请先粘贴或导入 frpc.toml 配置", true);
        return;
      }
      const item: CustomFrpcProfile = {
        id: makeId("frpc"),
        name: fName.trim() || `导入 frpc 配置 (${tomlPreview?.server_addr ?? "TOML"})`,
        preset: fPreset,
        mode: "raw_toml",
        server_addr: tomlPreview?.server_addr ?? "",
        server_port: tomlPreview?.server_port ?? 7000,
        auth_token: "",
        transport: "tcp",
        proxy_type: tomlPreview?.primary_type ?? "udp",
        proxy_name: "imported",
        local_ip: "127.0.0.1",
        local_port: Number(fLocalPort) || 2456,
        remote_port: tomlPreview?.suggested_port ?? null,
        secret_key: "",
        server_name: "",
        bind_port: null,
        raw_toml: fRawToml,
        note: fNote.trim() || tomlPreview?.summary || "导入 frpc.toml",
      };
      setDraft((prev) => ({
        ...prev,
        custom_frpc_profiles: [...prev.custom_frpc_profiles, item],
      }));
      setFName("");
      setFRawToml("");
      setFNote("");
      setTomlPreview(null);
      onNotify(`已添加自定义 frpc 配置「${item.name}」`);
      return;
    }

    const addr = fServerAddr.trim();
    const sPort = Number(fServerPort);
    if (!addr || !Number.isInteger(sPort) || sPort < 1 || sPort > 65535) {
      onNotify("请填写有效的 serverAddr 与 serverPort", true);
      return;
    }
    const isVisitor = fProxyType.startsWith("visitor_");
    const item: CustomFrpcProfile = {
      id: makeId("frpc"),
      name:
        fName.trim() ||
        `${fPreset === "sakura_frp" ? "樱花 FRP" : "frpc"} (${addr}:${sPort} · ${fProxyType})`,
      preset: fPreset,
      mode: "form",
      server_addr: addr,
      server_port: sPort,
      auth_token: fAuthToken.trim(),
      transport: fTransport,
      proxy_type: fProxyType,
      proxy_name: fProxyName.trim() || "game-tunnel",
      local_ip: "127.0.0.1",
      local_port: Number(fLocalPort) || 2456,
      remote_port: !isVisitor && fRemotePort.trim() ? Number(fRemotePort) : null,
      secret_key: fSecretKey.trim(),
      server_name: fServerName.trim(),
      bind_port: isVisitor && fBindPort.trim() ? Number(fBindPort) : null,
      raw_toml: "",
      note: fNote.trim(),
    };
    setDraft((prev) => ({
      ...prev,
      custom_frpc_profiles: [...prev.custom_frpc_profiles, item],
    }));
    setFName("");
    setFNote("");
    onNotify(`已添加 frpc 配置「${item.name}」`);
  };

  const handleDeleteCustomFrpc = (id: string) => {
    setDraft((prev) => ({
      ...prev,
      custom_frpc_profiles: prev.custom_frpc_profiles.filter((x) => x.id !== id),
    }));
  };

  const handlePrepareFrpc = async () => {
    try {
      const tid = await api.startPrepareFrpc(draft.frp_mirror_url);
      setFrpcTaskId(tid);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handlePrepareEasyTier = async () => {
    try {
      const tid = await api.startPrepareEasyTier(draft.easytier_mirror_url);
      setEtTaskId(tid);
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleFrpcDone = useCallback(
    async (task: TaskProgress) => {
      if (task.stage === "completed" && task.result_path) {
        setDraft((prev) => ({ ...prev, frpc_path: task.result_path! }));
        onNotify(task.message);
        await onRefreshEnv();
      } else if (task.stage === "failed") {
        onNotify(task.message, true);
      }
    },
    [onNotify, onRefreshEnv]
  );

  const handleEtDone = useCallback(
    async (task: TaskProgress) => {
      if (task.stage === "completed" && task.result_path) {
        setDraft((prev) => ({ ...prev, easytier_path: task.result_path! }));
        onNotify(task.message);
        await onRefreshEnv();
      } else if (task.stage === "failed") {
        onNotify(task.message, true);
      }
    },
    [onNotify, onRefreshEnv]
  );

  const isVisitorType = fProxyType === "visitor_sudp" || fProxyType === "visitor_stcp";
  const isSecretType =
    fProxyType === "sudp" || fProxyType === "stcp" || isVisitorType;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-slate-900/35 p-4 backdrop-blur-sm">
      <div className="flex max-h-[90vh] w-full max-w-4xl flex-col overflow-hidden rounded-3xl border border-slate-200 bg-white shadow-2xl">
        {/* Modal Header */}
        <div className="flex items-center justify-between border-b border-slate-100 px-6 py-4">
          <div className="flex items-center gap-3">
            <div className="flex h-9 w-9 items-center justify-center rounded-2xl bg-sky-50 text-sky-600">
              <Server className="h-4.5 w-4.5" />
            </div>
            <div>
              <h2 className="text-base font-semibold text-slate-900">
                通道配置、内置组件与本机设置
              </h2>
              <p className="text-xs text-slate-500">
                支持默认自建中转、樱花 FRP、向日葵 / 端口转发手动通道及通用 frpc.toml
              </p>
            </div>
          </div>
          <button
            onClick={onClose}
            className="rounded-xl p-2 text-slate-400 transition hover:bg-slate-100 hover:text-slate-700"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Navigation Tabs */}
        <div className="flex gap-2 border-b border-slate-100 bg-slate-50/70 px-6 py-2.5 text-xs">
          {(
            [
              ["channels", "通道配置（自建 / 手动 / 樱花FRP）", Radio],
              ["components", "内置组件（开箱即用）", PackageCheck],
              ["paths", "目录与游戏路径", FolderCog],
            ] as const
          ).map(([id, label, Icon]) => (
            <button
              key={id}
              onClick={() => setTab(id)}
              className={`inline-flex items-center gap-1.5 rounded-xl px-3.5 py-2 font-medium transition ${
                tab === id
                  ? "bg-white text-sky-700 shadow-sm border border-slate-200/80"
                  : "text-slate-600 hover:bg-white/60 hover:text-slate-900"
              }`}
            >
              <Icon className="h-3.5 w-3.5" />
              {label}
            </button>
          ))}
        </div>

        {/* Body */}
        <div className="flex-1 space-y-5 overflow-y-auto bg-[#F8FAFC] px-6 py-5 text-sm">
          {tab === "channels" && (
            <>
              {/* 1. Self-Hosted Relay Server (default relay.example.com) */}
              <section className="space-y-3.5 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-sm">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <h3 className="text-sm font-semibold text-slate-900">
                      1. 自建中转服务器（默认 relay.example.com · SUDP 零新端口）
                    </h3>
                    <p className="mt-0.5 text-xs text-slate-500">
                      保留官方默认自建中继，也可随时替换为你自己的 frps 节点（auth.token 仅存本机 %APPDATA%）。
                    </p>
                  </div>
                  <button
                    onClick={() => handleProbeChannel("frp-default")}
                    disabled={probingId === "frp-default"}
                    className="inline-flex items-center gap-1.5 rounded-xl border border-sky-200 bg-sky-50 px-3 py-1.5 text-xs font-medium text-sky-700 transition hover:bg-sky-100 disabled:opacity-50"
                  >
                    <Activity className="h-3.5 w-3.5" />
                    {probingId === "frp-default" ? "测速中..." : "健康检查 / 测速"}
                  </button>
                </div>

                {probeMap["frp-default"] && (
                  <ProbeBanner metric={probeMap["frp-default"]} />
                )}

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-4">
                  <label className="sm:col-span-2 block">
                    <span className="text-xs font-medium text-slate-600">服务器地址</span>
                    <input
                      value={draft.relay_node.server_addr}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          relay_node: { ...draft.relay_node, server_addr: e.target.value },
                        })
                      }
                      className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                    />
                  </label>
                  <label className="block">
                    <span className="text-xs font-medium text-slate-600">控制端口</span>
                    <input
                      type="number"
                      value={draft.relay_node.server_port}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          relay_node: {
                            ...draft.relay_node,
                            server_port: Number(e.target.value) || 443,
                          },
                        })
                      }
                      className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                    />
                  </label>
                  <label className="block">
                    <span className="text-xs font-medium text-slate-600">底层传输</span>
                    <select
                      value={draft.relay_node.transport}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          relay_node: {
                            ...draft.relay_node,
                            transport: e.target.value as "tcp" | "quic" | "kcp",
                          },
                        })
                      }
                      className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                    >
                      <option value="tcp">TCP（默认兼容 443）</option>
                      <option value="quic">QUIC</option>
                      <option value="kcp">KCP</option>
                    </select>
                  </label>
                </div>

                <label className="block">
                  <span className="text-xs font-medium text-slate-600">
                    auth.token（仅保存在本机 %APPDATA%，绝不上传或入库）
                  </span>
                  <input
                    type="password"
                    placeholder="填入自建 frps auth.token"
                    value={draft.relay_node.auth_token}
                    onChange={(e) =>
                      setDraft({
                        ...draft,
                        relay_node: { ...draft.relay_node, auth_token: e.target.value },
                      })
                    }
                    className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                  />
                </label>
              </section>

              {/* 2. Manual Channels (SakuraFrp client / Sunlogin / Router Port Forwarding) */}
              <section className="space-y-4 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-sm">
                <div>
                  <h3 className="text-sm font-semibold text-slate-900">
                    2. 手动通道（樱花 FRP 隧道 / 向日葵 / 路由端口转发）
                  </h3>
                  <p className="mt-0.5 text-xs text-slate-500">
                    填入任意端口转发工具提供的外网入口，直接用于一键联机并自动写入房间码，朋友复制即连。
                  </p>
                </div>

                {/* One-line quick SakuraFrp external endpoint registration */}
                <div className="rounded-2xl border border-pink-200/80 bg-pink-50/50 p-3.5 space-y-2">
                  <div className="flex items-center gap-1.5 text-xs font-semibold text-pink-800">
                    <Sparkles className="h-3.5 w-3.5 text-pink-600" />
                    <span>樱花 FRP 客户端隧道外网地址 · 一键快速登记</span>
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    <input
                      value={quickEndpoint}
                      onChange={(e) => setQuickEndpoint(e.target.value)}
                      placeholder="粘贴隧道外网地址，例如 cn-hk-bgp.natfrp.cloud:24567"
                      className="flex-1 min-w-[230px] rounded-xl border border-pink-200 bg-white px-3 py-1.5 font-mono text-xs text-slate-800 placeholder:text-slate-400 focus:border-pink-400 focus:outline-none"
                    />
                    <select
                      value={quickProto}
                      onChange={(e) => setQuickProto(e.target.value as "udp" | "tcp" | "both")}
                      className="rounded-xl border border-pink-200 bg-white px-2.5 py-1.5 text-xs text-slate-700 focus:outline-none"
                    >
                      <option value="udp">UDP</option>
                      <option value="tcp">TCP</option>
                      <option value="both">TCP+UDP</option>
                    </select>
                    <input
                      value={quickLocalPort}
                      onChange={(e) => setQuickLocalPort(e.target.value)}
                      placeholder="本地端口"
                      className="w-24 rounded-xl border border-pink-200 bg-white px-2.5 py-1.5 font-mono text-xs text-slate-700 focus:outline-none"
                    />
                    <button
                      onClick={handleQuickRegisterSakura}
                      className="inline-flex items-center gap-1 rounded-xl bg-pink-600 px-3.5 py-1.5 text-xs font-semibold text-white shadow-sm transition hover:bg-pink-500"
                    >
                      <Plus className="h-3.5 w-3.5" />
                      快速登记
                    </button>
                  </div>
                </div>

                {/* Detailed manual channel form */}
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-6">
                  <label className="sm:col-span-2 block">
                    <span className="text-xs font-medium text-slate-600">通道名称</span>
                    <input
                      value={mName}
                      onChange={(e) => setMName(e.target.value)}
                      placeholder="例如 向日葵广东节点 / 樱花香港"
                      className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                    />
                  </label>
                  <label className="block">
                    <span className="text-xs font-medium text-slate-600">工具来源</span>
                    <select
                      value={mProvider}
                      onChange={(e) =>
                        setMProvider(
                          e.target.value as "sakura_frp" | "sunlogin" | "port_forward" | "custom"
                        )
                      }
                      className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-2.5 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                    >
                      <option value="sakura_frp">樱花 FRP</option>
                      <option value="sunlogin">向日葵</option>
                      <option value="port_forward">路由端口转发</option>
                      <option value="custom">其他工具</option>
                    </select>
                  </label>
                  <label className="block">
                    <span className="text-xs font-medium text-slate-600">协议</span>
                    <select
                      value={mProtocol}
                      onChange={(e) => setMProtocol(e.target.value as "udp" | "tcp" | "both")}
                      className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-2.5 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                    >
                      <option value="udp">UDP</option>
                      <option value="tcp">TCP</option>
                      <option value="both">TCP + UDP</option>
                    </select>
                  </label>
                  <label className="block">
                    <span className="text-xs font-medium text-slate-600">外部端口</span>
                    <input
                      type="number"
                      value={mRemotePort}
                      onChange={(e) => setMRemotePort(e.target.value)}
                      className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-2.5 py-1.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                    />
                  </label>
                  <label className="block">
                    <span className="text-xs font-medium text-slate-600">本地端口</span>
                    <input
                      type="number"
                      value={mLocalPort}
                      onChange={(e) => setMLocalPort(e.target.value)}
                      className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-2.5 py-1.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                    />
                  </label>
                </div>

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-6">
                  <label className="sm:col-span-2 block">
                    <span className="text-xs font-medium text-slate-600">外部地址 (Host / IP)</span>
                    <input
                      value={mHost}
                      onChange={(e) => setMHost(e.target.value)}
                      placeholder="例如 cn-gd.natfrp.cloud 或 1.2.3.4"
                      className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                    />
                  </label>
                  <label className="sm:col-span-2 block">
                    <span className="text-xs font-medium text-slate-600">Token / 校验码（可选）</span>
                    <input
                      type="password"
                      value={mToken}
                      onChange={(e) => setMToken(e.target.value)}
                      placeholder="留空可不填"
                      className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                    />
                  </label>
                  <label className="sm:col-span-2 block">
                    <span className="text-xs font-medium text-slate-600">备注（可选）</span>
                    <div className="mt-1 flex gap-2">
                      <input
                        value={mNote}
                        onChange={(e) => setMNote(e.target.value)}
                        placeholder="如：晚上 8 点后延迟 25ms"
                        className="flex-1 rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                      <button
                        onClick={handleAddManualChannel}
                        className="inline-flex shrink-0 items-center gap-1 rounded-xl bg-teal-600 px-3 py-1.5 text-xs font-semibold text-white shadow-sm transition hover:bg-teal-500"
                      >
                        <Plus className="h-3.5 w-3.5" />
                        添加
                      </button>
                    </div>
                  </label>
                </div>

                {/* Saved Manual Channels List */}
                {draft.manual_channels.length > 0 && (
                  <div className="space-y-2 pt-1">
                    {draft.manual_channels.map((mc) => {
                      const cid = `manual-${mc.id}`;
                      const tag = PROVIDER_LABELS[mc.provider_tag] ?? PROVIDER_LABELS.custom;
                      const m = probeMap[cid];
                      return (
                        <div
                          key={mc.id}
                          className="flex flex-wrap items-center justify-between gap-2 rounded-2xl border border-slate-200/80 bg-slate-50/70 px-3.5 py-2.5 text-xs"
                        >
                          <div className="min-w-0 space-y-0.5">
                            <div className="flex flex-wrap items-center gap-2">
                              <span className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold ${tag.cls}`}>
                                {tag.label}
                              </span>
                              <span className="font-semibold text-slate-800">{mc.name}</span>
                              <span className="rounded-lg bg-white px-2 py-0.5 font-mono text-[11px] text-slate-600 border border-slate-200">
                                {mc.protocol.toUpperCase()} · {mc.remote_host}:{mc.remote_port} → 本地:{mc.local_port}
                              </span>
                            </div>
                            {mc.note && <div className="text-[11px] text-slate-500">{mc.note}</div>}
                            {m && (
                              <div className={`text-[11px] font-medium ${m.reachable ? "text-emerald-700" : "text-rose-600"}`}>
                                探针：{m.detail}
                              </div>
                            )}
                          </div>
                          <div className="flex items-center gap-1.5">
                            <button
                              onClick={() => handleProbeChannel(cid)}
                              disabled={probingId === cid}
                              className="rounded-xl border border-slate-200 bg-white px-2.5 py-1 text-[11px] font-medium text-slate-700 hover:border-sky-300 hover:text-sky-700 disabled:opacity-50"
                            >
                              {probingId === cid ? "测速中..." : "测速"}
                            </button>
                            {onSelectChannel && (
                              <button
                                onClick={async () => {
                                  await onSave(buildPayload(draft), false);
                                  onSelectChannel(cid);
                                }}
                                className="rounded-xl border border-teal-200 bg-teal-50 px-2.5 py-1 text-[11px] font-medium text-teal-700 hover:bg-teal-100"
                              >
                                设为当前
                              </button>
                            )}
                            <button
                              onClick={() => handleDeleteManual(mc.id)}
                              className="rounded-xl p-1.5 text-slate-400 hover:bg-rose-50 hover:text-rose-600"
                              title="删除此通道"
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </section>

              {/* 3. SakuraFrp / Generic frpc Managed Profiles */}
              <section className="space-y-4 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-sm">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <h3 className="text-sm font-semibold text-slate-900">
                      3. 樱花 FRP / 通用 frpc（内置 frpc 0.69.1 自动托管启动）
                    </h3>
                    <p className="mt-0.5 text-xs text-slate-500">
                      填参数即可启动 frpc（支持 UDP/TCP/SUDP/STCP 与 Visitor 访客端），或直接导入已有 frpc.toml 文件。
                    </p>
                  </div>
                  <div className="inline-flex rounded-xl border border-slate-200 bg-slate-100/80 p-0.5 text-xs">
                    <button
                      onClick={() => setFMode("form")}
                      className={`rounded-lg px-3 py-1 font-medium transition ${
                        fMode === "form"
                          ? "bg-white text-slate-900 shadow-sm"
                          : "text-slate-600 hover:text-slate-900"
                      }`}
                    >
                      表单配置
                    </button>
                    <button
                      onClick={() => setFMode("raw_toml")}
                      className={`rounded-lg px-3 py-1 font-medium transition ${
                        fMode === "raw_toml"
                          ? "bg-white text-slate-900 shadow-sm"
                          : "text-slate-600 hover:text-slate-900"
                      }`}
                    >
                      导入 frpc.toml
                    </button>
                  </div>
                </div>

                {fMode === "form" ? (
                  <div className="space-y-3">
                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-4">
                      <label className="block">
                        <span className="text-xs font-medium text-slate-600">预设类型</span>
                        <select
                          value={fPreset}
                          onChange={(e) =>
                            setFPreset(
                              e.target.value as "sakura_frp" | "self_hosted" | "generic_frpc"
                            )
                          }
                          className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-2.5 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                        >
                          <option value="sakura_frp">樱花 FRP</option>
                          <option value="self_hosted">自建 frps</option>
                          <option value="generic_frpc">通用 frpc</option>
                        </select>
                      </label>
                      <label className="block">
                        <span className="text-xs font-medium text-slate-600">配置名称</span>
                        <input
                          value={fName}
                          onChange={(e) => setFName(e.target.value)}
                          placeholder="如：我的广州 frps"
                          className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                        />
                      </label>
                      <label className="block">
                        <span className="text-xs font-medium text-slate-600">serverAddr</span>
                        <input
                          value={fServerAddr}
                          onChange={(e) => setFServerAddr(e.target.value)}
                          placeholder="如 frp.example.com"
                          className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                        />
                      </label>
                      <label className="block">
                        <span className="text-xs font-medium text-slate-600">serverPort</span>
                        <input
                          type="number"
                          value={fServerPort}
                          onChange={(e) => setFServerPort(e.target.value)}
                          className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                        />
                      </label>
                    </div>

                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-4">
                      <label className="block">
                        <span className="text-xs font-medium text-slate-600">auth.token</span>
                        <input
                          type="password"
                          value={fAuthToken}
                          onChange={(e) => setFAuthToken(e.target.value)}
                          placeholder="节点访问令牌"
                          className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                        />
                      </label>
                      <label className="block">
                        <span className="text-xs font-medium text-slate-600">隧道类型</span>
                        <select
                          value={fProxyType}
                          onChange={(e) =>
                            setFProxyType(
                              e.target.value as
                                | "udp"
                                | "tcp"
                                | "sudp"
                                | "stcp"
                                | "visitor_sudp"
                                | "visitor_stcp"
                            )
                          }
                          className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-2.5 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                        >
                          <option value="udp">UDP 隧道</option>
                          <option value="tcp">TCP 隧道</option>
                          <option value="sudp">SUDP 安全 UDP（房主）</option>
                          <option value="stcp">STCP 安全 TCP（房主）</option>
                          <option value="visitor_sudp">Visitor SUDP（访客）</option>
                          <option value="visitor_stcp">Visitor STCP（访客）</option>
                        </select>
                      </label>
                      <label className="block">
                        <span className="text-xs font-medium text-slate-600">隧道名 (name)</span>
                        <input
                          value={fProxyName}
                          onChange={(e) => setFProxyName(e.target.value)}
                          className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                        />
                      </label>
                      <label className="block">
                        <span className="text-xs font-medium text-slate-600">底层传输</span>
                        <select
                          value={fTransport}
                          onChange={(e) => setFTransport(e.target.value as "tcp" | "quic" | "kcp")}
                          className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-2.5 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                        >
                          <option value="tcp">TCP</option>
                          <option value="quic">QUIC</option>
                          <option value="kcp">KCP</option>
                        </select>
                      </label>
                    </div>

                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-4">
                      {!isVisitorType ? (
                        <>
                          <label className="block">
                            <span className="text-xs font-medium text-slate-600">localPort</span>
                            <input
                              type="number"
                              value={fLocalPort}
                              onChange={(e) => setFLocalPort(e.target.value)}
                              className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                            />
                          </label>
                          <label className="block">
                            <span className="text-xs font-medium text-slate-600">
                              remotePort（UDP/TCP 必填）
                            </span>
                            <input
                              type="number"
                              value={fRemotePort}
                              onChange={(e) => setFRemotePort(e.target.value)}
                              className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                            />
                          </label>
                        </>
                      ) : (
                        <>
                          <label className="block">
                            <span className="text-xs font-medium text-slate-600">
                              serverName（目标隧道名）
                            </span>
                            <input
                              value={fServerName}
                              onChange={(e) => setFServerName(e.target.value)}
                              placeholder="与房主 proxy name 一致"
                              className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                            />
                          </label>
                          <label className="block">
                            <span className="text-xs font-medium text-slate-600">
                              bindPort（本地监听端口）
                            </span>
                            <input
                              type="number"
                              value={fBindPort}
                              onChange={(e) => setFBindPort(e.target.value)}
                              className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                            />
                          </label>
                        </>
                      )}

                      {isSecretType && (
                        <label className="block">
                          <span className="text-xs font-medium text-slate-600">secretKey</span>
                          <input
                            type="password"
                            value={fSecretKey}
                            onChange={(e) => setFSecretKey(e.target.value)}
                            placeholder="SUDP/STCP 访问密钥"
                            className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                          />
                        </label>
                      )}

                      <div className="flex items-end">
                        <button
                          onClick={handleAddCustomFrpc}
                          className="inline-flex w-full items-center justify-center gap-1.5 rounded-xl bg-indigo-600 px-3.5 py-2 text-xs font-semibold text-white shadow-sm transition hover:bg-indigo-500"
                        >
                          <Plus className="h-3.5 w-3.5" />
                          添加 frpc 通道
                        </button>
                      </div>
                    </div>
                  </div>
                ) : (
                  <div className="space-y-3">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <input
                        value={fName}
                        onChange={(e) => setFName(e.target.value)}
                        placeholder="配置名称（可选，如：樱花香港 visitor）"
                        className="flex-1 min-w-[200px] rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-1.5 text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                      />
                      <div className="flex items-center gap-2">
                        <label className="inline-flex cursor-pointer items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 shadow-sm hover:border-sky-300 hover:text-sky-700">
                          <Upload className="h-3.5 w-3.5" />
                          选择 .toml 文件
                          <input
                            type="file"
                            accept=".toml,.txt,.ini"
                            onChange={handleImportTomlFile}
                            className="hidden"
                          />
                        </label>
                        <button
                          onClick={handleParseToml}
                          className="inline-flex items-center gap-1.5 rounded-xl border border-indigo-200 bg-indigo-50 px-3 py-1.5 text-xs font-medium text-indigo-700 hover:bg-indigo-100"
                        >
                          <FileCode2 className="h-3.5 w-3.5" />
                          解析校验
                        </button>
                      </div>
                    </div>

                    <textarea
                      rows={5}
                      value={fRawToml}
                      onChange={(e) => setFRawToml(e.target.value)}
                      placeholder={`粘贴完整 frpc.toml 或 visitor 配置，例如：\nserverAddr = "frp.example.com"\nserverPort = 7000\nauth.token = "your-token"\n\n[[proxies]]\nname = "valheim"\ntype = "udp"\nlocalPort = 2456\nremotePort = 24560`}
                      className="w-full rounded-2xl border border-slate-200 bg-slate-50/70 p-3 font-mono text-xs text-slate-800 focus:border-indigo-400 focus:bg-white focus:outline-none"
                    />

                    {tomlPreview && (
                      <div
                        className={`rounded-xl border px-3 py-2 text-xs ${
                          tomlPreview.valid
                            ? "border-emerald-200 bg-emerald-50 text-emerald-800"
                            : "border-rose-200 bg-rose-50 text-rose-700"
                        }`}
                      >
                        {tomlPreview.summary}
                      </div>
                    )}

                    <div className="flex justify-end">
                      <button
                        onClick={handleAddCustomFrpc}
                        className="inline-flex items-center gap-1.5 rounded-xl bg-indigo-600 px-4 py-2 text-xs font-semibold text-white shadow-sm hover:bg-indigo-500"
                      >
                        <Plus className="h-3.5 w-3.5" />
                        保存此 frpc.toml 通道
                      </button>
                    </div>
                  </div>
                )}

                {/* Saved Custom frpc Profiles List */}
                {draft.custom_frpc_profiles.length > 0 && (
                  <div className="space-y-2 pt-1">
                    {draft.custom_frpc_profiles.map((fp) => {
                      const cid = `cfrp-${fp.id}`;
                      const m = probeMap[cid];
                      return (
                        <div
                          key={fp.id}
                          className="flex flex-wrap items-center justify-between gap-2 rounded-2xl border border-slate-200/80 bg-slate-50/70 px-3.5 py-2.5 text-xs"
                        >
                          <div className="min-w-0 space-y-0.5">
                            <div className="flex flex-wrap items-center gap-2">
                              <span className="rounded-full border border-indigo-200 bg-indigo-50 px-2 py-0.5 text-[10px] font-semibold text-indigo-700">
                                {fp.mode === "raw_toml" ? "TOML 导入" : fp.proxy_type.toUpperCase()}
                              </span>
                              <span className="font-semibold text-slate-800">{fp.name}</span>
                              {fp.server_addr && (
                                <span className="rounded-lg bg-white px-2 py-0.5 font-mono text-[11px] text-slate-600 border border-slate-200">
                                  {fp.server_addr}:{fp.server_port}
                                  {fp.remote_port ? ` · 远端:${fp.remote_port}` : ""}
                                </span>
                              )}
                            </div>
                            {m && (
                              <div className={`text-[11px] font-medium ${m.reachable ? "text-emerald-700" : "text-rose-600"}`}>
                                探针：{m.detail}
                              </div>
                            )}
                          </div>
                          <div className="flex items-center gap-1.5">
                            <button
                              onClick={() => handleProbeChannel(cid)}
                              disabled={probingId === cid}
                              className="rounded-xl border border-slate-200 bg-white px-2.5 py-1 text-[11px] font-medium text-slate-700 hover:border-sky-300 hover:text-sky-700 disabled:opacity-50"
                            >
                              {probingId === cid ? "测速中..." : "测速"}
                            </button>
                            {onSelectChannel && (
                              <button
                                onClick={async () => {
                                  await onSave(buildPayload(draft), false);
                                  onSelectChannel(cid);
                                }}
                                className="rounded-xl border border-indigo-200 bg-indigo-50 px-2.5 py-1 text-[11px] font-medium text-indigo-700 hover:bg-indigo-100"
                              >
                                设为当前
                              </button>
                            )}
                            <button
                              onClick={() => handleDeleteCustomFrpc(fp.id)}
                              className="rounded-xl p-1.5 text-slate-400 hover:bg-rose-50 hover:text-rose-600"
                              title="删除此 frpc 配置"
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </section>
            </>
          )}

          {tab === "components" && (
            <section className="space-y-4 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-sm">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div>
                  <h3 className="text-sm font-semibold text-slate-900">
                    内置运行组件（一个安装包开箱即用 · 离线下载/更新兜底）
                  </h3>
                  <p className="mt-0.5 text-xs text-slate-500">
                    安装包已内置官方 SHA-256 校验过的 frpc 0.69.1、EasyTier v2.6.4 与 wintun.dll（严禁包含 WinDivert），无需首次启动去 GitHub 下载。
                  </p>
                </div>
                <span className="inline-flex items-center gap-1.5 rounded-full border border-emerald-200 bg-emerald-50 px-3 py-1 text-[11px] font-semibold text-emerald-700">
                  <ShieldCheck className="h-3.5 w-3.5" />
                  仅官方二进制 · SHA-256 校验
                </span>
              </div>

              {env && (
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 text-xs">
                  <StatusItem
                    ok={env.frpc.installed && env.frpc.version_matches}
                    label={`frpc 侧车 (${env.frpc.version ?? "未检测到"})`}
                    badge={env.frpc.source_label}
                    detail={
                      env.frpc.binary_path ?? `兜底目录：${env.frpc.managed_target_path}`
                    }
                  />
                  <StatusItem
                    ok={env.easytier.installed && env.easytier.wintun_present}
                    label={`EasyTier (${env.easytier.version ?? "未检测到"})`}
                    badge={env.easytier.source_label}
                    detail={
                      env.easytier.binary_path
                        ? `${env.easytier.binary_path} · wintun=${env.easytier.wintun_present ? "OK" : "缺"}`
                        : `兜底目录：${env.easytier.managed_target_dir}`
                    }
                  />
                  <StatusItem
                    ok={env.ipv6.has_public_ipv6}
                    label="公网 IPv6 检测"
                    detail={env.ipv6.preferred_address ?? "当前网络无公网 IPv6"}
                  />
                  <StatusItem
                    ok={env.dst_ds.steamcmd_found}
                    label="SteamCMD（专用服部署）"
                    detail={env.dst_ds.steamcmd_path ?? "需要一键部署专用服时自动准备"}
                  />
                </div>
              )}

              {env?.frpc.warning && (
                <div className="flex items-start gap-2 rounded-xl border border-amber-200 bg-amber-50 p-3 text-xs text-amber-800">
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-600" />
                  <span>{env.frpc.warning}</span>
                </div>
              )}

              {/* frpc fallback updater */}
              <div className="space-y-2.5 rounded-2xl border border-slate-200/80 bg-slate-50/70 p-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="text-xs font-semibold text-slate-800">
                      官方 frpc 0.69.1 (windows_amd64)
                    </div>
                    <div className="text-[11px] text-slate-500">
                      若内置文件被安全软件误删或需手动更新，可点击右侧通过镜像/官方源下载兜底。
                    </div>
                  </div>
                  <button
                    onClick={handlePrepareFrpc}
                    disabled={!inTauri}
                    className="inline-flex items-center gap-1.5 rounded-xl border border-sky-200 bg-white px-3 py-1.5 text-xs font-medium text-sky-700 shadow-sm hover:bg-sky-50 disabled:opacity-50"
                  >
                    <Download className="h-3.5 w-3.5" />
                    下载 / 更新兜底
                  </button>
                </div>
                <input
                  value={draft.frp_mirror_url}
                  placeholder="可选 frp 下载镜像前缀（留空自动依次尝试内置镜像与 GitHub 官方源）"
                  onChange={(e) => setDraft({ ...draft, frp_mirror_url: e.target.value })}
                  className="w-full rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-mono text-xs text-slate-700 focus:border-sky-400 focus:outline-none"
                />
                <TaskProgressCard
                  taskId={frpcTaskId}
                  onComplete={handleFrpcDone}
                  onDismiss={() => setFrpcTaskId(null)}
                />
              </div>

              {/* EasyTier fallback updater */}
              <div className="space-y-2.5 rounded-2xl border border-slate-200/80 bg-slate-50/70 p-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="text-xs font-semibold text-slate-800">
                      官方 EasyTier v2.6.4 + wintun.dll（跳过 WinDivert）
                    </div>
                    <div className="text-[11px] text-slate-500">
                      支持局域网广播中继与 Steam P2P 虚拟局域网通道。
                    </div>
                  </div>
                  <button
                    onClick={handlePrepareEasyTier}
                    disabled={!inTauri}
                    className="inline-flex items-center gap-1.5 rounded-xl border border-indigo-200 bg-white px-3 py-1.5 text-xs font-medium text-indigo-700 shadow-sm hover:bg-indigo-50 disabled:opacity-50"
                  >
                    <Download className="h-3.5 w-3.5" />
                    下载 / 更新兜底
                  </button>
                </div>
                <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                  <input
                    value={draft.easytier_mirror_url}
                    placeholder="EasyTier 下载镜像前缀（可选）"
                    onChange={(e) => setDraft({ ...draft, easytier_mirror_url: e.target.value })}
                    className="rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-mono text-xs text-slate-700 focus:border-sky-400 focus:outline-none"
                  />
                  <input
                    value={draft.easytier_relay_peer}
                    placeholder="自建 EasyTier 中继节点 URI（可选，如 udp://ip:11010）"
                    onChange={(e) => setDraft({ ...draft, easytier_relay_peer: e.target.value })}
                    className="rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-mono text-xs text-slate-700 focus:border-sky-400 focus:outline-none"
                  />
                </div>
                <TaskProgressCard
                  taskId={etTaskId}
                  onComplete={handleEtDone}
                  onDismiss={() => setEtTaskId(null)}
                />
              </div>
            </section>
          )}

          {tab === "paths" && (
            <section className="space-y-4 rounded-2xl border border-slate-200/80 bg-white p-5 shadow-sm">
              <div>
                <h3 className="text-sm font-semibold text-slate-900">本地工具与专用服目录</h3>
                <p className="mt-0.5 text-xs text-slate-500">
                  留空工具路径时自动优先使用安装包内置二进制，再回退本机 %APPDATA% 与 PATH。
                </p>
              </div>

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="block">
                  <span className="text-xs font-medium text-slate-600">frpc.exe 路径覆盖（可选）</span>
                  <input
                    value={draft.frpc_path}
                    placeholder="留空自动使用安装包内置 binaries\frpc.exe"
                    onChange={(e) => setDraft({ ...draft, frpc_path: e.target.value })}
                    className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                  />
                </label>
                <label className="block">
                  <span className="text-xs font-medium text-slate-600">
                    easytier-core.exe 路径覆盖（可选）
                  </span>
                  <input
                    value={draft.easytier_path}
                    placeholder="留空自动使用安装包内置 binaries\easytier"
                    onChange={(e) => setDraft({ ...draft, easytier_path: e.target.value })}
                    className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                  />
                </label>
              </div>

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="block">
                  <span className="text-xs font-medium text-slate-600">SteamCMD 路径（可选）</span>
                  <input
                    value={draft.steamcmd_path}
                    placeholder="留空自动检测或下载"
                    onChange={(e) => setDraft({ ...draft, steamcmd_path: e.target.value })}
                    className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                  />
                </label>
                <label className="block">
                  <span className="text-xs font-medium text-slate-600">SteamCMD 下载地址</span>
                  <input
                    value={draft.steamcmd_download_url}
                    onChange={(e) => setDraft({ ...draft, steamcmd_download_url: e.target.value })}
                    className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                  />
                </label>
              </div>

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="block">
                  <span className="text-xs font-medium text-slate-600">DST 专用服目录 (343050)</span>
                  <input
                    value={draft.dst_ds_dir}
                    onChange={(e) => setDraft({ ...draft, dst_ds_dir: e.target.value })}
                    className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                  />
                </label>
                <label className="block">
                  <span className="text-xs font-medium text-slate-600">CS2 专用服目录 (730)</span>
                  <input
                    value={draft.cs2_ds_dir}
                    onChange={(e) => setDraft({ ...draft, cs2_ds_dir: e.target.value })}
                    className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                  />
                </label>
              </div>

              <label className="block">
                <span className="text-xs font-medium text-slate-600">
                  CS2 复用脚本目录 (cs-lan-relay/server)
                </span>
                <input
                  value={draft.cs2_scripts_dir}
                  onChange={(e) => setDraft({ ...draft, cs2_scripts_dir: e.target.value })}
                  className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                />
              </label>

              <label className="block">
                <span className="text-xs font-medium text-slate-600">
                  附加 Steam 库路径（每行一个，注册表外兜底扫描）
                </span>
                <textarea
                  rows={2}
                  value={extraLibsText}
                  onChange={(e) => setExtraLibsText(e.target.value)}
                  className="mt-1 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-800 focus:border-sky-400 focus:bg-white focus:outline-none"
                />
              </label>
            </section>
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between border-t border-slate-100 bg-white px-6 py-3.5">
          <div className="text-xs text-slate-500">
            已配置 {draft.manual_channels.length} 条手动通道 · {draft.custom_frpc_profiles.length} 条自定义 frpc
          </div>
          <div className="flex items-center gap-2">
            <button
              onClick={onClose}
              className="rounded-xl border border-slate-200 bg-white px-4 py-2 text-xs font-medium text-slate-600 transition hover:bg-slate-50"
            >
              取消
            </button>
            <button
              onClick={handleSave}
              disabled={saving}
              className="inline-flex items-center gap-1.5 rounded-xl bg-sky-600 px-5 py-2 text-xs font-semibold text-white shadow-sm transition hover:bg-sky-500 disabled:opacity-50"
            >
              <Save className="h-3.5 w-3.5" />
              {saving ? "保存中..." : "保存配置"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

function ProbeBanner({ metric }: { metric: ChannelMetrics }) {
  return (
    <div
      className={`flex items-center justify-between gap-2 rounded-xl border px-3 py-2 text-xs ${
        metric.reachable
          ? "border-emerald-200 bg-emerald-50 text-emerald-800"
          : "border-rose-200 bg-rose-50 text-rose-700"
      }`}
    >
      <span>{metric.detail}</span>
      {metric.rtt_p50_ms > 0 && (
        <span className="shrink-0 font-mono font-semibold">
          P50 {metric.rtt_p50_ms.toFixed(1)} ms
        </span>
      )}
    </div>
  );
}

function StatusItem({
  ok,
  label,
  badge,
  detail,
}: {
  ok: boolean;
  label: string;
  badge?: string;
  detail: string;
}) {
  return (
    <div className="flex items-start gap-2.5 rounded-2xl border border-slate-200/80 bg-slate-50/70 p-3">
      {ok ? (
        <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-emerald-600" />
      ) : (
        <XCircle className="mt-0.5 h-4 w-4 shrink-0 text-amber-500" />
      )}
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="font-semibold text-slate-800">{label}</span>
          {badge && (
            <span
              className={`rounded-full border px-2 py-0.5 text-[10px] font-medium ${
                badge.includes("内置")
                  ? "border-emerald-200 bg-emerald-50 text-emerald-700"
                  : "border-slate-200 bg-white text-slate-600"
              }`}
            >
              {badge}
            </span>
          )}
        </div>
        <div className="mt-0.5 truncate text-[11px] text-slate-500" title={detail}>
          {detail}
        </div>
      </div>
    </div>
  );
}
