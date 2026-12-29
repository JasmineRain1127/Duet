import type { CodexProfileInfo, DailyModelUsage, DailyToolUsage, ToolKind } from "../types";

export type DateRange = { from: string; to: string };
export type Preset = "today" | "seven" | "thirty" | "custom";

const dayMs = 86_400_000;

// Date arithmetic uses the same ISO labels for either calendar.
export function localDay(date = new Date()): string {
  return [date.getFullYear(), date.getMonth() + 1, date.getDate()]
    .map((n) => String(n).padStart(2, "0")).join("-");
}

export function usageDay(date: Date, utc: boolean): string {
  return utc ? date.toISOString().slice(0, 10) : localDay(date);
}

export function nextMidnight(now: Date, utc: boolean): number {
  return utc
    ? Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate() + 1)
    : new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1).getTime();
}

export function shiftDay(date: string, days: number): string {
  return new Date(Date.parse(date) + days * dayMs).toISOString().slice(0, 10);
}

export function presetRange(preset: Exclude<Preset, "custom">, today: string): DateRange {
  const offset = { today: 0, seven: 6, thirty: 29 }[preset];
  return { from: shiftDay(today, -offset), to: today };
}

export function rangeError({ from, to }: DateRange, today: string): string | null {
  for (const date of [from, to]) {
    if (!/^\d{4}-\d{2}-\d{2}$/.test(date) || !Number.isFinite(Date.parse(date)) || shiftDay(date, 0) !== date) {
      return "请选择完整的起止日期";
    }
  }
  if (from > to) return "开始日期不能晚于结束日期";
  if (to > today) return "结束日期不能晚于今天";
  return null;
}

export function dateLabel({ from, to }: DateRange) {
  return from === to ? from : `${from} 至 ${to}`;
}

export function rangeDays({ from, to }: DateRange) {
  return (Date.parse(to) - Date.parse(from)) / dayMs + 1;
}

export function rangeTitle({ from, to }: DateRange) {
  const [year, month, day] = from.split("-").map(Number);
  const [endYear, endMonth, endDay] = to.split("-").map(Number);
  const start = `${year}年${month}月${day}日`;
  if (from === to) return start;
  const y = year !== endYear ? `${endYear}年` : "";
  const m = year !== endYear || month !== endMonth ? `${endMonth}月` : "";
  return `${start} – ${y}${m}${endDay}日`;
}

// The calendar displays Monday first. Construct dates from the same ISO
// labels as the report, including when the month spans a clock change.
export function calendarMonth(month: string) {
  const first = month + "-01";
  const next = shiftDay(first, 31).slice(0, 7);
  const last = shiftDay(next + "-01", -1);
  return {
    previous: shiftDay(first, -1).slice(0, 7),
    next,
    leading: (new Date(first).getUTCDay() + 6) % 7,
    dates: Array.from({ length: Number(last.slice(-2)) }, (_, i) => shiftDay(first, i)),
  };
}

export type TrendPoint = DailyToolUsage & { end: string; models: DailyModelUsage[]; officialDays: number };
export type Metric = "cost" | "tokens";

type Coverage = Pick<CodexProfileInfo, "firstDate" | "through">;

// Profile dates are calendar labels. Only local requests change with the timezone.
export function officialDayCount(range: DateRange, profile?: Coverage | null) {
  if (!profile) return 0;
  const from = range.from < profile.firstDate ? profile.firstDate : range.from;
  const to = range.to > profile.through ? profile.through : range.to;
  return to < from ? 0 : rangeDays({ from, to });
}

export function tokenSource(officialDays: number, days: number, harness: ToolKind | "all") {
  if (!officialDays || harness === "antigravity") return "本机记录";
  const codex = officialDays === days ? "Codex 官方" : "Codex 官方与本机";
  return harness === "all" ? codex + " · 反重力本机" : codex;
}

export function pointForTool(day: TrendPoint, tool: ToolKind): TrendPoint {
  const codex = tool === "codex";
  const models = day.models.filter(row => row.tool === tool);
  return {
    ...day, models,
    codexOfficial: codex && day.codexOfficial, officialDays: codex ? day.officialDays : 0,
    codexTokens: codex ? day.codexTokens : 0, agyTokens: codex ? 0 : day.agyTokens,
    codexCostUsd: codex ? day.codexCostUsd : 0, agyCostUsd: codex ? 0 : day.agyCostUsd,
    totalTokens: codex ? day.codexTokens : day.agyTokens,
    totalCostUsd: codex ? day.codexCostUsd : day.agyCostUsd,
    localTokens: models.reduce((sum, row) => sum + row.total, 0),
    unpricedTokens: models.reduce((sum, row) => sum + (row.estimatedCostUsd === null ? row.total : 0), 0),
  };
}

