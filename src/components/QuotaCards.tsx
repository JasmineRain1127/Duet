import { useEffect, useState, type KeyboardEvent, type ReactNode } from "react";
import { CalendarDays, Check, Clock3, Gauge } from "lucide-react";
import { AccountBadge, AccountIcon, AccountManager } from "./AccountManager";
import { CodexIcon } from "./BrandIcons";
import { RecoveryPanel } from "./RecoveryPanel";
import type { HarnessView } from "./OverviewPage";
import {
  agyReadingLabel,
  countdownParts,
  formatCodexPlanLabel,
  isCodexProPlan,
  poolName,
  resolveCodexWindowKeys,
} from "../lib/quotaTime";
import {
  AUTO_SYNC_LABEL,
  AUTO_SYNC_POLICY,
  cn,
  formatCountdownZh,
  formatDateTimeZh,
  formatPercent,
  formatResetClock,
  isResetElapsed,
  quotaBarTone,
  type ResetClockInfo,
} from "../lib/format";
import type { AgyAccountSnapshot, CodexAccountInfo, QuotaWindow } from "../types";

function useQuotaClock(fast: boolean) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    let id: number | undefined;
    const stepMs = fast ? 1_000 : 15_000;
    const sync = () => {
      if (id !== undefined) {
        window.clearInterval(id);
        id = undefined;
      }
      if (!document.hidden) {
        setNow(Date.now());
        id = window.setInterval(() => setNow(Date.now()), stepMs);
      }
    };
    sync();
    document.addEventListener("visibilitychange", sync);
    return () => {
      document.removeEventListener("visibilitychange", sync);
      if (id !== undefined) window.clearInterval(id);
    };
  }, [fast]);
  return now;
}

const quotaLabel: Record<string, string> = {
  "5h": "5 小时额度",
  weekly: "每周额度",
  monthly: "每月额度",
};

function isWeeklyLocked(windows: QuotaWindow[], now: number): boolean {
  const weekly = windows.find((q) => q.window === "weekly");
  if (!weekly || weekly.remainingPercent > 0) return false;
  if (isResetElapsed(weekly.resetsAt, now)) return false;
  return true;
}

function QuotaMeter({
  label,
  quota,
  now,
  colored = false,
  lockedByWeekly = false,
}: {
  label: string;
  quota?: QuotaWindow;
  now: number;
  colored?: boolean;
  lockedByWeekly?: boolean;
}) {
  if (lockedByWeekly) {
    return (
      <div className="grid min-w-0 gap-1.5 opacity-55" aria-label={`${label}（受周限额锁定）`}>
        <div className="flex flex-wrap items-baseline justify-between gap-x-1 text-[11px] leading-[14px]">
          <span className="shrink-0 whitespace-nowrap font-medium text-secondary">{label}</span>
          <span className="ml-auto min-w-0 truncate text-muted">受周限额锁定</span>
        </div>
        <div className="flex items-baseline gap-1.5">
          <span className="text-[24px] font-semibold leading-none tracking-tight text-muted">—</span>
          <span className="text-[10px] text-muted">每周额度已耗尽</span>
        </div>
        <div className="quota-track" />
      </div>
    );
  }

  const tone = colored && quota ? getWindowMeta(quota.window) : undefined;
  const projected = Boolean(quota && isResetElapsed(quota.resetsAt, now));
  const remaining = projected ? undefined : quota?.remainingPercent;
  const progress = Math.max(0, Math.min(100, remaining || 0));
  const resets = quota
    ? projected
      ? "已到重置时间"
      : formatCountdownZh(quota.resetsAt, now, quota.remainingPercent)
    : "暂无数据";

  return (
    <div className="grid min-w-0 gap-1.5" aria-label={label}>
      <div className="flex flex-wrap items-baseline justify-between gap-x-1 text-[11px] leading-[14px]">
        <span className="shrink-0 whitespace-nowrap font-medium text-secondary">{label}</span>
        <span
          className="ml-auto min-w-0 truncate text-muted"
          title={quota?.resetsAt ? `${resets} · ${formatDateTimeZh(quota.resetsAt)}` : undefined}
        >
          {resets}
        </span>
      </div>
      <div className="flex items-baseline gap-1">
        {projected && <span className="text-[11px] font-medium text-muted">待确认</span>}
        <span
          className={cn(
            "text-[24px] font-semibold leading-none tracking-tight",
            projected ? "text-muted" : "text-ink",
          )}
        >
          {remaining === undefined ? "—" : formatPercent(remaining)}
        </span>
        {remaining !== undefined && !projected && <span className="text-[10px] text-muted">剩余</span>}
      </div>
      <div className="quota-track">
        {progress > 0 && (
          <div
            className={cn("quota-fill", quotaBarTone(progress))}
            style={{ width: `${progress}%`, background: tone?.color, boxShadow: tone ? "none" : undefined }}
          />
        )}
      </div>
    </div>
  );
}

