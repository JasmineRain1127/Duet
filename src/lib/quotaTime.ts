import type { AgyAccountSnapshot } from "../types";

export function isCodexProPlan(planType?: string | null): boolean {
  return Boolean(planType && /^pro($|[_-])/i.test(planType.trim()));
}

export function formatCodexPlanLabel(
  account?: { planType?: string | null; authType?: string | null } | null,
): { badge: string | null; full: string } {
  const raw = account?.planType?.trim().toLowerCase() || "";
  const auth = account?.authType?.trim().toLowerCase() || "";
  if (raw === "pro" || /^pro[_-]/.test(raw)) return { badge: "Pro", full: "ChatGPT Pro" };
  if (raw === "plus") return { badge: "Plus", full: "ChatGPT Plus" };
  if (raw === "team") return { badge: "Team", full: "ChatGPT Team" };
  if (raw === "business") return { badge: "Business", full: "ChatGPT Business" };
  if (raw === "enterprise") return { badge: "Enterprise", full: "ChatGPT Enterprise" };
  if (raw === "edu") return { badge: "Edu", full: "ChatGPT Edu" };
  if (raw === "go") return { badge: "Go", full: "ChatGPT Go" };
  if (raw === "free") return { badge: "Free", full: "ChatGPT Free" };
  if (raw === "api" || auth === "apikey" || auth === "api_key") {
    return { badge: "API", full: "OpenAI API" };
  }
  if (raw) {
    const cap = raw.charAt(0).toUpperCase() + raw.slice(1);
    return { badge: cap, full: `ChatGPT ${cap}` };
  }
  return { badge: null, full: "待检测" };
}

const CODEX_WINDOW_ORDER: Record<string, number> = {
  "5h": 0,
  weekly: 1,
  monthly: 2,
};

export function resolveCodexWindowKeys(
  windows: readonly { window: string }[],
  planType?: string | null,
): string[] {
  if (windows.length === 0) {
    return isCodexProPlan(planType) ? ["weekly"] : ["5h", "weekly"];
  }
  const unique = [...new Set(windows.map((w) => w.window))];
  unique.sort(
    (a, b) => (CODEX_WINDOW_ORDER[a] ?? 99) - (CODEX_WINDOW_ORDER[b] ?? 99) || a.localeCompare(b),
  );
  return unique;
}

export function formatCompactCountdown(
  iso: string | null | undefined,
  nowMs: number = Date.now(),
  remainingPercent?: number,
): string {
  if (!iso) {
    return remainingPercent !== undefined && remainingPercent >= 99.5 ? "满额" : "—";
  }
  const target = Date.parse(iso);
  if (!Number.isFinite(target) || target <= 0) {
    return remainingPercent !== undefined && remainingPercent >= 99.5 ? "满额" : "—";
  }
  if (target <= nowMs) return "待确认";
  const diffSec = Math.ceil((target - nowMs) / 1000);
  const days = Math.floor(diffSec / 86400);
  const hours = Math.floor((diffSec % 86400) / 3600);
  const mins = Math.floor((diffSec % 3600) / 60);
  if (days > 0) return hours > 0 ? `${days}d${hours}h` : `${days}d`;
  if (hours > 0) return mins > 0 ? `${hours}h${mins}m` : `${hours}h`;
  return `${Math.max(1, mins)}m`;
}

export function poolName(group: string) {
  if (/gemini/i.test(group)) return "Gemini";
  if (/claude|gpt/i.test(group)) return "Claude & GPT";
  return group;
}

export function agyReadingLabel(account: AgyAccountSnapshot, now: number) {
  if (!account.updatedAt) return "待同步";
  if (!account.isActive) return "快照";
  if (account.quotas.some((q) => q.source === "pinland")) {
    return now - Date.parse(account.updatedAt) >= 3 * 60_000 ? "待更新" : "PINland";
  }
  if (now - Date.parse(account.updatedAt) >= 30 * 60_000) return "待更新";
  return account.quotas.some((q) => q.source === "agy-prism") ? "本机" : "查询";
}

export function countdownParts(seconds: number) {
  const [major, minor, majorUnit, minorUnit] =
    seconds >= 86400
      ? ([Math.floor(seconds / 86400), Math.floor(seconds / 3600) % 24, "天", "小时"] as const)
      : seconds >= 3600
        ? ([Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, "小时", "分钟"] as const)
        : ([Math.floor(seconds / 60), seconds % 60, "分钟", "秒"] as const);
  return { major, minor, majorUnit, minorUnit };
}

