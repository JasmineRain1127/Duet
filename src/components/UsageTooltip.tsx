import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { cn, formatUsageCost, formatUsd } from "../lib/format";
import { dateLabel, modelBreakdown, modelLabel, rangeDays, tokenSource, type Metric, type TrendPoint } from "../lib/usageRange";

const number = new Intl.NumberFormat("zh-CN");
const detailedUsd = new Intl.NumberFormat("en-US", { minimumFractionDigits: 4, maximumFractionDigits: 4 });

function valueText(point: TrendPoint, metric: Metric) {
  return metric === "tokens"
    ? number.format(point.totalTokens)
    : formatUsageCost(point.totalCostUsd, point.localTokens, point.unpricedTokens, point.totalTokens);
}

function codexLabel(point: TrendPoint) {
  return tokenSource(point.officialDays, rangeDays({ from: point.date, to: point.end }), "codex");
}

type TooltipProps = {
  point: TrendPoint;
  metric: Metric;
  horizontal?: boolean;
  client?: string;
};

// Render outside the glass card's scrolling/stacking context. A fixed anchor
// keeps the tooltip still while the pointer moves inside a bar or row.
function ModelTooltip({ point, metric, horizontal, client, anchor, id }: TooltipProps & {
  anchor: HTMLButtonElement;
  id: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const rows = modelBreakdown(point.models, metric);
  const grouped = point.date !== point.end;
  const date = grouped ? dateLabel({ from: point.date, to: point.end })
    : Number(point.date.slice(5, 7)) + "月" + Number(point.date.slice(-2)) + "日";
  const cost = metric === "cost";
  const official = !cost && point.codexOfficial;
  const partial = cost && point.unpricedTokens > 0 && point.unpricedTokens < point.localTokens;
  // Per-model rounding can otherwise make the visible sum a cent off.
  const extraPrecision = cost && rows.reduce((sum, row) =>
    sum + Math.round((row.estimatedCostUsd ?? 0) * 100), 0) !== Math.round(point.totalCostUsd * 100);
  const price = (value: number) => extraPrecision && value >= 0.0001
    ? "US$" + detailedUsd.format(value) : formatUsd(value);

  useLayoutEffect(() => {
    const tooltip = ref.current!;
    const mark = anchor.querySelector<HTMLElement>("[data-bar]") ?? anchor;
    function position() {
      const rect = mark.getBoundingClientRect();
      const width = tooltip.offsetWidth;
      const height = tooltip.offsetHeight;
      const gap = 10;
      const clampX = (x: number) => Math.max(gap, Math.min(x, window.innerWidth - width - gap));
      const clampY = (y: number) => Math.max(gap, Math.min(y, window.innerHeight - height - gap));
      if (horizontal) {
        const row = anchor.getBoundingClientRect();
        const center = rect.left + rect.width / 2;
        const above = row.top - height - gap >= gap;
        const start = clampX(center - width / 2);
        tooltip.style.left = start + "px";
        tooltip.style.top = clampY(above ? row.top - height - gap : row.bottom + gap) + "px";
        tooltip.dataset.side = above ? "above" : "below";
        tooltip.style.setProperty("--tip-x", (center - start) + "px");
        return;
      }
      const left = rect.left - width - gap >= gap;
      const top = clampY(rect.top - height * .55);
      tooltip.style.left = clampX(left ? rect.left - width - gap : rect.right + gap) + "px";
      tooltip.style.top = top + "px";
      tooltip.dataset.side = left ? "left" : "right";
      tooltip.style.setProperty("--tip-y", Math.min(height - 14, Math.max(14, rect.top - top)) + "px");
    }
    position();
    window.addEventListener("resize", position);
    window.addEventListener("scroll", position, true);
    return () => {
      window.removeEventListener("resize", position);
      window.removeEventListener("scroll", position, true);
    };
  }, [anchor, horizontal, point, metric]);

  return createPortal(
    <div id={id} role="tooltip" ref={ref}
      className="chart-tooltip model-tooltip pointer-events-none fixed z-50 w-max min-w-[204px] max-w-[min(340px,90vw)] px-3 py-2 text-xs leading-[18px] tabular-nums">
      <div className="mb-1 flex justify-between gap-4 font-semibold">
        <span>{date}{client && " · " + client}</span>
        <span className="text-secondary">{cost ? "估算金额" : "Tokens"}</span>
      </div>
      {official && (
        <>
          <div className="flex justify-between gap-4 font-semibold">
            <span>{codexLabel(point)}</span><span>{number.format(point.codexTokens)}</span>
          </div>
          {point.agyTokens > 0 && (
            <>
              <div className="flex justify-between gap-4">
                <span>反重力本机</span><span>{number.format(point.agyTokens)}</span>
              </div>
              <div className="flex justify-between gap-4 font-semibold">
                <span>合计</span><span>{valueText(point, metric)}</span>
              </div>
            </>
          )}
          <div className="mt-1 flex justify-between gap-4 border-t border-edge-strong pt-1 text-secondary">
            <span>本机明细</span><span>{rows.length ? number.format(point.localTokens) : "暂无记录"}</span>
          </div>
        </>
      )}
      {rows.length ? rows.map(row => (
        <div key={row.model} className="flex items-baseline justify-between gap-4">
          <span className="min-w-0 [overflow-wrap:anywhere]">{modelLabel(row.model)}</span>
          <span className="shrink-0">{cost
            ? row.estimatedCostUsd === null ? "未计价" : price(row.estimatedCostUsd)
            : number.format(row.total)}</span>
        </div>
      )) : !official && <p className="text-muted">{point.totalTokens > 0 ? "暂无本机明细" : "暂无用量"}</p>}
      {!official && <div className="mt-1 flex justify-between gap-4 border-t border-edge-strong pt-1 font-semibold">
        <span>{partial ? "已计价合计" : "本机合计"}</span>
        <span>{extraPrecision ? price(point.totalCostUsd) : valueText(point, metric)}</span>
      </div>}
    </div>,
    document.body,
  );
}

export function UsageBar({ point, metric, horizontal, client, className, children, onSelect }: TooltipProps & {
  className: string;
  children: ReactNode;
  onSelect?: () => void;
}) {
  const [active, setActive] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  const id = useId();
  const label = [dateLabel({ from: point.date, to: point.end }), client,
    valueText(point, metric) + (metric === "tokens" ? " Tokens" : ""),
    metric === "tokens" && codexLabel(point)].filter(Boolean).join("，");
  return (
    <button ref={ref} type="button" aria-label={label} aria-describedby={active ? id : undefined}
      className={cn("group", className, active && "bg-tint")}
      data-highlighted={active || undefined}
      onPointerEnter={() => setActive(true)} onPointerLeave={() => setActive(false)}
      onFocus={() => setActive(true)} onBlur={() => setActive(false)}
      onKeyDown={event => { if (event.key === "Escape") setActive(false); }}
      onClick={onSelect && (() => { setActive(false); onSelect(); })}>
      {children}
      {active && ref.current && (
        <ModelTooltip anchor={ref.current} id={id} point={point} metric={metric} horizontal={horizontal} client={client} />
      )}
    </button>
  );
}