function QuotaPanel({
  title,
  actions,
  children,
}: {
  title: string;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section
      className="glass-card flex min-h-[19rem] min-w-0 flex-col p-3.5"
      aria-labelledby="harness-quota-title"
    >
      <header className="mb-3 flex min-h-7 flex-wrap items-center justify-between gap-2">
        <h2 id="harness-quota-title" className="text-base font-semibold text-ink">
          {title}
        </h2>
        {actions}
      </header>
      <div className="grid flex-1 auto-rows-fr grid-cols-[repeat(auto-fit,minmax(min(100%,11rem),1fr))] gap-2.5">
        {children}
      </div>
    </section>
  );
}

function QuotaPair({
  windows,
  now,
  colored = false,
  windowKeys = ["5h", "weekly"],
}: {
  windows: QuotaWindow[];
  now: number;
  colored?: boolean;
  windowKeys?: string[];
}) {
  const weeklyLocked = windowKeys.includes("5h") && isWeeklyLocked(windows, now);
  if (windowKeys.length === 1) {
    const key = windowKeys[0];
    return (
      <div className="flex min-h-[166px] flex-1 flex-col justify-center py-2">
        <QuotaMeter
          label={getWindowMeta(key).label}
          quota={windows.find((quota) => quota.window === key)}
          now={now}
          colored={colored}
        />
      </div>
    );
  }
  return (
    <div className="grid min-h-[166px] flex-1 auto-rows-fr divide-y divide-divider">
      {windowKeys.map((window) => (
        <div key={window} className="flex min-w-0 flex-col justify-center py-2">
          <QuotaMeter
            label={getWindowMeta(window).label}
            quota={windows.find((quota) => quota.window === window)}
            now={now}
            colored={colored}
            lockedByWeekly={window === "5h" && weeklyLocked}
          />
        </div>
      ))}
    </div>
  );
}

type WindowMeta = {
  color: string;
  glow: string;
  short: string;
  label: string;
  resetTitle: string;
};

const WINDOW_META: Record<string, WindowMeta> = {
  "5h": {
    color: "#3085ff",
    glow: "rgb(48 133 255 / .22)",
    short: "5 小时",
    label: "5 小时额度",
    resetTitle: "5 小时重置",
  },
  weekly: {
    color: "#8856f7",
    glow: "rgb(136 86 247 / .22)",
    short: "每周",
    label: "每周额度",
    resetTitle: "每周重置",
  },
  monthly: {
    color: "#0ea5e9",
    glow: "rgb(14 165 233 / .22)",
    short: "每月",
    label: "每月额度",
    resetTitle: "每月重置",
  },
};

function getWindowMeta(key: string): WindowMeta {
  return (
    WINDOW_META[key] ?? {
      color: "#10c97a",
      glow: "rgb(16 201 122 / .22)",
      short: key,
      label: `${key} 额度`,
      resetTitle: `${key} 重置`,
    }
  );
}
const DONE_TONE = { color: "#10c97a", glow: "rgb(16 201 122 / .55)" };

