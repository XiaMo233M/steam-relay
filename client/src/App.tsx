import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertCircle,
  Gamepad2,
  PackageCheck,
  RefreshCw,
  RotateCcw,
  Search,
  Settings,
  ShieldAlert,
  SlidersHorizontal,
  Wifi,
} from "lucide-react";
import { api, isTauriRuntime } from "./api";
import { ChannelDrawer } from "./components/ChannelDrawer";
import { GameWorkspace } from "./components/GameWorkspace";
import { SettingsModal, type SettingsTab } from "./components/SettingsModal";
import { buildBrowserPreviewCatalog, buildDefaultPreviewSettings } from "./previewCatalog";
import type {
  AppSettings,
  CatalogGameEntry,
  CatalogResponse,
  ChannelMetrics,
  EnvironmentCheck,
  HijackStatus,
  SessionStateView,
} from "./types";

export default function App() {
  const inTauri = isTauriRuntime();

  const [catalog, setCatalog] = useState<CatalogResponse | null>(() =>
    inTauri ? null : buildBrowserPreviewCatalog()
  );
  const [settings, setSettings] = useState<AppSettings | null>(() =>
    inTauri ? null : buildDefaultPreviewSettings()
  );
  const [env, setEnv] = useState<EnvironmentCheck | null>(null);
  const [metrics, setMetrics] = useState<ChannelMetrics[]>([]);
  const [session, setSession] = useState<SessionStateView | null>(null);
  const [hijackStatus, setHijackStatus] = useState<HijackStatus | null>(null);

  const [selectedAppId, setSelectedAppId] = useState<number | null>(892970);
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<"all" | "supported" | "installed">("all");
  const [showSettings, setShowSettings] = useState(false);
  const [settingsInitialTab, setSettingsInitialTab] = useState<SettingsTab>("channels");
  const [scanning, setScanning] = useState(false);
  const [probing, setProbing] = useState(false);
  const [toast, setToast] = useState<{ msg: string; isError: boolean } | null>(null);

  const notify = useCallback((msg: string, isError = false) => {
    setToast({ msg, isError });
    setTimeout(() => {
      setToast((prev) => (prev?.msg === msg ? null : prev));
    }, 4500);
  }, []);

  const refreshAll = useCallback(async () => {
    if (!inTauri) return;
    setScanning(true);
    try {
      const [cat, cfg, envRes, sess, hj] = await Promise.all([
        api.scanCatalog(),
        api.getSettings(),
        api.checkEnvironment(),
        api.getSessionState(),
        api.getHijackStatus(),
      ]);
      setCatalog(cat);
      setSettings(cfg);
      setEnv(envRes);
      setSession(sess);
      setHijackStatus(hj);
      if (cat.games.length > 0 && !cat.games.some((g) => g.appid === selectedAppId)) {
        setSelectedAppId(cat.games[0].appid);
      }
    } catch (e) {
      notify(String(e), true);
    } finally {
      setScanning(false);
    }
  }, [inTauri, notify, selectedAppId]);

  useEffect(() => {
    refreshAll();
  }, [refreshAll]);

  useEffect(() => {
    if (!inTauri || !session?.active) return;
    const timer = setInterval(async () => {
      try {
        const s = await api.getSessionState();
        setSession(s);
      } catch {
        // ignore transient poll errors
      }
    }, 2500);
    return () => clearInterval(timer);
  }, [inTauri, session?.active]);

  const openSettings = (tab: SettingsTab) => {
    setSettingsInitialTab(tab);
    setShowSettings(true);
  };

  const handleProbe = async () => {
    if (!inTauri) {
      notify("浏览器预览模式不执行真实探针，请在桌面客户端中测速", true);
      return;
    }
    setProbing(true);
    try {
      const res = await api.probeChannels();
      setMetrics(res);
      const sess = await api.getSessionState();
      setSession(sess);
      notify("全部通道健康检查与延迟探针已完成");
    } catch (e) {
      notify(String(e), true);
    } finally {
      setProbing(false);
    }
  };

  const handleSelectChannel = async (channelId: string) => {
    if (!inTauri) {
      setSession((prev) => ({
        active: prev?.active ?? false,
        in_match_locked: false,
        role: prev?.role ?? null,
        appid: prev?.appid ?? null,
        active_channel_id: channelId,
        endpoint: prev?.endpoint ?? null,
        room_ticket: prev?.room_ticket ?? null,
        join_uri: prev?.join_uri ?? null,
        console_command: prev?.console_command ?? null,
        ds_running: false,
        ds_logs: [],
        status_message: `已选择通道 ${channelId}（浏览器预览模式）`,
      }));
      notify(`已切换通道为 ${channelId}`);
      return;
    }
    try {
      const sess = await api.selectChannel(channelId, false);
      setSession(sess);
      notify(`已切换默认通道为 ${channelId}`);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleSaveSettings = async (next: AppSettings, _closeAfter?: boolean) => {
    if (!inTauri) {
      setSettings(next);
      notify("已更新浏览器预览配置（桌面端将持久化至 %APPDATA%）");
      return;
    }
    const path = await api.updateSettings(next);
    setSettings(next);
    notify(`配置已保存至 ${path}`);
    await refreshAll();
  };

  const handleGlobalRollbackHijack = async () => {
    try {
      const res = await api.rollbackP2pHijack();
      setSession(res.session);
      setHijackStatus(res.hijack);
      notify(res.session.status_message);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const filteredGames = useMemo<CatalogGameEntry[]>(() => {
    const list = catalog?.games ?? [];
    const q = search.trim().toLowerCase();
    return list.filter((g) => {
      if (filter === "supported" && g.support_tier === "official_only") return false;
      if (filter === "installed" && !g.installed) return false;
      if (q && !g.name.toLowerCase().includes(q) && !String(g.appid).includes(q)) return false;
      return true;
    });
  }, [catalog, search, filter]);

  const selectedGame = useMemo(() => {
    return (
      catalog?.games.find((g) => g.appid === selectedAppId) ??
      filteredGames[0] ??
      null
    );
  }, [catalog, selectedAppId, filteredGames]);

  const sidecarsReady = Boolean(env?.frpc.installed && env?.easytier.installed);

  return (
    <div className="flex h-screen flex-col overflow-hidden bg-[#F4F6FA] text-slate-900">
      {/* Top Bar */}
      <header className="flex items-center justify-between border-b border-slate-200/80 bg-white/95 px-6 py-3 shadow-[0_2px_12px_-6px_rgba(15,23,42,0.06)] backdrop-blur-md">
        <div className="flex items-center gap-3">
          <div className="flex h-9 w-9 items-center justify-center rounded-2xl bg-gradient-to-br from-sky-500 to-indigo-600 text-white shadow-sm">
            <Wifi className="h-4.5 w-4.5" />
          </div>
          <div>
            <div className="flex items-center gap-2">
              <span className="text-sm font-bold tracking-tight text-slate-900">steam-relay</span>
              <span className="rounded-full border border-sky-200 bg-sky-50 px-2 py-0.5 text-[10px] font-semibold text-sky-700">
                一键联机通道
              </span>
              {sidecarsReady && (
                <span className="hidden sm:inline-flex items-center gap-1 rounded-full border border-emerald-200 bg-emerald-50 px-2 py-0.5 text-[10px] font-semibold text-emerald-700">
                  <PackageCheck className="h-3 w-3" />
                  组件已内置就绪
                </span>
              )}
            </div>
            <div className="text-[11px] text-slate-500">
              绕过慢速 Steam P2P · 仅无反作弊安全直通 · 自建 / 樱花FRP / 手动通道自由切换
            </div>
          </div>
        </div>

        <div className="flex items-center gap-2">
          {hijackStatus?.firewall_active && (
            <button
              onClick={handleGlobalRollbackHijack}
              title="检测到 SDR 屏蔽盾生效中，点击一键清除并恢复官方联机"
              className="inline-flex items-center gap-1.5 rounded-xl border border-rose-200 bg-rose-50 px-3 py-1.5 text-xs font-semibold text-rose-700 transition hover:bg-rose-100"
            >
              <ShieldAlert className="h-3.5 w-3.5 text-rose-600" />
              <span>SDR 屏蔽中 ({hijackStatus.active_firewall_rule_count})</span>
              <RotateCcw className="h-3 w-3" />
              <span>一键回滚</span>
            </button>
          )}
          <button
            onClick={() => openSettings("channels")}
            disabled={!settings}
            className="inline-flex items-center gap-1.5 rounded-xl border border-sky-200 bg-sky-50 px-3.5 py-1.5 text-xs font-semibold text-sky-700 transition hover:bg-sky-100 disabled:opacity-50"
          >
            <SlidersHorizontal className="h-3.5 w-3.5" />
            通道配置
          </button>
          <button
            onClick={refreshAll}
            disabled={scanning || !inTauri}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 shadow-sm transition hover:bg-slate-50 disabled:opacity-50"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${scanning ? "animate-spin" : ""}`} />
            扫描 Steam 库
          </button>
          <button
            onClick={() => openSettings("components")}
            disabled={!settings}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 shadow-sm transition hover:bg-slate-50 disabled:opacity-50"
          >
            <Settings className="h-3.5 w-3.5" />
            设置
          </button>
        </div>
      </header>

      {/* Non-Tauri browser notice */}
      {!inTauri && (
        <div className="flex items-center gap-2 border-b border-amber-200 bg-amber-50/90 px-6 py-2 text-xs text-amber-800">
          <AlertCircle className="h-4 w-4 shrink-0 text-amber-600" />
          <span>
            当前为浏览器界面预览模式（展示 13 条真实内置规则，无虚构测速数据）。在 Windows 运行安装包或{" "}
            <code className="rounded bg-amber-100 px-1.5 py-0.5 font-mono">pnpm tauri dev</code>{" "}
            即可启用本机 Steam 库扫描、内置侧车与通道探针。
          </span>
        </div>
      )}

      {/* Toast Notification */}
      {toast && (
        <div
          className={`fixed right-6 top-16 z-50 max-w-md rounded-2xl border px-4 py-3 text-xs font-medium shadow-xl backdrop-blur-md ${
            toast.isError
              ? "border-rose-200 bg-rose-50/95 text-rose-800"
              : "border-emerald-200 bg-white/95 text-emerald-800"
          }`}
        >
          {toast.msg}
        </div>
      )}

      {/* Main Split View */}
      <div className="flex flex-1 overflow-hidden">
        {/* Left Sidebar: Game List */}
        <aside className="flex w-80 shrink-0 flex-col border-r border-slate-200/80 bg-white">
          <div className="space-y-3 border-b border-slate-100 p-4">
            <div className="relative">
              <Search className="pointer-events-none absolute left-3 top-2.5 h-3.5 w-3.5 text-slate-400" />
              <input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="搜索游戏名或 AppID..."
                className="w-full rounded-xl border border-slate-200 bg-slate-50/80 py-2 pl-9 pr-3 text-xs text-slate-800 placeholder:text-slate-400 focus:border-sky-400 focus:bg-white focus:outline-none"
              />
            </div>

            <div className="grid grid-cols-3 gap-1.5 rounded-xl bg-slate-100/80 p-1 text-[11px]">
              {(
                [
                  ["all", "全部游戏"],
                  ["supported", "一键联机"],
                  ["installed", "本机已装"],
                ] as const
              ).map(([key, label]) => (
                <button
                  key={key}
                  onClick={() => setFilter(key)}
                  className={`rounded-lg py-1.5 font-semibold transition ${
                    filter === key
                      ? "bg-white text-sky-700 shadow-sm"
                      : "text-slate-500 hover:text-slate-800"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>

            {catalog && (
              <div className="flex items-center justify-between text-[11px] text-slate-500">
                <span>内置 {catalog.rules_count} 条核实规则</span>
                <span>
                  {inTauri
                    ? `已扫 ${catalog.steam_scan.installed_games.length} 款本机游戏`
                    : "预览内置目录"}
                </span>
              </div>
            )}
          </div>

          <div className="flex-1 overflow-y-auto p-3 space-y-1.5">
            {filteredGames.length === 0 ? (
              <div className="px-3 py-12 text-center text-xs text-slate-400">
                没有匹配的游戏
              </div>
            ) : (
              filteredGames.map((g) => {
                const active = selectedGame?.appid === g.appid;
                const isHijack = g.multiplayer_mode === "steam_p2p_hijack_experimental";
                return (
                  <button
                    key={g.appid}
                    onClick={() => setSelectedAppId(g.appid)}
                    className={`w-full rounded-2xl border px-3.5 py-3 text-left transition ${
                      active
                        ? "border-sky-300 bg-sky-50/85 shadow-sm"
                        : "border-transparent bg-white hover:border-slate-200 hover:bg-slate-50/80"
                    }`}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className={`truncate text-xs font-semibold ${
                          active ? "text-sky-900" : "text-slate-800"
                        }`}
                      >
                        {g.name}
                      </span>
                      <span
                        className={`shrink-0 rounded-full border px-2 py-0.5 text-[10px] font-semibold ${
                          g.support_tier === "full"
                            ? "border-emerald-200 bg-emerald-50 text-emerald-700"
                            : isHijack
                              ? "border-indigo-200 bg-indigo-50 text-indigo-700"
                              : g.support_tier === "partial"
                                ? "border-amber-200 bg-amber-50 text-amber-700"
                                : "border-slate-200 bg-slate-100 text-slate-500"
                        }`}
                      >
                        {g.support_tier === "full"
                          ? "一键直通"
                          : isHijack
                            ? "P2P劫持"
                            : g.support_tier === "partial"
                              ? "部分支持"
                              : g.anti_cheat !== "none"
                                ? "反作弊/仅官方"
                                : "仅官方"}
                      </span>
                    </div>
                    <div className="mt-1.5 flex items-center justify-between text-[11px] text-slate-400">
                      <span className="font-mono">AppID {g.appid}</span>
                      <span>
                        {g.installed ? (
                          <span className="font-medium text-emerald-600">已安装</span>
                        ) : (
                          "未安装"
                        )}
                      </span>
                    </div>
                  </button>
                );
              })
            )}
          </div>
        </aside>

        {/* Main Workspace */}
        {selectedGame ? (
          <GameWorkspace
            game={selectedGame}
            settings={settings}
            env={env}
            metrics={metrics}
            session={session}
            onSessionUpdate={setSession}
            onHijackStatusChange={setHijackStatus}
            onSelectGame={(appid) => setSelectedAppId(appid)}
            onSelectChannel={handleSelectChannel}
            onOpenChannelSettings={() => openSettings("channels")}
            onRefreshEnv={refreshAll}
            onNotify={notify}
          />
        ) : (
          <div className="flex flex-1 flex-col items-center justify-center gap-3 text-slate-400">
            <Gamepad2 className="h-10 w-10 text-slate-300" />
            <div className="text-sm font-medium text-slate-500">
              从左侧选择一款 Steam 游戏开始一键联机
            </div>
          </div>
        )}
      </div>

      {/* Bottom Channel Status & Telemetry Drawer */}
      <ChannelDrawer
        metrics={metrics}
        session={session}
        selectedGame={selectedGame}
        probing={probing}
        onProbe={handleProbe}
        onSelectChannel={handleSelectChannel}
        onOpenChannelSettings={() => openSettings("channels")}
      />

      {showSettings && settings && (
        <SettingsModal
          settings={settings}
          env={env}
          initialTab={settingsInitialTab}
          onSave={handleSaveSettings}
          onSelectChannel={handleSelectChannel}
          onRefreshEnv={refreshAll}
          onNotify={notify}
          onClose={() => setShowSettings(false)}
        />
      )}
    </div>
  );
}
