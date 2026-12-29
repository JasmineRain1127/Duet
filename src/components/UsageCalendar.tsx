import { useState, type KeyboardEvent } from "react";
import { cn, formatUsageCost } from "../lib/format";
import { rangeDays, tokenSource, type DateRange, type Metric } from "../lib/usageRange";
import type { DailyToolUsage, ToolKind } from "../types";

const tokenNumber = new Intl.NumberFormat("zh-CN");
const heatColors = Array.from({ length: 6 }, (_, i) => `var(--heat-${i})`);

type ActivityMode = "daily" | "weekly";
type ActivityPeriod = { first: string; last: string; tokens: number; local: number; officialDays: number; unpriced: number; costUsd: number };

function activityPeriods(days: DailyToolUsage[], weekly: boolean, leadingDays: number): ActivityPeriod[] {
  const periods: ActivityPeriod[] = [];
  days.forEach((day, index) => {
    const column = weekly ? Math.floor((leadingDays + index) / 7) : index;
    const existing = periods[column];
    if (existing) {
      existing.last = day.date;
      existing.tokens += day.totalTokens;
      existing.local += day.localTokens;
      if (day.codexOfficial) existing.officialDays++;
      existing.costUsd += day.totalCostUsd;
      existing.unpriced += day.unpricedTokens;
    } else {
      periods.push({ first: day.date, last: day.date, tokens: day.totalTokens, local: day.localTokens,
        officialDays: day.codexOfficial ? 1 : 0, unpriced: day.unpricedTokens, costUsd: day.totalCostUsd });
    }
  });
  return periods;
}

function periodLabel(period: ActivityPeriod) {
  return period.first === period.last ? period.first : `${period.first} 至 ${period.last}`;
}

type CalendarProps = {
  harness: ToolKind | "all";
  days: DailyToolUsage[];
  metric: Metric;
  onSelect: (range: DateRange) => void;
};

function periodCost(period: ActivityPeriod) {
  const amount = formatUsageCost(period.costUsd, period.local, period.unpriced, period.tokens);
  return period.unpriced > 0 && period.unpriced < period.local ? amount + "（部分计价）" : amount;
}

