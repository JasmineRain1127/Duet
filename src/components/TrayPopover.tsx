import { useEffect, useMemo, useRef, useState } from "react";
import {
  QueryClient,
  QueryClientProvider,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { AlertTriangle, ArrowUpRight, RefreshCw } from "lucide-react";
import { CodexIcon, DuetIcon, GeminiAccountIcon } from "./BrandIcons";
import {
  fetchRefreshing,
  fetchSnapshot,
  hideTrayPopover,
  isTauriRuntime,
  openMainWindow,
  quitApp,
  resizeTrayPopover,
  subscribeSnapshotUpdates,
  triggerRefresh,
} from "../lib/api";
import {
  cn,
  formatDateTimeZh,
  formatPercent,
  formatTokens,
  formatUsageCost,
  isResetElapsed,
  quotaBarTone,
} from "../lib/format";
import {
  formatCodexPlanLabel,
  formatTrayResetSummary,
  isCodexProPlan,
  poolName,
  quotaTimes,
  recoveryView,
  resolveCodexWindowKeys,
} from "../lib/quotaTime";
import { useTheme } from "../lib/theme";
import type { AgyAccountSnapshot, QuotaWindow } from "../types";

const trayQueryClient = new QueryClient({
  defaultOptions: {
    queries: {
      refetchOnWindowFocus: false,
      retry: 1,
    },
  },
});

const WINDOW_SHORT_LABEL: Record<string, string> = {
  "5h": "5h",
  weekly: "每周",
  monthly: "每月",
};

function isWeeklyLocked(windows: QuotaWindow[], now: number): boolean {
  const weekly = windows.find((q) => q.window === "weekly");
  return Boolean(weekly && weekly.remainingPercent <= 0 && !isResetElapsed(weekly.resetsAt, now));
}

function CompactMeter({
  label,
  quota,
  now,
  lockedByWeekly = false,
  fullWidth = false,
}: {
  label: string;
  quota?: QuotaWindow;
  now: number;
  lockedByWeekly?: boolean;
  fullWidth?: boolean;
}) {
  if (lockedByWeekly) {
    return (
      <div className={cn("min-w-0 space-y-1 opacity-60", fullWidth && "col-span-full")}>
        <div className="flex items-baseline justify-between gap-2 text-[11px] leading-tight">
          <span className="text-muted">{label}</span>
          <span className="font-semibold text-danger">受周限</span>
        </div>
        <div className="quota-track h-[5px]" />
      </div>
    );
  }

  const elapsed = Boolean(quota && isResetElapsed(quota.resetsAt, now));
  const remaining = elapsed ? undefined : quota?.remainingPercent;
  const progress = Math.max(0, Math.min(100, remaining ?? 0));

  return (
    <div className={cn("min-w-0 space-y-1", fullWidth && "col-span-full")}>
      <div className="flex items-baseline justify-between gap-2 text-[11px] leading-tight">
        <span className="truncate text-muted">{label}</span>
        <span
          className={cn(
            "shrink-0 font-semibold",
            elapsed
              ? "text-muted"
              : remaining !== undefined && remaining < 10
                ? "text-danger"
                : "text-ink",
          )}
        >
          {elapsed ? "待确认" : remaining === undefined ? "—" : formatPercent(remaining)}
        </span>
      </div>
      <div className="quota-track h-[5px]">
        {progress > 0 && (
          <div className={cn("quota-fill", quotaBarTone(progress))} style={{ width: `${progress}%` }} />
        )}
      </div>
    </div>
  );
}

function standbyForecastSummary(account: AgyAccountSnapshot, now: number): string {
  const view = recoveryView(account, "Gemini", now);
  if ("at" in view && view.at) {
    const label = formatDateTimeZh(view.at).replace(/^今天\s*/, "");
    return `预计 ${label} ${view.blocked ? "恢复" : "重置"}`;
  }
  return view.status ?? view.detail;
}

function TrayPopoverContent() {
  const qc = useQueryClient();
  const rootRef = useRef<HTMLDivElement>(null);
  const desktop = isTauriRuntime();
  const nativeGlass = desktop && navigator.userAgent.includes("Macintosh");
  useTheme(nativeGlass);

  const [isRefreshing, setIsRefreshing] = useState(false);
  const [now, setNow] = useState(Date.now);

  const { data: snapshot } = useQuery({
    queryKey: ["snapshot"],
    queryFn: fetchSnapshot,
    networkMode: "always",
    refetchOnWindowFocus: true,
  });

  useEffect(() => {
    let id: number | undefined;
    const sync = () => {
      if (id !== undefined) {
        window.clearInterval(id);
        id = undefined;
      }
      if (!document.hidden) {
        setNow(Date.now());
        id = window.setInterval(() => setNow(Date.now()), 15_000);
      }
    };
    sync();
    document.addEventListener("visibilitychange", sync);
    return () => {
      document.removeEventListener("visibilitychange", sync);
      if (id !== undefined) window.clearInterval(id);
    };
  }, []);

  useEffect(() => {
    let active = true;
    fetchRefreshing()
      .then((busy) => {
        if (active) setIsRefreshing(busy);
      })
      .catch(() => {});

    let unlisten: (() => void) | undefined;
    subscribeSnapshotUpdates(
      (nextSnap) => {
        qc.setQueryData(["snapshot"], nextSnap);
      },
      (busy) => {
        setIsRefreshing(busy);
      },
    ).then((fn) => {
      if (active) unlisten = fn;
      else fn();
    });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [qc]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        void hideTrayPopover();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  useEffect(() => {
    if (!desktop || !rootRef.current) return;
    const node = rootRef.current;
    let lastHeight = 0;
    const syncHeight = () => {
      const next = Math.ceil(node.getBoundingClientRect().height);
      if (next > 0 && next !== lastHeight) {
        lastHeight = next;
        void resizeTrayPopover(next);
      }
    };
    syncHeight();
    const observer = new ResizeObserver(syncHeight);
    observer.observe(node);
    return () => observer.disconnect();
  }, [desktop, snapshot]);

  const refreshMutation = useMutation({
    networkMode: "always",
    mutationFn: () => triggerRefresh(true),
    onMutate: () => setIsRefreshing(true),
    onSuccess: (nextSnap) => {
      qc.setQueryData(["snapshot"], nextSnap);
    },
    onSettled: () => setIsRefreshing(false),
  });

  const codexQuotas = useMemo(
    () => (snapshot?.quotas ?? []).filter((q) => q.tool === "codex"),
    [snapshot],
  );
  const codexWindowKeys = useMemo(
    () => resolveCodexWindowKeys(codexQuotas, snapshot?.codexAccount?.planType),
    [codexQuotas, snapshot?.codexAccount?.planType],
  );
  const codexPlan = formatCodexPlanLabel(snapshot?.codexAccount);
  const codexPro = isCodexProPlan(snapshot?.codexAccount?.planType);
  const codexWeeklyLocked = isWeeklyLocked(codexQuotas, now);

  const codexResetSummary = useMemo(
    () => formatTrayResetSummary(codexQuotas, codexWindowKeys, now),
    [codexQuotas, codexWindowKeys, now],
  );

  const agyAccounts = snapshot?.agyAccounts ?? [];
  const activeIndex = Math.max(
    0,
    agyAccounts.findIndex((a) => a.isActive),
  );
  const activeAccount = agyAccounts[activeIndex];
  const standbyAccounts = agyAccounts
    .map((account, index) => ({ account, index }))
    .filter(({ account }) => !account.isActive);

  const activeGeminiQuotas = useMemo(() => {
    const allActive = (snapshot?.quotas ?? []).filter((q) => q.tool === "antigravity");
    const gemini = allActive.filter((q) => poolName(q.group) === "Gemini");
    return gemini.length > 0 ? gemini : allActive;
  }, [snapshot]);
  const agyWeeklyLocked = isWeeklyLocked(activeGeminiQuotas, now);

  const agyResetSummary = useMemo(
    () => formatTrayResetSummary(activeGeminiQuotas, ["5h", "weekly"], now),
    [activeGeminiQuotas, now],
  );

  const combined = snapshot?.combinedUsage;
  const todayUsage = combined?.daily[combined.daily.length - 1];
  const syncLabel = isRefreshing ? "同步中…" : quotaTimes(snapshot?.quotas ?? [], new Date(now), true);

  return (
    <div
      data-native-glass={nativeGlass}
      className="duet-shell tray-popover-shell w-full select-none text-ink"
    >
      <div ref={rootRef} className="w-full p-3">
        {/* Header */}
        <header className="flex items-center justify-between gap-2 border-b border-divider pb-2.5">
          <div className="flex min-w-0 items-center gap-2">
            <DuetIcon className="size-5 rounded-md p-[2px]" />
            <span title={syncLabel} className="text-[11px] leading-tight text-muted tabular-nums">{syncLabel}</span>
          </div>
          <div className="flex shrink-0 items-center gap-1">
            <button
              type="button"
              disabled={isRefreshing}
              onClick={() => refreshMutation.mutate()}
              title="刷新本机数据并联网核对额度，冷却期间复用已有结果"
              aria-label="立即刷新额度"
              className="glass-button grid size-6 place-items-center rounded-md disabled:opacity-50"
            >
              <RefreshCw
                className={cn("size-3.5", isRefreshing && "animate-spin text-info")}
                aria-hidden="true"
              />
            </button>
            <button
              type="button"
              onClick={() => void openMainWindow()}
              className="glass-button inline-flex h-6 items-center gap-1 rounded-md px-2 text-[11px] font-medium"
            >
              主窗
              <ArrowUpRight className="size-3" aria-hidden="true" />
            </button>
          </div>
        </header>

        {/* Body */}
        <main className="space-y-2 py-2.5">
          {/* Codex Card */}
          <section className="glass-card space-y-2 p-2.5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex min-w-0 items-center gap-2">
                <CodexIcon className="size-6 rounded-md" />
                <span className="text-[12.5px] font-semibold text-ink">Codex</span>
                {codexPlan.badge && (
                  <span
                    className={cn(
                      "rounded-full border px-1.5 py-0.5 text-[10px] font-medium leading-none",
                      codexPro
                        ? "border-info/30 bg-tint-selected text-info"
                        : "border-edge bg-tint text-secondary",
                    )}
                  >
                    {codexPlan.badge}
                  </span>
                )}
              </div>
              <span
                className={cn(
                  "truncate text-[11px]",
                  codexResetSummary.isWeeklyWarning ? "font-medium text-danger" : "text-muted",
                )}
              >
                {codexResetSummary.text}
              </span>
            </div>

            <div className={cn("grid gap-2.5", codexWindowKeys.length > 1 ? "grid-cols-2" : "grid-cols-1")}>
              {codexWindowKeys.map((key) => {
                const quota = codexQuotas.find((q) => q.window === key);
                const label =
                  codexWindowKeys.length === 1 && key === "weekly" && codexPro
                    ? "每周额度（无 5h 限制）"
                    : WINDOW_SHORT_LABEL[key] ?? key;
                return (
                  <CompactMeter
                    key={key}
                    label={label}
                    quota={quota}
                    now={now}
                    lockedByWeekly={key === "5h" && codexWeeklyLocked}
                    fullWidth={codexWindowKeys.length === 1}
                  />
                );
              })}
            </div>
          </section>

          {/* Active Gemini Card */}
          <section className="glass-card quota-account-active space-y-2 p-2.5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex min-w-0 items-center gap-2">
                <GeminiAccountIcon
                  id={activeAccount?.id ?? "primary"}
                  index={activeIndex}
                  size="sm"
                />
                <span className="truncate text-[12.5px] font-semibold text-ink">
                  {activeAccount?.label ?? "主账号"}
                </span>
                <span className="inline-flex shrink-0 items-center gap-1 rounded-full bg-tint px-1.5 py-0.5 text-[10px] font-medium leading-none text-success">
                  <span className="status-dot-active size-1.5 rounded-full" />
                  使用中
                </span>
              </div>
              <span
                className={cn(
                  "shrink-0 truncate text-[11px]",
                  agyResetSummary.isWeeklyWarning ? "font-medium text-danger" : "text-muted",
                )}
              >
                {agyResetSummary.text}
              </span>
            </div>

            <div className="grid grid-cols-2 gap-2.5">
              <CompactMeter
                label="5h"
                quota={activeGeminiQuotas.find((q) => q.window === "5h")}
                now={now}
                lockedByWeekly={agyWeeklyLocked}
              />
              <CompactMeter
                label="每周"
                quota={activeGeminiQuotas.find((q) => q.window === "weekly")}
                now={now}
              />
            </div>
          </section>

          {/* Standby Gemini Capsules */}
          {standbyAccounts.map(({ account, index }) => (
            <div
              key={account.id}
              className="glass-inset flex items-center justify-between gap-2 rounded-xl px-2.5 py-1.5 text-[11px]"
            >
              <div className="flex min-w-0 items-center gap-2">
                <GeminiAccountIcon id={account.id} index={index} size="xs" />
                <span className="truncate font-medium text-ink">{account.label}</span>
                <span className="shrink-0 text-[10px] text-muted">快照</span>
              </div>
              <span className="shrink-0 text-muted">{standbyForecastSummary(account, now)}</span>
            </div>
          ))}

          {/* Warnings (single compact line if present) */}
          {snapshot && snapshot.warnings.length > 0 && (
            <div
              title={snapshot.warnings.join("\n")}
              className="glass-inset flex items-center gap-1.5 rounded-lg px-2 py-1 text-[10.5px] text-warning"
            >
              <AlertTriangle className="size-3 shrink-0" aria-hidden="true" />
              <span className="truncate">{snapshot.warnings[0]}</span>
            </div>
          )}
        </main>

        {/* Footer */}
        <footer className="flex items-center justify-between border-t border-divider pt-2 text-[11px] text-muted">
          <span>
            <span title={todayUsage?.codexOfficial
              ? "Codex 采用个人资料页用量，反重力和费用估算使用本机请求"
              : "今日用量和估算费用来自本机记录"}>
              今日
            </span>{" "}
            <strong className="font-semibold text-ink">
              {formatTokens(combined?.todayTokens ?? 0)}
            </strong>{" "}
            ·{" "}
            <strong className="font-semibold text-ink">
              {formatUsageCost(combined?.todayCostUsd ?? 0, todayUsage?.localTokens ?? 0, todayUsage?.unpricedTokens ?? 0, combined?.todayTokens ?? 0)}
            </strong>
          </span>
          <button
            type="button"
            onClick={() => void quitApp()}
            className="text-muted transition-colors hover:text-ink"
          >
            退出
          </button>
        </footer>
      </div>
    </div>
  );
}

export function TrayPopoverRoot() {
  return (
    <QueryClientProvider client={trayQueryClient}>
      <TrayPopoverContent />
    </QueryClientProvider>
  );
}
