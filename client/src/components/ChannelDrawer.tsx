import { useState } from "react";
import {
  Activity,
  AlertCircle,
  ChevronDown,
  ChevronUp,
  Lock,
  Radio,
  RefreshCw,
  SlidersHorizontal,
} from "lucide-react";
import type { CatalogGameEntry, ChannelMetrics, SessionStateView } from "../types";

interface ChannelDrawerProps {
  metrics: ChannelMetrics[];
  session: SessionStateView | null;
  selectedGame?: CatalogGameEntry | null;
  probing: boolean;
  onProbe: () => void;
  onSelectChannel: (channelId: string) => void;
  onOpenChannelSettings: () => void;
}

const PATH_BADGE: Record<ChannelMetrics["path_type"], { label: string; cls: string }> = {
  direct_ipv6: {
    label: "IPv6 直连",
    cls: "bg-emerald-50 text-emerald-700 border-emerald-200",
  },
  direct_p2p: {
    label: "虚拟网 P2P",
    cls: "bg-sky-50 text-sky-700 border-sky-200",
  },
  self_hosted_relay: {
    label: "自建 / frpc",
    cls: "bg-indigo-50 text-indigo-700 border-indigo-200",
  },
  manual_forward: {
    label: "手动通道",
    cls: "bg-teal-50 text-teal-700 border-teal-200",
  },
  official: {
    label: "官方回退",
    cls: "bg-slate-100 text-slate-600 border-slate-200",
  },
  unavailable: {
    label: "不可用",
    cls: "bg-rose-50 text-rose-600 border-rose-200",
  },
};

