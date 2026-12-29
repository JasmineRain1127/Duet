import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

export const AUTO_SYNC_LABEL = "自动同步";
export const AUTO_SYNC_POLICY = "Codex 读取会话额度。反重力可在设置中连接 PINland，只同步当前账号的本地记录。时间取自各自最新的额度记录。点击刷新可联网核对，各平台独立限频。";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

export function formatTokens(n: number): string {
  if (!Number.isFinite(n) || n <= 0) return "0";
  if (n >= 1_000_000_000) return `${(n / 1_000_000_000).toFixed(2)}B`;
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(2)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return n.toLocaleString("zh-CN");
}

const usdAmount = new Intl.NumberFormat("en-US", {
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});
const usdRate = new Intl.NumberFormat("en-US", { maximumFractionDigits: 9 });

export function formatUsd(amount: number): string {
  if (amount > 0 && amount < 0.01) return "< US$0.01";
  return `US$${usdAmount.format(amount)}`;
}

export function formatUsageCost(cost: number, localTokens: number, unpriced: number, total = localTokens): string {
  if (!localTokens && total > 0) return "—";
  if (localTokens > 0 && unpriced >= localTokens) return "未计价";
  return formatUsd(cost);
}

export function formatUsdRate(amount: number): string {
  return `$${usdRate.format(amount)}`;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 * 1024) {
    const kb = bytes / 1024;
    return `${kb.toFixed(bytes >= 10 * 1024 ? 0 : 1)} KB`;
  }
  if (bytes < 1024 * 1024 * 1024) {
    const mb = bytes / (1024 * 1024);
    return `${mb.toFixed(bytes >= 100 * 1024 * 1024 ? 0 : 1)} MB`;
  }
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function formatPercent(v: number): string {
  if (!Number.isFinite(v)) return "--";
  return `${Math.max(0, Math.min(100, v)).toFixed(v >= 10 || v === 0 ? 0 : 1)}%`;
}

export function isResetElapsed(
  iso: string | null,
  nowMs: number = Date.now(),
): boolean {
  if (!iso) return false;
  const target = new Date(iso).getTime();
  if (Number.isNaN(target) || target <= 0) return false;
  return target <= nowMs;
}

export function formatCountdownZh(
  iso: string | null,
  nowMs: number = Date.now(),
  remainingPercent?: number,
): string {
  if (!iso) {
    return remainingPercent !== undefined && remainingPercent >= 99.5
      ? "满额未计时"
      : "未知重置时间";
  }
  const target = new Date(iso).getTime();
  if (Number.isNaN(target) || target <= 0) {
    return remainingPercent !== undefined && remainingPercent >= 99.5
      ? "满额未计时"
      : "未知重置时间";
  }
  const diffSec = Math.ceil((target - nowMs) / 1000);
  if (diffSec <= 0) return "已到重置时间";
  const days = Math.floor(diffSec / 86400);
  const hours = Math.floor((diffSec % 86400) / 3600);
  const mins = Math.floor((diffSec % 3600) / 60);
  if (days > 0) return `${days} 天 ${hours} 小时后重置`;
  if (hours > 0) return `${hours} 小时 ${mins} 分后重置`;
  return `${Math.max(1, mins)} 分钟后重置`;
}

export function formatTimeZh(iso: string | null): string {
  if (!iso) return "--";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "--";
  return d.toLocaleTimeString("zh-CN", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

export function formatDateTimeZh(iso: string | null): string {
  if (!iso) return "--";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "--";
  const now = new Date();
  const sameDay =
    d.getFullYear() === now.getFullYear() &&
    d.getMonth() === now.getMonth() &&
    d.getDate() === now.getDate();
  const time = d.toLocaleTimeString("zh-CN", {
    hour: "2-digit",
    minute: "2-digit",
  });
  if (sameDay) return `今天 ${time}`;
  const month = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${month}-${day} ${time}`;
}

export function quotaBarTone(remaining: number): string {
  if (remaining > 30) return "quota-success";
  if (remaining >= 10) return "quota-warning";
  return "quota-danger";
}

export interface ResetClockInfo {
  state: "counting" | "elapsed" | "full" | "unknown";
  seconds: number;
  days: number;
  hms: string;
  resetAtLabel: string;
  /** Remaining fraction of the window (1 = full window left, 0 = reset reached). */
  remainingFraction: number;
}

function pad2(n: number): string {
  return String(Math.max(0, Math.floor(n))).padStart(2, "0");
}

function windowDurationSeconds(windowKey: string): number {
  if (windowKey === "weekly") return 7 * 86400;
  if (windowKey === "monthly") return 30 * 86400;
  if (windowKey === "5h") return 5 * 3600;
  const minsMatch = /^(\d+)m$/i.exec(windowKey);
  if (minsMatch) return Math.max(60, Number(minsMatch[1]) * 60);
  return 5 * 3600;
}

export function formatResetClock(
  iso: string | null | undefined,
  nowMs: number,
  windowKey: string,
  remainingPercent?: number,
): ResetClockInfo {
  const windowSecs = windowDurationSeconds(windowKey);
  const target = iso ? Date.parse(iso) : NaN;
  if (!iso || !Number.isFinite(target) || target <= 0) {
    const isFull = remainingPercent !== undefined && remainingPercent >= 99.5;
    return {
      state: isFull ? "full" : "unknown",
      seconds: 0,
      days: 0,
      hms: isFull ? "满额" : "--:--:--",
      resetAtLabel: isFull ? "满额未计时" : "未知重置时间",
      remainingFraction: isFull ? 1 : 0,
    };
  }
  const diffSec = Math.ceil((target - nowMs) / 1000);
  if (diffSec <= 0) {
    return {
      state: "elapsed",
      seconds: 0,
      days: 0,
      hms: "00:00:00",
      resetAtLabel: "已到重置时间",
      remainingFraction: 0,
    };
  }
  const days = Math.floor(diffSec / 86400);
  const hours = Math.floor((diffSec % 86400) / 3600);
  const mins = Math.floor((diffSec % 3600) / 60);
  const secs = diffSec % 60;
  return {
    state: "counting",
    seconds: diffSec,
    days,
    hms: `${pad2(hours)}:${pad2(mins)}:${pad2(secs)}`,
    resetAtLabel: `${formatDateTimeZh(iso)} 重置`,
    remainingFraction: Math.max(0.02, Math.min(1, diffSec / windowSecs)),
  };
}