// The backend forecast also drives notifications. Use the raw windows only
// to explain the chosen time, never to infer a new balance after a reset.
export function recoveryView(account: AgyAccountSnapshot, pool: string, now: number) {
  const forecast = account.forecasts.find((f) => f.pool === pool);
  const rows = account.quotas.filter(
    (q) => poolName(q.group) === pool && (q.window === "5h" || q.window === "weekly"),
  );
  const complete = rows.some((q) => q.source === "pinland" && q.window === "weekly" && q.remainingPercent === 0)
    || ["5h", "weekly"].every((key) => rows.some((q) => q.window === key));
  if (!forecast || !complete) {
    return { status: "待同步", detail: rows.length ? "额度数据不完整" : "暂无此模型池快照" };
  }

  const at =
    forecast.at && Date.parse(forecast.at) <= now && forecast.laterAt ? forecast.laterAt : forecast.at;
  const target = at ? Date.parse(at) : NaN;
  const uncertain = account.hasUnrecordedActivity;
  const available = uncertain ? "余量待确认" : "可用";
  if (!at || !Number.isFinite(target) || target <= 0) {
    if (forecast.blocked) return { status: "待确认", detail: "恢复时间未知" };
    const full = rows.every((q) => q.remainingPercent >= 100);
    return { status: available, detail: full ? "快照满额，尚未计时" : "下次重置时间未知" };
  }
  if (target <= now) {
    return {
      status: forecast.blocked ? "预计已恢复" : "已到重置时间",
      detail: "切回账号后确认余量",
    };
  }
  const blockers = rows.filter(
    (q) => q.remainingPercent <= 0 && q.resetsAt && Date.parse(q.resetsAt) === target,
  );
  const weekly = blockers.some((q) => q.window === "weekly");
  const short = blockers.some((q) => q.window === "5h");
  const reason = weekly && short ? "两项额度同时重置" : weekly ? "需等周额度重置" : "需等 5 小时额度重置";
  return {
    at,
    seconds: Math.ceil((target - now) / 1000),
    blocked: forecast.blocked,
    detail: forecast.blocked ? reason : uncertain ? available : "可用 · 上次同步时有余量",
    tone: forecast.blocked ? (weekly ? "weekly" : "5h") : uncertain ? "pending" : "available",
  };
}

const TRAY_WINDOW_SHORT_LABEL: Record<string, string> = {
  "5h": "5h",
  weekly: "每周",
  monthly: "每月",
};

export interface TrayResetSummary {
  text: string;
  isWeeklyWarning: boolean;
}

export function formatTrayResetSummary(
  quotas: readonly { window: string; remainingPercent: number; resetsAt?: string | null }[],
  windowKeys: readonly string[],
  nowMs: number = Date.now(),
): TrayResetSummary {
  const formatWindow = (
    key: string,
    q: { remainingPercent: number; resetsAt?: string | null },
  ): string => {
    const countdown = formatCompactCountdown(q.resetsAt, nowMs, q.remainingPercent);
    const body =
      countdown === "满额" || countdown === "待确认" || countdown === "—"
        ? countdown
        : `${countdown} 后重置`;
    if (key === "5h") return body;
    const short = TRAY_WINDOW_SHORT_LABEL[key] ?? key;
    return `${short} ${body}`;
  };

  const weekly = windowKeys.includes("weekly")
    ? quotas.find((item) => item.window === "weekly")
    : undefined;
  const weeklyTarget = weekly?.resetsAt ? Date.parse(weekly.resetsAt) : NaN;
  const weeklyElapsed = Boolean(Number.isFinite(weeklyTarget) && weeklyTarget > 0 && weeklyTarget <= nowMs);
  const weeklyLow = Boolean(weekly && !weeklyElapsed && weekly.remainingPercent < 5);

  if (windowKeys.includes("5h")) {
    if (weeklyLow && weekly) {
      return { text: formatWindow("weekly", weekly), isWeeklyWarning: true };
    }
    const fiveHour = quotas.find((item) => item.window === "5h");
    if (fiveHour) {
      return { text: formatWindow("5h", fiveHour), isWeeklyWarning: false };
    }
  }

  for (const key of windowKeys) {
    const q = quotas.find((item) => item.window === key);
    if (q) {
      return {
        text: formatWindow(key, q),
        isWeeklyWarning: key === "weekly" && weeklyLow,
      };
    }
  }

  return { text: "等待同步", isWeeklyWarning: false };
}


// A current Codex reading must never make an older Antigravity reading look fresh.
export function syncIssueLabel(error: string, windows: readonly { tool: string; source: string }[]) {
  if (error.startsWith("读取本机额度失败")) return "本机额度读取失败";
  if (error.startsWith("Codex 个人资料")) return "Codex 个人资料更新失败";
  const match = /^(Codex|Antigravity) (额度|用量)/.exec(error);
  if (!match) return "刷新失败";
  const codex = match[1] === "Codex";
  const name = codex ? "Codex" : "反重力";
  if (match[2] === "用量") return name + " 本机用量读取失败";
  if (!error.includes("暂停联网")) return name + " 额度刷新失败";
  const rows = windows.filter(w => w.tool === (codex ? "codex" : "antigravity"));
  const source = rows.some(w => w.source === (codex ? "codex-session" : "pinland"))
    ? codex ? "使用会话额度" : "使用 PINland 额度"
    : rows.length ? "保留上次额度" : "等待额度更新";
  return name + " 联网查询暂缓 · " + source;
}

export function quotaTimes(
  windows: readonly { tool: string; fetchedAt: string }[],
  now = new Date(),
  compact = false,
) {
  const format = (tool: string) => {
    const latest = Math.max(...windows.filter((w) => w.tool === tool)
      .map((w) => Date.parse(w.fetchedAt)).filter(Number.isFinite));
    if (!Number.isFinite(latest)) return "待同步";
    const at = new Date(latest);
    const pad = (n: number) => String(n).padStart(2, "0");
    const time = pad(at.getHours()) + ":" + pad(at.getMinutes());
    if (at.toDateString() !== now.toDateString()) return (at.getMonth() + 1) + "/" + at.getDate() + " " + time;
    return compact ? time : time + ":" + pad(at.getSeconds());
  };
  return "Codex " + format("codex") + " · 反重力 " + format("antigravity");
}
