import { useEffect, useState } from "react";
import { AlertTriangle, CheckCircle2, Loader2, Terminal, XCircle } from "lucide-react";
import { api } from "../api";
import type { TaskProgress } from "../types";

interface TaskProgressCardProps {
  taskId: string | null;
  onComplete?: (task: TaskProgress) => void;
  onDismiss?: () => void;
}

const STAGE_LABEL: Record<string, string> = {
  queued: "排队中",
  downloading: "下载中",
  verifying: "SHA-256 校验",
  extracting: "解压中",
  installing: "部署 / 更新中",
  completed: "已完成",
  cancelled: "已取消",
  failed: "失败",
};

export function TaskProgressCard({ taskId, onComplete, onDismiss }: TaskProgressCardProps) {
  const [task, setTask] = useState<TaskProgress | null>(null);
  const [showLogs, setShowLogs] = useState(true);
  const [cancelling, setCancelling] = useState(false);

  useEffect(() => {
    if (!taskId) {
      setTask(null);
      return;
    }
    let stopped = false;
    let notified = false;

    const poll = async () => {
      try {
        const res = await api.getTaskProgress(taskId);
        if (stopped || !res) return;
        setTask(res);
        if (res.done && !notified) {
          notified = true;
          onComplete?.(res);
        }
      } catch {
        // ignore transient errors
      }
    };

    poll();
    const timer = setInterval(poll, 500);
    return () => {
      stopped = true;
      clearInterval(timer);
    };
  }, [taskId, onComplete]);

  if (!taskId || !task) return null;

  const handleCancel = async () => {
    setCancelling(true);
    try {
      await api.cancelTask(task.task_id);
    } finally {
      setCancelling(false);
    }
  };

  const borderCls =
    task.stage === "completed"
      ? "border-emerald-200 bg-emerald-50/80"
      : task.stage === "failed"
        ? "border-rose-200 bg-rose-50/80"
        : task.stage === "cancelled"
          ? "border-amber-200 bg-amber-50/80"
          : "border-sky-200 bg-sky-50/80";

  return (
    <div className={`rounded-2xl border p-3.5 text-xs space-y-2.5 shadow-sm ${borderCls}`}>
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          {!task.done ? (
            <Loader2 className="h-4 w-4 shrink-0 animate-spin text-sky-600" />
          ) : task.stage === "completed" ? (
            <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-600" />
          ) : task.stage === "cancelled" ? (
            <AlertTriangle className="h-4 w-4 shrink-0 text-amber-600" />
          ) : (
            <XCircle className="h-4 w-4 shrink-0 text-rose-600" />
          )}
          <span className="rounded-full bg-white/90 border border-slate-200/80 px-2 py-0.5 text-[10px] font-semibold text-slate-700 shrink-0">
            {STAGE_LABEL[task.stage] ?? task.stage}
          </span>
          <span className="truncate font-medium text-slate-800" title={task.message}>
            {task.message}
          </span>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <button
            onClick={() => setShowLogs((v) => !v)}
            className="inline-flex items-center gap-1 rounded-lg px-2 py-0.5 text-[11px] font-medium text-slate-600 hover:bg-white/80 hover:text-slate-900"
          >
            <Terminal className="h-3 w-3" />
            {showLogs ? "隐藏日志" : "查看日志"}
          </button>
          {!task.done ? (
            <button
              onClick={handleCancel}
              disabled={cancelling}
              className="rounded-lg border border-rose-200 bg-white px-2.5 py-0.5 text-[11px] font-medium text-rose-600 hover:bg-rose-50 disabled:opacity-50"
            >
              {cancelling ? "取消中..." : "取消"}
            </button>
          ) : (
            onDismiss && (
              <button
                onClick={onDismiss}
                className="rounded-lg border border-slate-200 bg-white px-2.5 py-0.5 text-[11px] font-medium text-slate-600 hover:bg-slate-50"
              >
                关闭
              </button>
            )
          )}
        </div>
      </div>

      {/* Smooth rounded progress bar */}
      <div className="h-2 w-full overflow-hidden rounded-full bg-white/90 ring-1 ring-slate-200/70">
        <div
          className={`h-full rounded-full transition-all duration-300 ${
            task.stage === "failed"
              ? "bg-rose-500"
              : task.stage === "completed"
                ? "bg-emerald-500"
                : task.stage === "cancelled"
                  ? "bg-amber-500"
                  : "bg-gradient-to-r from-sky-500 to-indigo-500"
          }`}
          style={{ width: `${Math.max(task.done ? 100 : 5, Math.min(100, task.percent))}%` }}
        />
      </div>

      {/* Fallback Hint when failed */}
      {task.fallback_hint && (
        <div className="rounded-xl border border-amber-200 bg-white/90 p-3 text-[11px] text-amber-800 whitespace-pre-wrap leading-relaxed">
          {task.fallback_hint}
        </div>
      )}

      {/* Live Logs */}
      {showLogs && task.logs.length > 0 && (
        <pre className="max-h-32 overflow-y-auto rounded-xl border border-slate-200/80 bg-slate-900 p-2.5 font-mono text-[11px] text-slate-200 whitespace-pre-wrap">
          {task.logs.slice(-60).join("\n")}
        </pre>
      )}
    </div>
  );
}
