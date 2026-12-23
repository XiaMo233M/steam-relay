import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Download,
  Network,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  Zap,
} from "lucide-react";
import { api, isTauriRuntime } from "../api";
import type {
  AppSettings,
  CatalogGameEntry,
  EnvironmentCheck,
  HijackStatus,
  SdrRelaySnapshot,
  SessionStateView,
  TaskProgress,
} from "../types";
import { TaskProgressCard } from "./TaskProgressCard";

interface ChannelHijackPanelProps {
  game: CatalogGameEntry;
  settings: AppSettings | null;
  env: EnvironmentCheck | null;
  onSessionUpdate: (s: SessionStateView) => void;
  onHijackStatusChange: (h: HijackStatus) => void;
  onRefreshEnv: () => Promise<void>;
  onNotify: (msg: string, isError?: boolean) => void;
}

function formatBytes(bytes: number): string {
  if (bytes >= 1_048_576) return `${(bytes / 1_048_576).toFixed(2)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${bytes} B`;
}

export function ChannelHijackPanel({
  game,
  settings,
  env,
  onSessionUpdate,
  onHijackStatusChange,
  onRefreshEnv,
  onNotify,
}: ChannelHijackPanelProps) {
  const [roomName, setRoomName] = useState(
    `${game.rule?.meta.name_zh ?? game.name} 虚拟局域网联机房`
  );
  const [enableFirewallBlock, setEnableFirewallBlock] = useState(true);
  const [blockLegacyPorts, setBlockLegacyPorts] = useState(true);

  // Interactive pre-flight checklist
  const [chkCrossplayOff, setChkCrossplayOff] = useState(false);
  const [chkShareIp, setChkShareIp] = useState(false);

  const [hijackStatus, setHijackStatus] = useState<HijackStatus | null>(null);
  const [sdrSnap, setSdrSnap] = useState<SdrRelaySnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [fetchingSdr, setFetchingSdr] = useState(false);
  const [showRulesDetail, setShowRulesDetail] = useState(false);
  const [etTaskId, setEtTaskId] = useState<string | null>(null);

  const inTauri = isTauriRuntime();
  const isRor2 = game.appid === 632360;

  useEffect(() => {
    setRoomName(`${game.rule?.meta.name_zh ?? game.name} 虚拟局域网联机房`);
  }, [game.appid, game.name, game.rule?.meta.name_zh]);

  const detectedGameExe =
    game.install_info?.full_install_path && isRor2
      ? `${game.install_info.full_install_path}\\Risk of Rain 2.exe`
      : null;

  const refreshStatus = useCallback(async () => {
    if (!inTauri) return;
    setRefreshing(true);
    try {
      const st = await api.getHijackStatus();
      setHijackStatus(st);
      onHijackStatusChange(st);
      if (st.cached_sdr && !sdrSnap) {
        setSdrSnap(st.cached_sdr);
      }
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setRefreshing(false);
    }
  }, [inTauri, onHijackStatusChange, onNotify, sdrSnap]);

  useEffect(() => {
    refreshStatus();
  }, [refreshStatus]);

  useEffect(() => {
    if (!inTauri) return;
    if (!hijackStatus?.firewall_active && !hijackStatus?.vlan.adapter_found) return;
    const timer = setInterval(() => {
      refreshStatus();
    }, 4000);
    return () => clearInterval(timer);
  }, [inTauri, hijackStatus?.firewall_active, hijackStatus?.vlan.adapter_found, refreshStatus]);

  const handleFetchSdr = async () => {
    setFetchingSdr(true);
    try {
      const snap = await api.fetchSdrRelays(game.appid);
      setSdrSnap(snap);
      onNotify(
        `已拉取官方 SDR 清单：${snap.pop_count} 个节点 / ${snap.relay_ipv4s.length} 个中继 IP（已保护 ${snap.cm_ipv4_count} 个 Steam CM 信令 IP）`
      );
      await refreshStatus();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setFetchingSdr(false);
    }
  };

  const handleEnableHijack = async () => {
    setBusy(true);
    try {
      const res = await api.enableP2pHijack({
        appid: game.appid,
        room_name: roomName,
        role: "host",
        enable_firewall_block: enableFirewallBlock,
        block_legacy_ports: blockLegacyPorts,
        game_exe_path: detectedGameExe,
        easytier_network_name: null,
        easytier_network_secret: null,
      });
      onSessionUpdate(res.session);
      setHijackStatus(res.hijack);
      onHijackStatusChange(res.hijack);
      onNotify("P2P 通道劫持已启用：SDR 屏蔽盾 + EasyTier 虚拟网卡就位，已生成房间码！");
    } catch (e) {
      onNotify(String(e), true);
      await refreshStatus();
    } finally {
      setBusy(false);
    }
  };

  const handleRollback = async () => {
    setBusy(true);
    try {
      const res = await api.rollbackP2pHijack();
      onSessionUpdate(res.session);
      setHijackStatus(res.hijack);
      onHijackStatusChange(res.hijack);
      onNotify(res.session.status_message);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(false);
    }
  };

  const handlePrepareEasyTier = async () => {
    try {
      const tid = await api.startPrepareEasyTier(settings?.easytier_mirror_url ?? null);
      setEtTaskId(tid);
      onNotify("开始自动下载并校验 EasyTier v2.6.4（跳过 WinDivert）...");
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleEtTaskDone = useCallback(
    async (task: TaskProgress) => {
      if (task.stage === "completed") {
        onNotify(task.message);
        await onRefreshEnv();
        await refreshStatus();
      } else if (task.stage === "failed") {
        onNotify(task.message, true);
      }
    },
    [onNotify, onRefreshEnv, refreshStatus]
  );

  const verdictCls =
    hijackStatus?.verdict === "active_verified"
      ? "border-emerald-200 bg-emerald-50/70 text-emerald-900"
      : hijackStatus?.verdict === "degraded_rollback_suggested"
        ? "border-rose-200 bg-rose-50/70 text-rose-900"
        : hijackStatus?.verdict === "armed_waiting_traffic"
          ? "border-sky-200 bg-sky-50/70 text-sky-900"
          : "border-slate-200 bg-slate-50/80 text-slate-700";

  return (
    <div className="space-y-4 rounded-2xl border border-indigo-200/90 bg-white p-5 shadow-sm">
      {/* Header */}
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-1">
          <div className="flex items-center gap-2">
            <div className="flex h-7 w-7 items-center justify-center rounded-xl bg-indigo-100 text-indigo-600">
              <Zap className="h-4 w-4" />
            </div>
            <h3 className="text-sm font-semibold text-slate-900">
              Steam P2P 虚拟局域网劫持（绕过慢速 SDR 中继 · 可一键回滚）
            </h3>
          </div>
          <p className="text-xs leading-relaxed text-slate-600">
            {isRor2
              ? "《雨中冒险 2》关闭跨平台后走 Steamworks P2P。通过可一键回滚的 Windows 防火墙屏蔽 Valve SDR 中继 IP（保留 Steam 好友信令）+ 拉起内置 EasyTier 10.14.0.0/24 虚拟网卡，迫使 P2P 走自建低延迟通道。全程不改游戏文件、不注入进程、无反作弊风险。"
              : `《${game.rule?.meta.name_zh ?? game.name}》无反作弊且走 Steamworks P2P 好友直连。通过可一键回滚的 Windows 防火墙屏蔽 Valve SDR 中继 IP（保留 Steam 好友信令）+ 内置 EasyTier 虚拟局域网，引导 P2P 流量改走 10.14.0.x 私有网段。`}
          </p>
        </div>

        {(hijackStatus?.firewall_active || hijackStatus?.vlan.adapter_found) && (
          <button
            onClick={handleRollback}
            disabled={busy}
            className="inline-flex shrink-0 items-center gap-1.5 rounded-xl bg-rose-600 px-3.5 py-2 text-xs font-semibold text-white shadow-sm transition hover:bg-rose-500 disabled:opacity-50"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            一键回滚防火墙与虚拟网卡
          </button>
        )}
      </div>

      {/* Pre-flight Checklist */}
      <div className="space-y-2.5 rounded-2xl border border-amber-200/80 bg-amber-50/70 p-4 text-xs">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="font-semibold text-amber-900">
            启用前必做检查（房主与所有好友均需确认）
          </span>
          <span className="rounded-full bg-white px-2.5 py-0.5 text-[11px] font-medium border border-amber-200/80">
            管理员权限：
            {hijackStatus?.is_admin || env?.easytier.is_admin ? (
              <span className="text-emerald-700">已就绪</span>
            ) : (
              <span className="text-rose-600">未提升（右键以管理员运行）</span>
            )}
          </span>
        </div>

        {isRor2 && (
          <label className="flex cursor-pointer items-start gap-2 text-slate-800">
            <input
              type="checkbox"
              checked={chkCrossplayOff}
              onChange={(e) => setChkCrossplayOff(e.target.checked)}
              className="mt-0.5 rounded border-amber-300 text-indigo-600 focus:ring-indigo-500"
            />
            <span>
              <strong>全员关闭 RoR2 跨平台联机 (Crossplay = OFF) 并重启游戏</strong>
              <span className="text-slate-500">
                （开启 Crossplay 时走 Epic EOS 中继，屏蔽 Steam SDR 不会生效）
              </span>
            </span>
          </label>
        )}

        <label className="flex cursor-pointer items-start gap-2 text-slate-800">
          <input
            type="checkbox"
            checked={chkShareIp}
            onChange={(e) => setChkShareIp(e.target.checked)}
            className="mt-0.5 rounded border-amber-300 text-indigo-600 focus:ring-indigo-500"
          />
          <span>
            <strong>
              全员在 Steam → 设置 → 游戏中 → Steam 网络 →「共享 IP 地址」设为「仅好友」或「始终」
            </strong>
            <span className="text-slate-500">
              （设为「从不」会导致 Steam 禁用 ICE 直连候选，屏蔽 SDR 后无法建立直连）
            </span>
          </span>
        </label>

        <div className="flex flex-wrap items-center justify-between gap-2 pt-1 text-slate-700">
          <span className="inline-flex items-center gap-1.5">
            {env?.easytier.installed && env.easytier.wintun_present ? (
              <CheckCircle2 className="h-4 w-4 text-emerald-600" />
            ) : (
              <AlertTriangle className="h-4 w-4 text-amber-600" />
            )}
            <span>
              EasyTier 虚拟网卡引擎：
              {env?.easytier.installed
                ? `${env.easytier.version ?? "已就绪"} · ${env.easytier.source_label} (wintun=${env.easytier.wintun_present ? "OK" : "缺失"})`
                : "未检测到组件"}
            </span>
          </span>
          {(!env?.easytier.installed || !env.easytier.wintun_present) && (
            <button
              onClick={handlePrepareEasyTier}
              className="inline-flex items-center gap-1 rounded-xl bg-indigo-600 px-3 py-1 text-[11px] font-medium text-white shadow-sm hover:bg-indigo-500"
            >
              <Download className="h-3 w-3" />
              下载兜底 EasyTier v2.6.4
            </button>
          )}
        </div>
        <TaskProgressCard
          taskId={etTaskId}
          onComplete={handleEtTaskDone}
          onDismiss={() => setEtTaskId(null)}
        />
      </div>

      {/* SDR Relay Auto-Maintenance Bar */}
      <div className="space-y-2 rounded-2xl border border-slate-200/80 bg-slate-50/70 p-4 text-xs">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 font-medium text-slate-800">
            <ShieldCheck className="h-4 w-4 text-sky-600" />
            <span>Steam 官方 SDR 中继网段清单（自动排除 Steam CM 好友信令 IP）</span>
          </div>
          <button
            onClick={handleFetchSdr}
            disabled={fetchingSdr || !inTauri}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-[11px] font-medium text-slate-700 shadow-sm transition hover:border-sky-300 hover:text-sky-700 disabled:opacity-50"
          >
            <RefreshCw className={`h-3 w-3 ${fetchingSdr ? "animate-spin" : ""}`} />
            {fetchingSdr ? "拉取中..." : "刷新 SDR 清单"}
          </button>
        </div>
        {sdrSnap ? (
          <div className="flex flex-wrap gap-3 text-[11px] text-slate-600">
            <span>
              来源：
              <strong className="text-sky-700">
                {sdrSnap.source === "live_api" ? "实时 Steam API" : "本地缓存"}
              </strong>
            </span>
            <span>
              PoP 节点：<strong className="text-slate-900">{sdrSnap.pop_count}</strong>
            </span>
            <span>
              中继 IPv4：<strong className="text-slate-900">{sdrSnap.relay_ipv4s.length}</strong>
            </span>
            <span>
              已保护 CM 信令 IP：
              <strong className="text-emerald-700">
                {sdrSnap.cm_ipv4_count}（零重叠排除 {sdrSnap.cm_overlap_excluded}）
              </strong>
            </span>
          </div>
        ) : (
          <div className="text-[11px] text-slate-500">
            开启时自动从 Steam 官方接口拉取最新 SDR 节点清单并缓存至本机 %APPDATA%\steam-relay。
          </div>
        )}
      </div>

      {/* Mode Switches & Room Name */}
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <label className="block">
          <span className="text-xs font-medium text-slate-600">
            虚拟局域网房间备注（写入房间码发给好友）
          </span>
          <input
            value={roomName}
            onChange={(e) => setRoomName(e.target.value)}
            className="mt-1.5 w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3.5 py-2 text-xs text-slate-800 focus:border-indigo-400 focus:bg-white focus:outline-none"
          />
        </label>
        <div className="flex flex-col justify-center gap-2 pt-1 text-xs text-slate-700">
          <label className="inline-flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={enableFirewallBlock}
              onChange={(e) => setEnableFirewallBlock(e.target.checked)}
              className="rounded border-slate-300 text-indigo-600"
            />
            <span>强制直连：添加可回滚防火墙屏蔽 SDR 中继 UDP 27015-27200</span>
          </label>
          <label className="inline-flex cursor-pointer items-center gap-2 text-slate-600">
            <input
              type="checkbox"
              checked={blockLegacyPorts}
              disabled={!enableFirewallBlock}
              onChange={(e) => setBlockLegacyPorts(e.target.checked)}
              className="rounded border-slate-300 text-indigo-600 disabled:opacity-40"
            />
            <span>同步屏蔽经典 P2P 中继端口 (UDP 3478/4379/4380)</span>
          </label>
        </div>
      </div>

      {/* Primary Action Bar */}
      <div className="flex flex-wrap items-center gap-2.5">
        <button
          onClick={handleEnableHijack}
          disabled={busy || !inTauri}
          className="inline-flex items-center gap-2 rounded-xl bg-gradient-to-r from-indigo-600 to-sky-600 px-5 py-2.5 text-xs font-semibold text-white shadow-sm transition hover:from-indigo-500 hover:to-sky-500 disabled:opacity-50"
        >
          <Zap className="h-4 w-4" />
          {busy
            ? "正在配置防火墙与虚拟网卡..."
            : enableFirewallBlock
              ? "一键开启 P2P 通道劫持（屏蔽 SDR + EasyTier）"
              : "仅拉起 EasyTier 虚拟局域网（不屏蔽 SDR）"}
        </button>

        <button
          onClick={refreshStatus}
          disabled={refreshing || !inTauri}
          className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3.5 py-2.5 text-xs font-medium text-slate-700 shadow-sm transition hover:bg-slate-50 disabled:opacity-50"
        >
          <RefreshCw className={`h-3.5 w-3.5 ${refreshing ? "animate-spin" : ""}`} />
          刷新实时指标
        </button>

        <button
          onClick={handleRollback}
          disabled={busy || !inTauri}
          className="inline-flex items-center gap-1.5 rounded-xl border border-rose-200 bg-rose-50 px-3.5 py-2.5 text-xs font-medium text-rose-700 transition hover:bg-rose-100 disabled:opacity-50"
        >
          <RotateCcw className="h-3.5 w-3.5" />
          一键回滚至官方 SDR
        </button>
      </div>

      {/* Live Telemetry & Verdict */}
      <div className={`space-y-3 rounded-2xl border p-4 text-xs ${verdictCls}`}>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 font-semibold">
            <Activity className="h-4 w-4 shrink-0" />
            <span>劫持效果实时评价：{hijackStatus?.verdict_zh ?? "等待读取本机状态..."}</span>
          </div>
          {hijackStatus && hijackStatus.active_firewall_rule_count > 0 && (
            <button
              onClick={() => setShowRulesDetail((v) => !v)}
              className="text-[11px] font-medium underline opacity-80 hover:opacity-100"
            >
              {showRulesDetail
                ? "收起防火墙规则列表"
                : `查看 ${hijackStatus.active_firewall_rule_count} 条规则`}
            </button>
          )}
        </div>

        <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3 text-[11px]">
          <div className="rounded-xl border border-slate-200/80 bg-white/90 p-3 shadow-sm">
            <div className="text-slate-500">Windows 防火墙 SDR 屏蔽盾</div>
            <div className="mt-1 font-mono font-semibold text-slate-800">
              {hijackStatus?.firewall_active
                ? `已开启 (${hijackStatus.active_firewall_rule_count} 条规则)`
                : "未开启 (0 条规则)"}
            </div>
            {hijackStatus?.journal && (
              <div className="mt-0.5 text-slate-500">
                屏蔽 {hijackStatus.journal.blocked_ip_count} 个 SDR IP · 放行 10.14.0.0/24
              </div>
            )}
          </div>

          <div className="rounded-xl border border-slate-200/80 bg-white/90 p-3 shadow-sm">
            <div className="flex items-center gap-1 text-slate-500">
              <Network className="h-3 w-3" />
              EasyTier 虚拟网卡 (sr-easytier0)
            </div>
            <div className="mt-1 font-mono font-semibold text-slate-800">
              {hijackStatus?.vlan.adapter_found
                ? `${hijackStatus.vlan.virtual_ipv4 ?? "10.14.0.x"} (${hijackStatus.vlan.link_status})`
                : "未检测到 10.14.0.x 网卡"}
            </div>
            <div className="mt-0.5 text-slate-500">
              网卡名：{hijackStatus?.vlan.adapter_name ?? "—"}
            </div>
          </div>

          <div className="rounded-xl border border-slate-200/80 bg-white/90 p-3 shadow-sm">
            <div className="text-slate-500">虚拟局域网实时吞吐</div>
            <div className="mt-1 font-mono font-semibold text-slate-800">
              RX {formatBytes(hijackStatus?.vlan.rx_bytes ?? 0)} / TX{" "}
              {formatBytes(hijackStatus?.vlan.tx_bytes ?? 0)}
            </div>
            <div className="mt-0.5 text-slate-500">
              收包 {hijackStatus?.vlan.rx_packets ?? 0} / 发包 {hijackStatus?.vlan.tx_packets ?? 0}
            </div>
          </div>
        </div>

        {showRulesDetail && hijackStatus && hijackStatus.active_firewall_rules.length > 0 && (
          <div className="rounded-xl border border-slate-200 bg-white p-2.5 font-mono text-[11px] text-slate-700">
            {hijackStatus.active_firewall_rules.join(", ")}
          </div>
        )}

        <div className="flex items-start gap-2 rounded-xl border border-slate-200/70 bg-white/75 p-2.5 text-[11px] leading-relaxed text-slate-600">
          <ShieldAlert className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-600" />
          <div>
            <strong className="text-slate-800">失败回退与排查提示：</strong>
            {hijackStatus?.fallback_hint_zh ??
              "若好友进房超时或虚拟网卡收发字节持续为 0，请核对 Steam「共享 IP」已开启，或点击「一键回滚至官方 SDR」秒恢复默认联机。"}
          </div>
        </div>
      </div>
    </div>
  );
}