function CountdownRing({
  size,
  stroke,
  clock,
  windowKey,
  children,
}: {
  size: number;
  stroke: number;
  clock: ResetClockInfo;
  windowKey: string;
  children: ReactNode;
}) {
  const c = size / 2;
  const r = c - stroke / 2 - 2;
  const circumference = 2 * Math.PI * r;
  const tone = clock.state === "full" ? DONE_TONE : getWindowMeta(windowKey);
  return (
    <div className="relative shrink-0" style={{ width: size, height: size }}>
      <svg
        viewBox={`0 0 ${size} ${size}`}
        className="size-full -rotate-90 overflow-visible"
        aria-hidden="true"
      >
        <circle cx={c} cy={c} r={r} fill="none" stroke="var(--glass-track)" strokeWidth={stroke} />
        {clock.remainingFraction > 0 && (
          <circle
            cx={c}
            cy={c}
            r={r}
            fill="none"
            stroke={tone.color}
            strokeWidth={stroke}
            strokeLinecap="round"
            strokeDasharray={circumference}
            strokeDashoffset={circumference * (1 - clock.remainingFraction)}
            className="clock-ring-arc"
            style={{ ["--clock-ring-glow" as string]: tone.glow }}
          />
        )}
      </svg>
      <div className="pointer-events-none absolute inset-0 grid place-items-center text-center">
        {children}
      </div>
    </div>
  );
}

/** Big digits shown in the ring center. */
function CountdownDigits({ clock }: { clock: ResetClockInfo }) {
  if (clock.state === "elapsed") return <span className="text-xs text-muted">待确认</span>;
  if (clock.state === "full") {
    return (
      <div className="flex flex-col items-center gap-0.5">
        <Check className={"size-6 text-success"} strokeWidth={2.6} />
        <span className="text-[11px] font-semibold text-success">满额</span>
      </div>
    );
  }
  if (clock.state === "unknown") {
    return <span className="font-mono text-lg font-semibold text-muted">--:--</span>;
  }
  const [hh, mm, ss] = clock.hms.split(":");
  const main = clock.days > 0 ? `${clock.days}天${hh}时` : `${hh}:${mm}`;
  const sub = clock.days > 0 ? `${mm}分${ss}秒` : `${ss} 秒`;
  return (
    <div className="flex flex-col items-center leading-none">
      <span
        className={cn(
          "font-semibold tabular-nums tracking-tight text-ink",
          clock.days ? "text-[15px]" : "text-[19px]",
        )}
      >
        {main}
      </span>
      <span className={cn("mt-1 tabular-nums text-muted", "text-[10.5px]")}>{sub}</span>
    </div>
  );
}

