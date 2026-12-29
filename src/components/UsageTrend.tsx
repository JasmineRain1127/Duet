import { useLayoutEffect, useRef, useState } from "react";
import { cn, formatTokens, formatUsageCost } from "../lib/format";
import { type Metric, pointForTool, rangeDays, trendPoints, trendScale, trendTicks, type DateRange, type TrendPoint } from "../lib/usageRange";
import type { UsageReport } from "../types";
import { UsageBar } from "./UsageTooltip";

export function MetricSwitch({ value, onChange, compact = false }: {
  value: Metric;
  onChange: (metric: Metric) => void;
  compact?: boolean;
}) {
  return (
    <div className={cn("flex shrink-0 items-center", compact ? "gap-1" : "rounded-full border border-edge bg-tint p-px")}
      role="group" aria-label="用量指标">
      {(["cost", "tokens"] as const).map(id => (
        <button key={id} type="button" aria-pressed={value === id} onClick={() => onChange(id)}
          className={cn("glass-pill px-2.5 py-0.5 font-medium", compact
            ? "text-[10.5px]" : "min-w-[49px] text-[11.5px] leading-4 aria-[pressed=false]:border-transparent aria-[pressed=false]:bg-transparent")}>
          {id === "cost" ? "金额" : "Tokens"}
        </button>
      ))}
    </div>
  );
}

function Legend() {
  return (
    <span className="flex items-center gap-1.5 text-[10.5px] font-medium text-secondary">
      <span className="trend-codex size-2 rounded-full" />Codex
      <span className="trend-agy ml-2 size-2 rounded-full" />Antigravity
    </span>
  );
}

const axisNumber = new Intl.NumberFormat("en-US", { maximumSignificantDigits: 3 });

function axisLabel(value: number, metric: Metric) {
  if (!value) return "0";
  if (metric === "cost") return value < 0.01 ? "<$0.01" : "$" + axisNumber.format(value);
  for (const [scale, suffix] of [[1e9, "B"], [1e6, "M"], [1e3, "K"]] as const) {
    if (value >= scale) return axisNumber.format(value / scale) + suffix;
  }
  return String(Math.round(value));
}

function RowChart({ bars, combined, metric, onSelect }: {
  bars: TrendPoint[];
  combined: boolean;
  metric: Metric;
  onSelect: (range: DateRange) => void;
}) {
  const cost = metric === "cost";
  const single = bars.length === 1;
  const rows = single ? (["codex", "antigravity"] as const).map(tool => {
    const point = pointForTool(bars[0], tool);
    return { label: tool === "codex" ? "Codex" : "Antigravity", point, share: tool === "codex" ? 0 : 1 };
  }) : bars.map(day => ({
    label: day.date.slice(5).replace("-", "/"), point: day,
    share: cost ? day.agyCostUsd / (day.totalCostUsd || 1) : day.agyTokens / (day.totalTokens || 1),
  }));
  const max = Math.max(...rows.map(r => cost ? r.point.totalCostUsd : r.point.totalTokens)) || 1;

  return (
    <div className="flex h-full min-h-[146px] flex-col">
      <div className="flex items-center justify-between text-xs font-semibold text-secondary">
        {single ? "按客户端" : "每日明细"}
        {!single && combined && <Legend />}
      </div>
      <div className="mt-2 grid flex-1 auto-rows-fr divide-y divide-divider">
        {rows.map(({ label, point, share }) => {
          const { totalTokens: tokens, unpricedTokens: missing, totalCostUsd: amount } = point;
          const value = cost ? amount : tokens;
          return (
            <UsageBar horizontal key={label} metric={metric} point={point} client={single ? label : undefined}
              className="flex items-center gap-2 rounded text-left text-xs font-medium text-secondary"
              onSelect={single ? undefined : () => onSelect({ from: point.date, to: point.date })}>
              <span className={single ? "w-18" : "w-11"}>{label}</span>
              <span data-bar className="flex min-w-0 flex-1">
                <span className={cn("flex h-3 overflow-hidden rounded", !combined && "trend-silver")}
                  style={{ width: `${95 * value / max}%`, minWidth: value ? 2 : 0 }}>
                  {combined && <><span className="trend-codex" style={{ flex: 1 - share }} /><span className="trend-agy" style={{ flex: share }} /></>}
                </span>
              </span>
              <span className="min-w-[84px] text-right font-semibold text-ink">
                {cost ? formatUsageCost(amount, point.localTokens, missing, tokens) : formatTokens(tokens)}
              </span>
            </UsageBar>
          );
        })}
      </div>
    </div>
  );
}

