import { quotaTimes, syncIssueLabel } from "../lib/quotaTime";
import type { QuotaWindow } from "../types";
import { Moon, RefreshCw, Sun } from "lucide-react";
import { AUTO_SYNC_LABEL, AUTO_SYNC_POLICY, cn } from "../lib/format";
import { THEME_LABELS, type Appearance, type ThemeMode } from "../lib/theme";

export function WindowStatusBar({
  quotas, localOnly, isRefreshing, onRefresh, refreshError, browserPreview,
  themeMode, appearance, onSelectTheme,
}: {
  quotas: QuotaWindow[];
  localOnly: boolean;
  isRefreshing: boolean;
  onRefresh: () => void;
  refreshError: string | null;
  browserPreview: boolean;
  themeMode: ThemeMode;
  appearance: Appearance;
  onSelectTheme: (mode: ThemeMode) => void;
}) {
  const nextTheme = appearance === "dark" ? "light" : "dark";
  const currentTheme = themeMode === "system"
    ? `${THEME_LABELS.system}（${THEME_LABELS[appearance]}）`
    : THEME_LABELS[themeMode];
  const syncFailed = !browserPreview && !isRefreshing && Boolean(refreshError);
  const paused = syncFailed && refreshError?.includes("暂停联网");

  return (
    <footer className="glass-statusbar shrink-0">
      <div className="mx-auto flex min-h-[49px] w-full max-w-[1680px] items-center justify-between gap-3 px-4 sm:px-6 lg:px-7">
        <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted" role="status">
          <span className="whitespace-nowrap">{quotaTimes(quotas)}</span>
          <span className={cn("flex items-center gap-1.5", paused ? "text-warning" : syncFailed && "text-danger")}
            title={browserPreview ? undefined : syncFailed ? refreshError ?? undefined : AUTO_SYNC_POLICY}>
            <span className={cn(
              "size-2 shrink-0 rounded-full",
              browserPreview ? "bg-indicator" : isRefreshing ? "animate-pulse bg-info" : paused ? "bg-warning" : syncFailed ? "bg-danger" : "status-dot-active",
            )} />
            {browserPreview ? "浏览器预览" : isRefreshing ? "同步中" : refreshError ? syncIssueLabel(refreshError, quotas) : localOnly ? "仅本机同步" : AUTO_SYNC_LABEL}
          </span>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <button type="button" aria-label={`切换到${THEME_LABELS[nextTheme]}`}
            title={`当前：${currentTheme} · 切换到${THEME_LABELS[nextTheme]}`}
            className="glass-icon-button" onClick={() => onSelectTheme(nextTheme)}>
            {appearance === "dark" ? <Moon className="size-4" aria-hidden="true" /> : <Sun className="size-4" aria-hidden="true" />}
          </button>
          <button type="button" aria-label="刷新额度" title="刷新本机数据并联网核对额度，冷却期间复用已有结果" className="glass-icon-button disabled:opacity-50" onClick={onRefresh} disabled={isRefreshing}>
            <RefreshCw className={cn("size-4", isRefreshing && "animate-spin")} aria-hidden="true" />
          </button>
        </div>
      </div>
    </footer>
  );
}