/** Codex: single centered large clock for 1-window plans (e.g. Pro), or 2 side-by-side clocks. */
function CodexClockFace({
  windows,
  windowKeys,
  now,
}: {
  windows: QuotaWindow[];
  windowKeys: string[];
  now: number;
}) {
  if (windowKeys.length === 1) {
    const key = windowKeys[0];
    const meta = getWindowMeta(key);
    const quota = windows.find((q) => q.window === key);
    const clock = formatResetClock(quota?.resetsAt, now, key, quota?.remainingPercent);
    return (
      <div className="flex h-full min-h-[166px] flex-col items-center justify-center gap-2.5 px-2">
        <div className="flex items-center gap-1.5 text-[12px] font-medium text-secondary">
          <span
            className="size-2 rounded-full"
            style={{
              backgroundColor: meta.color,
              boxShadow: `0 0 6px ${meta.glow}`,
            }}
          />
          {meta.resetTitle}
        </div>
        <CountdownRing size={110} stroke={7} clock={clock} windowKey={key}>
          <CountdownDigits clock={clock} />
        </CountdownRing>
        <div className="text-center leading-tight">
          <p className="text-[11.5px] font-medium text-ink">{clock.resetAtLabel}</p>
          {quota && clock.state !== "elapsed" && (
            <p className="mt-0.5 text-[11px] text-muted">
              剩余 {formatPercent(quota.remainingPercent)}
            </p>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className="grid h-full grid-cols-2 divide-x divide-divider">
      {windowKeys.map((key) => {
        const meta = getWindowMeta(key);
        const quota = windows.find((q) => q.window === key);
        const clock = formatResetClock(quota?.resetsAt, now, key, quota?.remainingPercent);
        return (
          <div key={key} className="flex min-w-0 flex-col items-center justify-center gap-2 px-2">
            <div className="flex items-center gap-1.5 text-[12px] font-medium text-secondary">
              <span
                className="size-2 rounded-full"
                style={{
                  backgroundColor: meta.color,
                  boxShadow: `0 0 6px ${meta.glow}`,
                }}
              />
              {meta.resetTitle}
            </div>
            <CountdownRing size={86} stroke={6} clock={clock} windowKey={key}>
              <CountdownDigits clock={clock} />
            </CountdownRing>
            <div className="text-center leading-tight">
              <p className="text-[11px] font-medium text-ink">{clock.resetAtLabel}</p>
              {quota && clock.state !== "elapsed" && (
                <p className="mt-0.5 text-[10.5px] text-muted">
                  剩余 {formatPercent(quota.remainingPercent)}
                </p>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
}

function resetDuration(clock: ResetClockInfo) {
  if (clock.state === "elapsed") return "待确认";
  if (clock.state === "unknown") return "暂无时间";
  if (clock.state === "full") return "满额";
  const { major, majorUnit, minor, minorUnit } = countdownParts(clock.seconds);
  if (!major) return `${minor} ${minorUnit}`;
  if (!minor) return `${major} ${majorUnit}`;
  return `${major} ${majorUnit} ${minor} ${minorUnit === "分钟" ? "分" : minorUnit}`;
}

function AgyClockFace({ windows, now }: { windows: QuotaWindow[]; now: number }) {
  const weeklyLocked = isWeeklyLocked(windows, now);
  return (
    <div className="@container/face grid flex-1 grid-rows-2 divide-y divide-divider">
      {(["5h", "weekly"] as const).map((key) => {
        const quota = windows.find((q) => q.window === key);
        const locked = key === "5h" && weeklyLocked;
        const clock = formatResetClock(quota?.resetsAt, now, key, quota?.remainingPercent);
        const Icon = key === "5h" ? Clock3 : CalendarDays;
        return (
          <div
            key={key}
            className={cn("flex items-center gap-2 @min-[205px]/face:gap-4", locked && "opacity-50")}
            title={locked ? "每周额度已耗尽，5 小时窗口受周限额锁定" : clock.resetAtLabel}
          >
            <CountdownRing size={48} stroke={3.5} clock={clock} windowKey={key}>
              <Icon className="size-4 text-secondary" aria-hidden="true" />
            </CountdownRing>
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-x-2 text-[11px] text-secondary">
                <span className="font-medium">{getWindowMeta(key).short}</span>
                {locked ? (
                  <span>受周限额锁定</span>
                ) : (
                  quota &&
                  clock.state !== "elapsed" && <span>剩余 {formatPercent(quota.remainingPercent)}</span>
                )}
              </div>
              <p className="mt-1 text-[clamp(14px,8.3cqi,22px)] font-semibold leading-tight tabular-nums">
                {locked ? "受周限" : resetDuration(clock)}
              </p>
            </div>
          </div>
        );
      })}
    </div>
  );
}

function FlipQuotaCard({
  flipped,
  onToggle,
  ariaLabel,
  active,
  front,
  back,
}: {
  flipped: boolean;
  onToggle: () => void;
  ariaLabel: string;
  active?: boolean;
  front: ReactNode;
  back: ReactNode;
}) {
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      onToggle();
    }
  };

  return (
    <div className="flip-scene min-w-0">
      <article
        role="button"
        tabIndex={0}
        aria-pressed={flipped}
        aria-label={`${ariaLabel}，${flipped ? "当前显示重置倒计时，点击翻回额度视图" : "点击翻转查看重置倒计时时钟"}`}
        data-flipped={flipped}
        onClick={onToggle}
        onKeyDown={onKeyDown}
        className="flip-card text-left outline-none focus-visible:ring-2 focus-visible:ring-info"
      >
        <div
          inert={flipped}
          className={cn(
            "flip-face glass-inset flex min-w-0 flex-col gap-2 p-2.5",
            active && "quota-account-active",
          )}
        >
          {front}
        </div>
        <div
          inert={!flipped}
          className={cn(
            "flip-face flip-face-back glass-inset flex min-w-0 flex-col gap-2 p-2.5",
            active && "quota-account-active",
          )}
        >
          {back}
        </div>
      </article>
    </div>
  );
}

function AccountPanel({ name, icon, children }: { name: string; icon: ReactNode; children: ReactNode }) {
  return (
    <section className="glass-card flex min-h-[18rem] min-w-0 flex-col" aria-label={name}>
      <header className="flex items-center gap-2.5 px-4 pb-3 pt-3.5">
        {icon}
        <div className="min-w-0">
          <p className="text-[11px] text-muted">账户</p>
          <h2 className="text-[17px] font-semibold leading-tight tracking-tight text-ink">{name}</h2>
        </div>
      </header>
      <div className="glass-scroll min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 pb-4">
        <div className="flex min-h-full flex-col gap-3">{children}</div>
      </div>
    </section>
  );
}

function AccountFact({ label, title, children }: { label: string; title?: string; children: ReactNode }) {
  return (
    <div className="flex justify-between gap-2" title={title}>
      <dt className="shrink-0 text-muted">{label}</dt>
      <dd className="min-w-0 break-words text-right text-ink">{children}</dd>
    </div>
  );
}

function formatCodexWindowSummary(windowKeys: string[]): string {
  if (windowKeys.length === 1) {
    const key = windowKeys[0];
    if (key === "weekly") return "仅每周窗口（无 5 小时限制）";
    if (key === "monthly") return "仅每月窗口（无 5 小时限制）";
    return `单窗口（${getWindowMeta(key).short}）`;
  }
  return windowKeys.map((k) => getWindowMeta(k).short).join(" + ");
}

function CodexAccountPanel({
  windows,
  codexAccount,
  windowKeys,
  now,
  isRefreshing,
}: {
  windows: QuotaWindow[];
  codexAccount?: CodexAccountInfo | null;
  windowKeys: string[];
  now: number;
  isRefreshing: boolean;
}) {
  const plan = formatCodexPlanLabel(codexAccount);
  const tightest = windows.filter((q) => !isResetElapsed(q.resetsAt, now)).reduce<QuotaWindow | undefined>(
    (lowest, quota) => (!lowest || quota.remainingPercent < lowest.remainingPercent ? quota : lowest),
    undefined,
  );
  return (
    <AccountPanel name="OpenAI Codex" icon={<CodexIcon />}>
      <dl className="space-y-2 text-xs">
        <AccountFact label="订阅方案">{plan.full}</AccountFact>
        <AccountFact label="额度周期">{formatCodexWindowSummary(windowKeys)}</AccountFact>
        {codexAccount?.email && <AccountFact label="账号">{codexAccount.email}</AccountFact>}
        <AccountFact label="数据源">{windows[0]?.source === "codex-session" ? "本机会话" : windows[0]?.source ?? "暂无数据"}</AccountFact>
        <AccountFact label="刷新策略" title={AUTO_SYNC_POLICY}>
          {isRefreshing ? "同步中" : AUTO_SYNC_LABEL}
        </AccountFact>
      </dl>
      <div className="glass-inset mt-auto flex items-start gap-2 p-2.5">
        <Clock3 className="mt-0.5 size-3.5 shrink-0 text-muted" aria-hidden="true" />
        <div className="text-[11px] leading-relaxed">
          <p className="text-muted">{windowKeys.length === 1 ? "当前周期重置" : "余量最紧的窗口"}</p>
          <p className="font-medium text-ink">
            {tightest
              ? `${quotaLabel[tightest.window] ?? tightest.window} · ${formatCountdownZh(tightest.resetsAt, now, tightest.remainingPercent)}`
              : "暂无额度"}
          </p>
        </div>
      </div>
    </AccountPanel>
  );
}

export function HarnessQuotaBento({
  harness,
  quotas,
  agyAccounts,
  codexAccount,
  isRefreshing,
}: {
  harness: HarnessView;
  quotas: QuotaWindow[];
  agyAccounts: AgyAccountSnapshot[];
  codexAccount?: CodexAccountInfo | null;
  isRefreshing: boolean;
}) {
  const [codexFlipped, setCodexFlipped] = useState(false);
  const [flippedAgyIds, setFlippedAgyIds] = useState<Set<string>>(() => new Set());
  const [preferredPool, setPreferredPool] = useState("Gemini");
  const showCodex = harness !== "antigravity";
  const showAgy = harness !== "codex";
  const now = useQuotaClock(harness === "antigravity" || codexFlipped || (showAgy && flippedAgyIds.size > 0));
  const codex = quotas.filter((q) => q.tool === "codex");
  const codexWindowKeys = resolveCodexWindowKeys(codex, codexAccount?.planType);
  const codexPlan = formatCodexPlanLabel(codexAccount);
  const isProPlan = isCodexProPlan(codexAccount?.planType);
  const activeWindows = quotas.filter((q) => q.tool === "antigravity");
  const accounts = agyAccounts.map((account) => ({
    account,
    windows: account.isActive && !account.quotas.length ? activeWindows : account.quotas,
  }));

  const pools = [
    ...new Set([
      "Gemini",
      "Claude & GPT",
      ...accounts.flatMap(({ windows }) => windows.map((q) => poolName(q.group))),
    ]),
  ];
  const pool = harness === "all" || !pools.includes(preferredPool) ? "Gemini" : preferredPool;
  const faces = [
    ...(showCodex ? [codexFlipped] : []),
    ...(showAgy ? accounts.map(({ account }) => flippedAgyIds.has(account.id)) : []),
  ];
  const title = !faces.some(Boolean) ? "剩余额度" : faces.every(Boolean) ? "重置倒计时" : "额度与重置时间";
  const toggleFlip = (id: string) =>
    setFlippedAgyIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const selector = harness === "antigravity" && (
    <div className="flex flex-wrap gap-1" role="group" aria-label="模型池">
      {pools.map((name) => {
        const selected = name === pool;
        const low =
          !selected &&
          activeWindows.some(
            (quota) =>
              poolName(quota.group) === name &&
              (quota.window === "5h" || quota.window === "weekly") &&
              !isResetElapsed(quota.resetsAt, now) && quota.remainingPercent < 20,
          );
        return (
          <button
            key={name}
            type="button"
            aria-pressed={selected}
            aria-label={low ? `${name}，使用中账号余量低于 20%` : name}
            title={low ? "使用中账号余量低于 20%" : undefined}
            className="glass-pill inline-flex min-w-0 items-center gap-1.5 px-2.5 py-1 text-[11px] font-medium"
            onClick={() => setPreferredPool(name)}
          >
            <span className="truncate">{name}</span>
            {low && <span className="size-1.5 shrink-0 rounded-full bg-warning" aria-hidden="true" />}
          </button>
        );
      })}
    </div>
  );

  return (
    <div
      className={cn(
        "grid gap-3",
        harness !== "all" && "@min-[620px]/main:grid-cols-[minmax(0,2.1fr)_minmax(202px,1fr)]",
      )}
    >
      <QuotaPanel title={title} actions={selector}>
        {showCodex && (
          <FlipQuotaCard
            flipped={codexFlipped}
            onToggle={() => setCodexFlipped((v) => !v)}
            ariaLabel="Codex 额度"
            front={
              <>
                <header className="flex shrink-0 items-center gap-2 border-b border-divider pb-2">
                  <CodexIcon />
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5">
                      <h3 className="text-sm font-semibold">Codex</h3>
                      {codexPlan.badge && (
                        <span
                          className={cn(
                            "rounded-full px-1.5 py-0.5 text-[10px] font-semibold leading-none",
                            isProPlan
                              ? "bg-purple-500/15 text-purple-500"
                              : "bg-success/12 text-success",
                          )}
                        >
                          {codexPlan.badge}
                        </span>
                      )}
                    </div>
                    <p className="truncate text-[10.5px] text-muted">
                      {codexPlan.badge ? codexPlan.full : "OpenAI"} ·{" "}
                      {codex[0]?.fetchedAt ? formatDateTimeZh(codex[0].fetchedAt) + " 同步" : "待同步"}
                    </p>
                  </div>
                  <Clock3 className="ml-auto size-3.5 shrink-0 text-muted" />
                </header>
                <QuotaPair windows={codex} windowKeys={codexWindowKeys} now={now} />
              </>
            }
            back={
              <>
                <p className="text-xs font-medium">
                  Codex{codexPlan.badge ? ` (${codexPlan.badge})` : ""} · 重置倒计时
                </p>
                <CodexClockFace windows={codex} windowKeys={codexWindowKeys} now={now} />
              </>
            }
          />
        )}
        {showAgy &&
          accounts.map(({ account, windows }, index) => {
            const matching = windows.filter((quota) => poolName(quota.group) === pool);
            const showActivityNote = !account.isActive && matching.length > 0 &&
              (account.hasUnrecordedActivity || matching.some((q) => isResetElapsed(q.resetsAt, now)));
            const activityNote = "在反重力切回此账号后更新额度";
            const flipped = flippedAgyIds.has(account.id);
            const reading = agyReadingLabel(account, now);
            const sampledAt = formatDateTimeZh(account.updatedAt);
            const fromPinland = account.quotas.some((q) => q.source === "pinland");
            const detail = fromPinland ? "PINland 本地记录" : account.quotas.some((q) => q.source === "agy-prism")
              ? "反重力桌面缓存" : "上次查询";
            const readingTip = account.updatedAt
              ? `${detail} · ${sampledAt}${reading === "待更新" ? `，已超过 ${fromPinland ? 3 : 30} 分钟，可手动刷新核对` : ""}`
              : "可在设置中连接 PINland，也可手动刷新核对";
            const header = (isBack: boolean) => (
              <header className="@container/head flex shrink-0 items-center gap-2 border-b border-divider pb-2">
                <AccountIcon id={account.id} index={index} />
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5">
                    <h3
                      className="truncate text-[13px] font-semibold @min-[188px]/head:text-sm"
                      title={account.label}
                    >
                      {account.label}
                    </h3>
                    <AccountBadge active={account.isActive} />
                  </div>
                  <p className="flex items-center gap-1 text-[10.5px] text-muted">
                    <span className="truncate" title={account.boundEmail ?? undefined}>
                      {harness === "all" ? "Gemini" : account.boundEmail || "尚未绑定"}
                    </span>
                    <span className="shrink-0 whitespace-nowrap" title={readingTip}>
                      · {reading}{account.updatedAt && " " + sampledAt.replace(/^今天\s*/, "")}
                    </span>
                  </p>
                </div>
                <span
                  className="hidden shrink-0 text-muted @min-[188px]/head:block"
                  title={isBack ? "查看额度" : "查看重置倒计时"}
                >
                  {isBack ? <Gauge className="size-3.5" /> : <Clock3 className="size-3.5" />}
                </span>
              </header>
            );

            return (
              <FlipQuotaCard
                key={account.id}
                flipped={flipped}
                onToggle={() => toggleFlip(account.id)}
                ariaLabel={`${account.label} · ${pool}`}
                active={account.isActive}
                front={
                  <>
                    {header(false)}
                    {matching.length || account.isActive ? (
                      <QuotaPair windows={matching} now={now} colored />
                    ) : (
                      <div className="flex flex-1 flex-col justify-center gap-1 text-xs text-muted">
                        <p className="font-medium text-secondary">
                          暂无{windows.length ? "此模型池" : ""}快照
                        </p>
                        <p>登录该账号并同步后即可查看。</p>
                      </div>
                    )}
                    {showActivityNote && (
                      <p className="shrink-0 truncate text-[10px] text-warning" title={activityNote}>
                        {activityNote}
                      </p>
                    )}
                  </>
                }
                back={
                  <>
                    {header(true)}
                    <AgyClockFace windows={matching} now={now} />
                    {showActivityNote && (
                      <p className="shrink-0 truncate text-[10px] text-warning" title={activityNote}>
                        {activityNote}
                      </p>
                    )}
                  </>
                }
              />
            );
          })}
      </QuotaPanel>
      {harness === "codex" && (
        <CodexAccountPanel
          windows={codex}
          codexAccount={codexAccount}
          windowKeys={codexWindowKeys}
          now={now}
          isRefreshing={isRefreshing}
        />
      )}
      {harness === "antigravity" && (
        <RecoveryPanel
          accounts={agyAccounts}
          pool={pool}
          now={now}
          management={<AccountManager accounts={agyAccounts} isRefreshing={isRefreshing} />}
        />
      )}
    </div>
  );
}