export function ChannelDrawer({
  metrics,
  session,
  selectedGame,
  probing,
  onProbe,
  onSelectChannel,
  onOpenChannelSettings,
}: ChannelDrawerProps) {
  const [expanded, setExpanded] = useState(false);

  const activeId = session?.active_channel_id ?? metrics[0]?.channel_id ?? "frp-default";
  const activeMetric = metrics.find((m) => m.channel_id === activeId);
  const isOfficialOnlyGame = Boolean(
    selectedGame &&
      (!selectedGame.rule ||
        selectedGame.support_tier === "official_only" ||
        selectedGame.multiplayer_mode === "steam_p2p_only" ||
        selectedGame.multiplayer_mode === "official_server_only")
  );
  const isHijackExperimentalGame = Boolean(
    selectedGame && selectedGame.multiplayer_mode === "steam_p2p_hijack_experimental"
  );

  return (
    <div className="border-t border-slate-200/90 bg-white/95 shadow-[0_-6px_24px_-12px_rgba(15,23,42,0.1)] backdrop-blur-md">
      {expanded && (
        <div className="border-b border-slate-200/80 bg-slate-50/70 px-6 py-4">
          <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2 text-xs text-slate-600">
              <Activity className="h-3.5 w-3.5 text-sky-600" />
              <span className="font-medium text-slate-700">
                多通道实时健康检查与延迟探针 · 综合分越低越优
              </span>
              {session?.in_match_locked && (
                <span className="inline-flex items-center gap-1 rounded-full border border-amber-200 bg-amber-50 px-2.5 py-0.5 text-[11px] font-medium text-amber-700">
                  <Lock className="h-3 w-3" />
                  对局中已锁定（禁止自动切线）
                </span>
              )}
            </div>
            <div className="flex items-center gap-2">
              <button
                onClick={onOpenChannelSettings}
                className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 shadow-sm transition hover:border-sky-300 hover:text-sky-700"
              >
                <SlidersHorizontal className="h-3.5 w-3.5" />
                管理自建 / 手动 / 樱花FRP通道
              </button>
              <button
                onClick={onProbe}
                disabled={probing}
                className="inline-flex items-center gap-1.5 rounded-xl bg-sky-600 px-3 py-1.5 text-xs font-medium text-white shadow-sm transition hover:bg-sky-500 disabled:opacity-50"
              >
                <RefreshCw className={`h-3.5 w-3.5 ${probing ? "animate-spin" : ""}`} />
                {probing ? "测速中..." : "重新测速"}
              </button>
            </div>
          </div>

          {isHijackExperimentalGame && selectedGame && (
            <div className="mb-3 flex items-center gap-2 rounded-xl border border-indigo-200 bg-indigo-50/80 px-3.5 py-2 text-xs text-indigo-800">
              <AlertCircle className="h-4 w-4 shrink-0 text-indigo-600" />
              <span>
                《{selectedGame.name}》采用「Steam P2P 虚拟局域网劫持 (实验)」模式：请直接在工作台开启「屏蔽 SDR + 拉起 EasyTier」或一键回滚。
              </span>
            </div>
          )}

          {isOfficialOnlyGame && selectedGame && (
            <div className="mb-3 flex items-center gap-2 rounded-xl border border-amber-200 bg-amber-50/80 px-3.5 py-2 text-xs text-amber-800">
              <AlertCircle className="h-4 w-4 shrink-0 text-amber-600" />
              <span>
                当前选中《{selectedGame.name}》为仅官方通道（含反作弊或纯云中继，严禁劫持）；下方通道测速与切换仅对无反作弊且支持自定义通道的游戏生效。
              </span>
            </div>
          )}

          {metrics.length === 0 ? (
            <div className="rounded-2xl border border-dashed border-slate-300 bg-white py-6 text-center text-xs text-slate-500">
              尚未执行通道测速，点击右上角「重新测速」运行真实探针（支持自建中转、手动通道、樱花 FRP、IPv6 与 EasyTier）。
            </div>
          ) : (
            <div className="overflow-x-auto rounded-2xl border border-slate-200/80 bg-white shadow-sm">
              <table className="w-full text-left text-xs">
                <thead>
                  <tr className="border-b border-slate-100 bg-slate-50/80 text-slate-500">
                    <th className="py-2.5 pl-4 pr-3 font-medium">通道名称</th>
                    <th className="py-2.5 px-2.5 font-medium">类型</th>
                    <th className="py-2.5 px-2.5 font-medium text-right">P50 延迟</th>
                    <th className="py-2.5 px-2.5 font-medium text-right">P95 延迟</th>
                    <th className="py-2.5 px-2.5 font-medium text-right">抖动</th>
                    <th className="py-2.5 px-2.5 font-medium text-right">丢包</th>
                    <th className="py-2.5 px-2.5 font-medium">状态说明</th>
                    <th className="py-2.5 pl-2.5 pr-4 font-medium text-right">操作</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-100">
                  {metrics.map((m) => {
                    const isCurrent = m.channel_id === activeId;
                    const badge = PATH_BADGE[m.path_type] ?? PATH_BADGE.unavailable;
                    return (
                      <tr
                        key={m.channel_id}
                        className={
                          isCurrent
                            ? "bg-sky-50/60"
                            : "transition hover:bg-slate-50/80"
                        }
                      >
                        <td className="py-2.5 pl-4 pr-3 font-medium text-slate-800 whitespace-nowrap">
                          <span className="inline-flex items-center gap-2">
                            <span
                              className={`h-2 w-2 rounded-full ${
                                m.reachable ? "bg-emerald-500" : "bg-rose-400"
                              }`}
                            />
                            {m.label}
                          </span>
                        </td>
                        <td className="py-2.5 px-2.5 whitespace-nowrap">
                          <span
                            className={`inline-block rounded-full border px-2 py-0.5 text-[11px] font-medium ${badge.cls}`}
                          >
                            {badge.label}
                          </span>
                        </td>
                        <td className="py-2.5 px-2.5 text-right font-mono text-slate-700">
                          {m.rtt_p50_ms > 0 ? `${m.rtt_p50_ms.toFixed(1)} ms` : "—"}
                        </td>
                        <td className="py-2.5 px-2.5 text-right font-mono text-slate-700">
                          {m.rtt_p95_ms > 0 ? `${m.rtt_p95_ms.toFixed(1)} ms` : "—"}
                        </td>
                        <td className="py-2.5 px-2.5 text-right font-mono text-slate-500">
                          {m.rtt_p50_ms > 0 ? `${m.jitter_ms.toFixed(1)} ms` : "—"}
                        </td>
                        <td
                          className={`py-2.5 px-2.5 text-right font-mono font-medium ${
                            !m.reachable || m.packet_loss_pct > 5
                              ? "text-rose-600"
                              : m.packet_loss_pct > 0
                                ? "text-amber-600"
                                : "text-emerald-600"
                          }`}
                        >
                          {m.reachable ? `${m.packet_loss_pct.toFixed(1)}%` : "100%"}
                        </td>
                        <td
                          className="py-2.5 px-2.5 text-slate-500 max-w-xs truncate"
                          title={m.detail}
                        >
                          {m.detail}
                        </td>
                        <td className="py-2.5 pl-2.5 pr-4 text-right whitespace-nowrap">
                          {isCurrent ? (
                            <span className="inline-flex items-center rounded-full bg-sky-100 px-2.5 py-0.5 text-[11px] font-semibold text-sky-700">
                              当前通道
                            </span>
                          ) : (
                            <button
                              onClick={() => onSelectChannel(m.channel_id)}
                              disabled={session?.in_match_locked}
                              title={
                                session?.in_match_locked
                                  ? "对局中已锁定，请先断开会话再切线"
                                  : "切换到此通道"
                              }
                              className="rounded-lg border border-slate-200 bg-white px-2.5 py-1 text-[11px] font-medium text-slate-700 shadow-sm transition hover:border-sky-300 hover:text-sky-700 disabled:cursor-not-allowed disabled:opacity-40"
                            >
                              切换
                            </button>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}

      {/* Compact status bar */}
      <div className="flex items-center justify-between px-6 py-2.5 text-xs">
        <div className="flex items-center gap-3 min-w-0">
          {isOfficialOnlyGame ? (
            <div className="flex items-center gap-1.5 font-medium text-amber-700 shrink-0">
              <AlertCircle className="h-3.5 w-3.5 text-amber-600" />
              <span>当前游戏仅官方通道（不可换自建通道）</span>
            </div>
          ) : isHijackExperimentalGame ? (
            <div className="flex items-center gap-1.5 font-medium text-indigo-700 shrink-0">
              <Radio
                className={`h-3.5 w-3.5 ${
                  session?.active ? "text-emerald-500" : "text-indigo-500"
                }`}
              />
              <span>模式：虚拟局域网劫持 (实验 · EasyTier + SDR 屏蔽盾)</span>
            </div>
          ) : (
            <div className="flex items-center gap-1.5 font-medium text-slate-700 shrink-0">
              <Radio
                className={`h-3.5 w-3.5 ${
                  session?.active ? "text-emerald-500" : "text-sky-500"
                }`}
              />
              <span className="text-slate-500">当前通道</span>
              <span className="rounded-full bg-sky-50 px-2.5 py-0.5 font-semibold text-sky-700 border border-sky-200/80">
                {activeMetric?.label ?? activeId}
              </span>
            </div>
          )}

          {activeMetric && activeMetric.rtt_p50_ms > 0 && (
            <span className="rounded-full border border-emerald-200 bg-emerald-50 px-2.5 py-0.5 font-mono text-[11px] font-medium text-emerald-700 shrink-0">
              P50 {activeMetric.rtt_p50_ms.toFixed(1)}ms · 丢包{" "}
              {activeMetric.packet_loss_pct.toFixed(0)}%
            </span>
          )}

          <span className="truncate text-slate-500" title={session?.status_message}>
            {session?.status_message ?? "就绪"}
          </span>
        </div>

        <div className="flex items-center gap-2 shrink-0 ml-4">
          <button
            onClick={onProbe}
            disabled={probing}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 font-medium text-slate-700 shadow-sm transition hover:border-sky-300 hover:text-sky-700 disabled:opacity-50"
          >
            <RefreshCw className={`h-3 w-3 ${probing ? "animate-spin" : ""}`} />
            测速
          </button>
          <button
            onClick={() => setExpanded((v) => !v)}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-slate-100/80 px-3 py-1.5 font-medium text-slate-700 transition hover:bg-slate-200/70"
          >
            <span>{expanded ? "收起通道面板" : "通道对比与切换"}</span>
            {expanded ? (
              <ChevronDown className="h-3.5 w-3.5" />
            ) : (
              <ChevronUp className="h-3.5 w-3.5" />
            )}
          </button>
        </div>
      </div>
    </div>
  );
}