function ActivityHeatmap({ days, mode, metric, harness, onSelect }: CalendarProps & { mode: ActivityMode }) {
  const weekly = mode === "weekly";
  const firstDate = days[0]?.date;
  // The ISO dates are local calendar labels. UTC keeps weekday math independent of DST.
  const leadingDays = firstDate ? (new Date(`${firstDate}T00:00:00Z`).getUTCDay() + 6) % 7 : 0;
  const periods = activityPeriods(days, weekly, leadingDays);
  const [selectedDate, setSelectedDate] = useState<string | null>(null);
  const value = (period: ActivityPeriod) => metric === "cost" ? period.costUsd : period.tokens;
  const labelFor = (period: ActivityPeriod) => metric === "cost"
    ? "本机估算 " + periodCost(period)
    : tokenNumber.format(period.tokens) + " Tokens · " +
      tokenSource(period.officialDays, rangeDays({ from: period.first, to: period.last }), harness);
  const max = Math.max(0, ...periods.map(value));
  const selected = periods.find((period) => period.first === selectedDate) ?? periods[periods.length - 1];

  if (!selected) return <p className="py-5 text-xs text-muted">暂无活动记录</p>;

  function moveFocus(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    const stride = weekly ? 1 : 7;
    const steps: Record<string, number> = { ArrowLeft: -stride, ArrowRight: stride };
    if (!weekly) {
      steps.ArrowUp = -1;
      steps.ArrowDown = 1;
    }
    const step = steps[event.key];
    if (step === undefined) return;
    event.preventDefault();
    const next = index + step;
    event.currentTarget.parentElement?.querySelector<HTMLButtonElement>(`[data-period-index="${next}"]`)?.focus();
  }

  const totalCols = weekly ? Math.max(1, periods.length) : Math.max(1, Math.ceil((days.length + leadingDays) / 7));
  const colTemplate = { gridTemplateColumns: `repeat(${totalCols}, minmax(0, 1fr))` };

  return (
    <div className="glass-inset min-w-0 p-3 sm:px-4">
      <div className="min-w-0">
        <div className={cn("grid h-4 items-end gap-[2px] @min-[900px]/main:gap-[3px] pb-1 text-[10px] leading-none text-muted", !weekly && "pl-5")} style={colTemplate} aria-hidden="true">
          {days.map((day, index) => day.date.endsWith("-01") && (
            <span key={day.date} className="overflow-visible whitespace-nowrap" style={{ gridColumn: Math.floor((index + leadingDays) / 7) + 1 }}>
              {Number(day.date.slice(5, 7))}月
            </span>
          ))}
        </div>
        <div className="flex min-w-0 items-stretch gap-1.5">
          {!weekly && (
            <div aria-hidden="true" className="grid w-3.5 shrink-0 grid-rows-7 items-center gap-[2px] @min-[900px]/main:gap-[3px] text-[9px] leading-none text-muted">
              {["一", "二", "三", "四", "五", "六", "日"].map((day) => <span key={day}>{day}</span>)}
            </div>
          )}
          <div className={cn("grid min-w-0 flex-1 grid-flow-col gap-[2px] @min-[900px]/main:gap-[3px]", weekly ? "grid-rows-1" : "grid-rows-7")}
            style={colTemplate}
            role="group" aria-label={weekly ? "每周活动热力图" : "每日活动热力图，周一至周日"}>
            {!weekly && Array.from({ length: leadingDays }, (_, index) => (
              <span key={index} aria-hidden="true" className="aspect-square w-full min-w-0" />
            ))}
            {periods.map((period, index) => {
              const intensity = value(period) > 0 ? Math.ceil(Math.sqrt(value(period) / max) * (heatColors.length - 1)) : 0;
              const label = `${periodLabel(period)} · ${labelFor(period)}`;
              const current = selected === period;
              const select = () => setSelectedDate(period.first);
              return (
                <button key={period.first} type="button" aria-label={label} aria-current={current || undefined}
                  tabIndex={current ? 0 : -1} data-period-index={index}
                  className={cn("activity-cell w-full min-w-0", weekly ? "h-5 @min-[900px]/main:h-7" : "aspect-square")}
                  style={{ backgroundColor: heatColors[intensity] }}
                  onPointerEnter={select} onFocus={select}
                  onClick={() => onSelect({ from: period.first, to: period.last })}
                  title={label}
                  onKeyDown={(event) => moveFocus(event, index)} />
              );
            })}
          </div>
        </div>
      </div>
      <div className="mt-1.5 flex flex-wrap items-center justify-between gap-x-4 gap-y-1.5 border-t border-divider pt-2 text-[11px]">
        <p className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5">
          <span className="whitespace-nowrap text-muted">{periodLabel(selected)}</span>
          <span className="whitespace-nowrap font-medium text-ink">{labelFor(selected)}</span>
          <button type="button" className="text-ink hover:underline" onClick={() => onSelect({ from: selected.first, to: selected.last })}>
            查看模型明细 ›
          </button>
        </p>
        <div className="flex items-center gap-1 text-[10px] text-muted" role="img" aria-label="用量由少到多，共六档">
          <span>少</span>
          {heatColors.map((color) => <span key={color} aria-hidden="true" className="size-2 rounded-[2px]" style={{ backgroundColor: color }} />)}
          <span>多</span>
        </div>
      </div>
    </div>
  );
}

export function UsageCalendar({ days, metric, harness, onSelect }: CalendarProps) {
  const [mode, setMode] = useState<ActivityMode>("daily");
  return (
    <section className="glass-card space-y-2.5 px-4 py-3" aria-labelledby="token-activity">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 id="token-activity" className="text-xs font-semibold text-ink">
          用量日历 <span className="ml-1 text-[11px] font-normal text-muted">近一年 · 点击日期或周查看明细</span>
        </h2>
        <div className="flex items-center gap-1.5" role="group" aria-label="活动展示方式">
          {([["daily", "每天"], ["weekly", "每周"]] as const).map(([value, label]) => (
            <button key={value} type="button" aria-pressed={mode === value} onClick={() => setMode(value)}
              className="glass-pill px-2.5 py-0.5 text-[11px] font-medium">
              {label}
            </button>
          ))}
        </div>
      </div>
      <ActivityHeatmap key={mode} days={days} mode={mode} metric={metric} harness={harness} onSelect={onSelect} />
    </section>
  );
}