type ModelTotal = Omit<DailyModelUsage, "tool">;

export function modelOrder(metric: Metric) {
  return (a: ModelTotal, b: ModelTotal) =>
    (metric === "cost" ? (b.estimatedCostUsd ?? -1) - (a.estimatedCostUsd ?? -1) : 0)
    || b.total - a.total || a.model.localeCompare(b.model);
}

// A column can cover multiple dates, and both clients can use the same model.
export function modelBreakdown(rows: DailyModelUsage[], metric: Metric) {
  const models = new Map<string, ModelTotal>();
  for (const { model, total, estimatedCostUsd } of rows) {
    const entry = models.get(model) ?? { model, total: 0, estimatedCostUsd: null };
    entry.total += total;
    if (estimatedCostUsd !== null) entry.estimatedCostUsd = (entry.estimatedCostUsd ?? 0) + estimatedCostUsd;
    models.set(model, entry);
  }
  return [...models.values()].sort(modelOrder(metric));
}

export function modelLabel(model: string) {
  return model === "agy-checkpoint" ? "上下文压缩（模型未知）" : model;
}

// The wider custom chart labels the start of each group, including a partial
// last week. Reduce labels when the window is narrow, without losing any bars.
export function trendTicks(bars: TrendPoint[], customWidth?: number) {
  const longRange = bars.length > 0 && Date.parse(bars[bars.length - 1].end) - Date.parse(bars[0].date) >= 365 * dayMs;
  const labelWidth = longRange ? 58 : 39;
  const minStep = Math.ceil(labelWidth * bars.length / Math.max(1, customWidth ?? 1));
  const limit = customWidth === undefined
    ? (bars.length <= 7 ? 7 : 5)
    : Math.max(2, 1 + Math.floor((bars.length - 1) / minStep));
  const count = Math.min(bars.length, limit);
  return Array.from({ length: count }, (_, i) => {
    const index = Math.round(i * (bars.length - 1) / Math.max(1, count - 1));
    const date = customWidth === undefined && i === count - 1 ? bars[index].end : bars[index].date;
    const label = longRange ? date.slice(2, customWidth === undefined ? 7 : undefined) : date.slice(5);
    return { index, label: label.replace(/-/g, "/") };
  });
}

export function trendScale(max: number) {
  if (max <= 0) return 0;
  const magnitude = 10 ** Math.floor(Math.log10(max / 3));
  const step = [1, 1.5, 2, 2.5, 3, 4, 5, 6, 7, 8, 9, 10].find(n => n * magnitude * 3 >= max) ?? 10;
  return 3 * step * magnitude;
}

// Keep short periods daily. Wider buckets bound the number of buttons even
// if the selected dates extend well beyond the available records.
export function trendPoints(days: DailyToolUsage[], { from, to }: DateRange, profile?: Coverage | null): TrendPoint[] {
  const start = Date.parse(from);
  const count = rangeDays({ from, to });
  const stride = count <= 30 ? 1 : 7 * Math.ceil(count / (7 * 45));
  const points = Array.from({ length: Math.ceil(count / stride) }, (_, i) => ({
    date: shiftDay(from, i * stride), models: [] as DailyModelUsage[],
    end: shiftDay(from, Math.min(count, (i + 1) * stride) - 1),
    totalTokens: 0, localTokens: 0, codexOfficial: false, officialDays: 0, agyTokens: 0, codexTokens: 0, unpricedTokens: 0,
    totalCostUsd: 0, agyCostUsd: 0, codexCostUsd: 0,
  }));
  for (const day of days) {
    if (day.date < from || day.date > to) continue;
    const bucket = points[Math.floor((Date.parse(day.date) - start) / dayMs / stride)];
    if (day.models) bucket.models.push(...day.models);
    bucket.totalTokens += day.totalTokens;
    bucket.localTokens += day.localTokens ?? day.totalTokens;
    if (day.codexOfficial) bucket.officialDays++;
    bucket.agyTokens += day.agyTokens;
    bucket.codexTokens += day.codexTokens;
    bucket.unpricedTokens += day.unpricedTokens;
    bucket.totalCostUsd += day.totalCostUsd;
    bucket.agyCostUsd += day.agyCostUsd;
    bucket.codexCostUsd += day.codexCostUsd;
  }
  for (const point of points) {
    // Empty dates can be omitted from the compact range report.
    if (profile) point.officialDays = officialDayCount({ from: point.date, to: point.end }, profile);
    point.codexOfficial = point.officialDays > 0;
  }
  return points;
}