type TrendProps = {
  report: UsageReport;
  range: DateRange;
  combined: boolean;
  custom: boolean;
  metric: Metric;
  onMetricChange: (metric: Metric) => void;
  onSelect: (range: DateRange) => void;
};

export function UsageTrend(props: TrendProps) {
  const { report, range, custom, combined, metric, onSelect } = props;
  const bars = trendPoints(report.daily, range, report.codexProfile);
  if (custom && bars.length <= 4) {
    return <RowChart bars={bars} combined={combined} metric={metric} onSelect={onSelect} />;
  }
  return <Columns {...props} bars={bars} />;
}

function Columns({ bars, combined, custom, metric, onMetricChange, onSelect }: TrendProps & { bars: TrendPoint[] }) {
  const plot = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    if (!custom) return;
    const node = plot.current!;
    const measure = () => setWidth(node.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [custom]);

  const ticks = new Map(trendTicks(bars, custom ? width : undefined).map(tick => [tick.index, tick.label]));
  const center = (index: number) => `${(index + 0.5) * 100 / bars.length}%`;
  const totals = bars.map(bar => metric === "cost" ? bar.totalCostUsd : bar.totalTokens);
  const max = Math.max(...totals);
  const scale = custom ? trendScale(max) : max;
  const days = (bar: TrendPoint) => rangeDays({ from: bar.date, to: bar.end });
  const stride = days(bars[0]);
  const last = days(bars[bars.length - 1]);
  const plotWidth = custom ? Math.max(318, bars.length * 72 + 39) : Math.max(308, bars.length * 44);

  return (
    <div className="mx-auto pb-5" style={{ maxWidth: plotWidth }}>
      <div className={cn("flex flex-wrap items-center justify-between gap-1 text-muted", custom ? "mb-4" : "mb-2")}>
        <span className={custom ? "text-xs font-semibold text-secondary" : "text-[11px] font-medium"}>
          {stride === 1 ? "每日趋势" : `每 ${stride} 天汇总`}
          {last !== stride && (
            <span className="ml-3 border-l border-divider pl-3 text-[10.5px] font-normal text-muted">最后一组为 {last} 天</span>
          )}
        </span>
        {combined && <Legend />}
        {!custom && <MetricSwitch value={metric} onChange={onMetricChange} compact />}
      </div>
      <div ref={plot} className={cn("relative", custom ? "ml-[39px] h-[93px]" : "h-[62px]")}>
        {(custom && scale ? [0, 1 / 3, 2 / 3, 1] : [0, 0.5, 1]).map(fraction => (
          <div key={fraction} aria-hidden="true" style={{ bottom: `${fraction * 100}%` }}
            className={cn("pointer-events-none absolute inset-x-0 border-t", fraction ? "border-dashed border-divider" : "border-edge-strong")}>
            {custom && (scale > 0 || fraction === 0) && (
              <span className="absolute right-full -translate-y-1/2 pr-1.5 text-[10px] whitespace-nowrap text-muted">
                {axisLabel(fraction * scale, metric)}
              </span>
            )}
          </div>
        ))}
        <div role="group" aria-label="用量趋势，点击查看明细" className="mx-auto flex h-full items-start justify-center">
          {bars.map((bar, index) => {
            const value = totals[index];
            const agy = metric === "cost" ? bar.agyCostUsd : bar.agyTokens;
            const share = value > 0 ? Math.min(1, agy / value) : 0;
            return (
              <UsageBar key={bar.date} point={bar} metric={metric}
                className="flex h-[calc(100%+20px)] min-w-0 flex-1 items-end justify-center rounded-sm pb-5"
                onSelect={() => onSelect({ from: bar.date, to: bar.end })}>
                <span data-bar className={cn("flex w-[72.73%] flex-col overflow-hidden rounded-t-[4px]", custom ? "max-w-[52px]" : "max-w-8",
                  value ? "min-h-[2px]" : "h-px bg-track", value > 0 && !combined && "trend-silver")}
                  style={value ? { height: `${value * 100 / scale}%` } : undefined}>
                  {combined && value > 0 && (
                    <>
                      <span className="trend-agy" style={{ flex: share }} />
                      <span className="trend-codex" style={{ flex: 1 - share }} />
                    </>
                  )}
                </span>
                {ticks.has(index) && (
                  <span aria-hidden="true" className="pointer-events-none absolute top-full mt-1.5 -translate-x-1/2 text-[10.5px] leading-[13px] whitespace-nowrap text-muted group-data-highlighted:font-semibold group-data-highlighted:text-ink"
                    style={{ left: `clamp(15px, ${center(index)}, 100% - 15px)` }}>{ticks.get(index)}</span>
                )}
              </UsageBar>
            );
          })}
        </div>
      </div>
    </div>
  );
}
