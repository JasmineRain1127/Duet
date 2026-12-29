import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, RefreshCw } from "lucide-react";
import { fetchUsageReport, refreshPrices } from "../lib/api";
import { cn, formatDateTimeZh, formatTokens, formatUsageCost, formatUsd, formatUsdRate } from "../lib/format";
import { dateLabel, localDay, nextMidnight, presetRange, rangeDays, rangeError, usageDay, modelLabel, modelOrder, officialDayCount, tokenSource } from "../lib/usageRange";
import type { DateRange, Metric, Preset } from "../lib/usageRange";
import type { ModelUsageRow, ToolKind, UsageReport, UsageSummary } from "../types";
import { UsageRangePicker } from "./UsageRangePicker";
import { MetricSwitch, UsageTrend } from "./UsageTrend";
import { UsageCalendar } from "./UsageCalendar";

const tokenNumber = new Intl.NumberFormat("zh-CN");
const presets = [
  ["today", "今天"], ["seven", "近 7 天"], ["thirty", "近 30 天"],
] as const;

function useToday(utc: boolean) {
  const [clock, setClock] = useState(() => new Date());
  useEffect(() => {
    const update = () => setClock(new Date());
    const timer = window.setTimeout(update, Math.max(0, nextMidnight(clock, utc) - Date.now()) + 100);
    window.addEventListener("focus", update);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("focus", update);
    };
  }, [clock, utc]);
  return usageDay(clock, utc);
}

export function UsageOverview({ usage, harness, refreshedAt }: {
  usage: UsageSummary;
  harness: ToolKind | "all";
  refreshedAt: string;
}) {
  const [utc, setUtc] = useState(false);
  const today = useToday(utc);
  const [preset, setPreset] = useState<Preset>("thirty");
  const [custom, setCustom] = useState(() => presetRange("thirty", today));
  const [metric, setMetric] = useState<Metric>("cost");
  const isCustom = preset === "custom";
  const range = isCustom ? custom : presetRange(preset, today);
  const error = rangeError(range, today);
  const header = useRef<HTMLDivElement>(null);
  const client = useQueryClient();
  const priceKey = ["usage-prices", localDay()];
  const prices = useQuery({
    queryKey: priceKey,
    queryFn: () => refreshPrices(),
    staleTime: 15 * 60_000,
    refetchOnWindowFocus: true,
    refetchInterval: (query) => query.state.data?.failed ? 15 * 60_000 : false,
  });
  const refresh = useMutation({
    mutationFn: () => refreshPrices(true),
    onSuccess: (status) => client.setQueryData(priceKey, status),
  });
  const priceDate = prices.data?.updatedAt;
  const priceFailed = prices.isError || prices.data?.failed || refresh.isError;
  const busy = prices.isFetching || refresh.isPending;
  const report = useQuery({
    queryKey: ["usage-report", harness, range.from, range.to, utc, today, refreshedAt, priceDate ?? null],
    queryFn: () => fetchUsageReport(harness, range, utc),
    networkMode: "always",
    enabled: !error,
    staleTime: Infinity,
    gcTime: 30_000,
    // Keep the chart in place during a background update, never across filters.
    placeholderData: (previous, query) => {
      const key = query?.queryKey;
      return key?.[1] === harness && key[2] === range.from && key[3] === range.to && key[4] === utc && key[5] === today ? previous : undefined;
    },
  });

  function selectRange(value: DateRange) {
    setCustom(value);
    setPreset("custom");
    header.current?.scrollIntoView({ block: "start", behavior: "smooth" });
  }

  return (
    <>
      <div ref={header} className="flex scroll-mt-3 flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2.5">
          <h2 className="text-sm font-semibold">用量统计</h2>
          <label className="relative flex items-center text-[11px] text-muted" title="本地时间按本机精确请求日志统计（Token 与费用完全同口径）；切换到 UTC 可与 Codex 个人资料页逐日对账。">
            <select aria-label="用量统计时区" className="glass-pill cursor-pointer appearance-none py-1 pr-6 pl-2.5"
              value={utc ? "utc" : "local"} onChange={event => {
                const useUtc = event.target.value === "utc";
                const limit = usageDay(new Date(), useUtc);
                setCustom(({ from, to }) => ({ from: from > limit ? limit : from, to: to > limit ? limit : to }));
                setUtc(useUtc);
              }}>
              <option value="local">本地时间</option>
              <option value="utc">UTC</option>
            </select>
            <ChevronDown className="pointer-events-none absolute right-2 size-3" aria-hidden="true" />
          </label>
        </div>
        <div className="flex items-center gap-2 text-[11px] text-muted"
          title="每天自动获取 Models.dev 公开价表。Codex 已按 Fast（priority，2×）与 >272K 长上下文阶梯倍率估算，仅供参考。">
          <span role="status" className={cn(priceFailed && "text-warning")}>
            {priceFailed ? "更新失败 · " : ""}
            {priceDate ? `Models.dev · ${formatDateTimeZh(priceDate)} 更新` : "使用内置价表"}
          </span>
          <button type="button" className="glass-pill flex items-center gap-1.5 px-2.5 py-1 font-medium"
            disabled={busy} onClick={() => refresh.mutate()}>
            <RefreshCw aria-hidden="true" className={cn("size-3", busy && "animate-spin")} />
            {busy ? "查询中" : "更新价格"}
          </button>
        </div>
      </div>

      <section className={cn("glass-card px-5", isCustom ? "space-y-3 pt-3 pb-4" : "space-y-2.5 py-2.5")} aria-label="用量与费用查询">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="用量日期范围">
            {presets.map(([value, label]) => (
              <button key={value} type="button" aria-pressed={preset === value}
                onClick={() => setPreset(value)} className="glass-pill px-3 py-1 text-xs font-medium @max-[710px]/main:px-2">
                {label}
              </button>
            ))}
            <UsageRangePicker range={range} today={today} active={isCustom} onApply={selectRange} />
            {isCustom && <span className="ml-1.5 text-[11.5px] whitespace-nowrap text-muted">共 {rangeDays(range)} 天</span>}
          </div>
          {isCustom ? (
            <MetricSwitch value={metric} onChange={setMetric} />
          ) : (
            <span className="text-[11px] tabular-nums text-muted">{dateLabel(range)}</span>
          )}
        </div>
        {error ? <p role="alert" className="py-3 text-xs text-warning">{error}</p>
          : report.data ? <UsageTotals report={report.data} range={range} harness={harness} custom={isCustom}
              metric={metric} onMetricChange={setMetric} onSelect={selectRange} />
          : report.isError ? (
            <p role="alert" className="py-3 text-xs text-warning">
              无法读取用量 <button type="button" className="underline" onClick={() => void report.refetch()}>重试</button>
            </p>
          ) : <p className="py-3 text-xs text-muted">正在汇总用量…</p>}
      </section>

      {!error && report.data && (
        <section className="glass-card space-y-2.5 px-4 py-3" aria-labelledby="usage-models">
          <div className="flex items-center justify-between gap-2">
            <h3 id="usage-models" className="text-xs font-semibold text-ink" title="按这台设备上记录的请求汇总，可能与 Codex 个人资料页不同">
              分模型明细 <span className="ml-1 text-[11px] font-normal text-muted">仅本机记录</span>
            </h3>
            <span className="text-[11px] tabular-nums text-muted">{dateLabel(range)}</span>
          </div>
          <ModelTable usage={report.data} metric={metric} combined={harness === "all"} />
        </section>
      )}
      <UsageCalendar harness={harness} days={utc ? report.data?.utcCalendar ?? [] : usage.daily} onSelect={selectRange} metric={metric} />
    </>
  );
}

function UsageTotals({ report, range, harness, custom, metric, onMetricChange, onSelect }: {
  report: UsageReport;
  range: DateRange;
  harness: ToolKind | "all";
  custom: boolean;
  metric: Metric;
  onMetricChange: (metric: Metric) => void;
  onSelect: (range: DateRange) => void;
}) {
  const { totalTokens, localTokens, unpricedTokens, totalCostUsd, codexProfile } = report;
  const combined = harness === "all";
  const cost = metric === "cost";
  const single = range.from === range.to;
  const days = rangeDays(range);
  const short = days <= 7;
  const partial = unpricedTokens > 0 && unpricedTokens < localTokens;
  const officialDays = officialDayCount(range, codexProfile);
  const source = tokenSource(officialDays, days, harness);
  const coverage = codexProfile
    ? `Codex 个人资料页覆盖 ${codexProfile.firstDate} 至 ${codexProfile.through}，${formatDateTimeZh(codexProfile.fetchedAt)} 同步。其余日期使用本机记录。`
    : "仅统计本机记录";
  const mixed = !cost && codexProfile && officialDays > 0 && officialDays < days;
  const note = mixed && range.from >= codexProfile.firstDate
    ? `官方至 ${codexProfile.through.slice(5).replace("-", "/")}，之后用本机`
    : "官方日期范围外用本机";
  const totals = cn("font-semibold tracking-tight text-ink whitespace-nowrap",
    custom ? "text-[25.5px] leading-8" : "mt-1.5 text-[clamp(20px,3.1cqw,26px)]");


  return (
    <div className={cn(
      "grid items-center gap-y-4 border-t border-divider",
      custom ? "pt-3.5 @min-[620px]/main:grid-cols-[206px_minmax(0,1fr)]"
        : short
          ? "pt-2 @min-[620px]/main:grid-cols-2 @min-[800px]/main:grid-cols-[54.5%_1fr]"
          : "pt-2 @min-[620px]/main:grid-cols-[minmax(304px,43%)_1fr]",
    )}>
      <dl className={cn("min-w-0 pl-1.5 text-xs text-muted",
        custom ? "@min-[620px]/main:pr-6" : "@min-[800px]/main:pl-2")}>
        <dt className="font-medium">{cost ? partial ? "估算费用 · 部分计价" : "估算费用" : "Tokens 合计"}</dt>
        <dd className={totals} title={cost ? "按每条请求和当前单价估算，实际费用以账单为准" : tokenNumber.format(totalTokens)}>
          {cost ? formatUsageCost(totalCostUsd, localTokens, unpricedTokens, totalTokens) : formatTokens(totalTokens)}
        </dd>
        {cost ? (
          <dd className="mt-1 text-[11px] text-balance">{!localTokens && totalTokens ? "暂无本机明细" :
            unpricedTokens ? "仅本机 · 未计价模型不计入合计" : "按本机请求和当前单价估算"}</dd>
        ) : (
          <dd className="mt-1 text-[11px] leading-4 text-muted" title={coverage}>
            {mixed ? <>{combined && "Codex "}{note}{combined && <span className="block">反重力用本机记录</span>}</> : source}
          </dd>
        )}
      </dl>
      <div className={cn("min-w-0", custom ? "@min-[620px]/main:border-l @min-[620px]/main:border-divider @min-[620px]/main:pl-6" : [
        "@min-[620px]/main:border-l @min-[620px]/main:border-divider @min-[620px]/main:pl-4",
        short ? "@min-[800px]/main:pl-12" : "@min-[800px]/main:pl-8",
      ])}>
        {single && !(custom && combined) ? (
          <div className="py-2">
            <div className="mb-2 flex items-center justify-between gap-2 text-[11px] text-muted">
              {cost ? "本机费用明细" : "本机请求明细"}
              {!custom && <MetricSwitch value={metric} onChange={onMetricChange} compact />}
            </div>
            <dl className="flex flex-wrap justify-between gap-x-3 gap-y-2">
              {(cost ? costColumns : tokenColumns).map(([key, name]) => {
                const count = report.byModel.reduce((sum, row) => sum + (row[key] ?? 0), 0);
                return (
                  <div key={key} className="text-right">
                    <dt className="text-[11px] text-muted">{name}</dt>
                    <dd className="mt-1 text-sm font-semibold" title={cost ? undefined : tokenNumber.format(count)}>
                      {!localTokens ? "—" : cost ? formatUsageCost(count, localTokens, unpricedTokens) : formatTokens(count)}
                    </dd>
                  </div>
                );
              })}
            </dl>
          </div>
        ) : (
          <UsageTrend report={report} range={range} combined={combined} custom={custom} metric={metric}
            onMetricChange={onMetricChange} onSelect={onSelect} />
        )}
      </div>
    </div>
  );
}

const tokenColumns = [["input", "输入"], ["cachedInput", "缓存输入"], ["output", "输出"], ["reasoning", "思考"]] as const;
const costColumns = [["inputCostUsd", "非缓存输入费用"], ["cachedInputCostUsd", "缓存输入费用"], ["outputCostUsd", "输出费用"]] as const;
const modelCosts = ["estimatedCostUsd", "inputCostUsd", "cachedInputCostUsd", "outputCostUsd"] as const;

function ModelCostCell({ row }: { row: ModelUsageRow }) {
  if (row.estimatedCostUsd === null) {
    return (
      <td className="px-2.5 py-2 text-right">
        <span title="价表未收录该模型的完整单价，费用合计不包含这部分用量" className="rounded-full border border-edge bg-tint px-2 py-0.5 text-[11px] text-muted">未计价</span>
      </td>
    );
  }

  const amount = formatUsd(row.estimatedCostUsd);
  const costs = [
    { label: "未命中输入", cost: row.inputCostUsd, rate: row.pricing?.inputPerMillion },
    { label: "缓存输入", cost: row.cachedInputCostUsd, rate: row.pricing?.cachedInputPerMillion },
    { label: "输出", cost: row.outputCostUsd, rate: row.pricing?.outputPerMillion },
  ];
  return (
    <td className="px-2.5 py-2 text-right tabular-nums align-top">
      <details className="group">
        <summary title="查看费用拆分与单价" aria-label={`${amount}，查看 ${row.model} 费用拆分与单价`}
          className="inline-flex cursor-pointer list-none items-center gap-1 rounded-sm font-semibold text-ink [&::-webkit-details-marker]:hidden">
          {amount}<ChevronDown className="size-3 text-muted group-open:rotate-180" aria-hidden="true" />
        </summary>
        <div className="glass-inset mt-1.5 px-2 py-1.5 text-[11px]">
          <p className="mb-1 text-muted">{row.onlinePrice ? "Models.dev" : "内置价表"} · 费用 / 每百万 Tokens 单价</p>
          <dl className="space-y-0.5">
            {costs.map(({ label, cost, rate }) => (
              <div key={label} className="grid grid-cols-[1fr_auto_auto] gap-2">
                <dt className="text-left text-muted">{label}</dt>
                <dd className="text-secondary">{cost === null ? "—" : formatUsd(cost)}</dd>
                <dd className="min-w-9 text-muted">{rate === undefined ? "—" : formatUsdRate(rate)}</dd>
              </div>
            ))}
          </dl>
        </div>
      </details>
    </td>
  );
}

function ModelTable({ usage, combined, metric }: { usage: UsageReport; combined: boolean; metric: Metric }) {
  const cost = metric === "cost";
  const columns = cost ? costColumns : tokenColumns;
  const models = new Map<string, { row: ModelUsageRow; tools: Set<ToolKind> }>();
  for (const row of usage.byModel) {
    const entry = models.get(row.model);
    if (entry) {
      entry.row.input += row.input;
      entry.row.cachedInput += row.cachedInput;
      entry.row.output += row.output;
      entry.row.reasoning += row.reasoning;
      entry.row.total += row.total;
      for (const field of modelCosts) {
        const value = row[field];
        if (value !== null) entry.row[field] = (entry.row[field] ?? 0) + value;
      }
      entry.row.pricing ??= row.pricing;
      entry.tools.add(row.tool);
    } else {
      models.set(row.model, { row: { ...row }, tools: new Set([row.tool]) });
    }
  }
  const compare = modelOrder(metric);
  const sorted = [...models.values()].sort((a, b) => compare(a.row, b.row));

  if (!sorted.length) return <p className="py-5 text-xs text-muted">所选日期没有本机请求明细</p>;
  return (
    <div className="glass-inset glass-scroll overflow-x-auto">
      <table className="w-full whitespace-nowrap text-left text-xs">
        <thead className="text-muted">
          <tr>
            <th scope="col" className="px-2.5 py-2.5 font-medium">基础模型</th>
            {combined && <th scope="col" className="px-2.5 py-2.5 font-medium">来源</th>}
            {columns.map(([, label]) => (
              <th key={label} scope="col" className="px-2.5 py-2.5 text-right font-medium">{label}</th>
            ))}
            <th scope="col" className="px-2.5 py-2.5 text-right font-medium">{cost ? "估算花销" : "Tokens 合计"}</th>
          </tr>
        </thead>
        <tbody className="divide-y divide-divider border-t border-divider">
          {sorted.map(({ row, tools }) => (
            <tr key={row.model} className="hover:bg-tint">
              <th scope="row" className="px-2.5 py-2 font-medium text-ink">
                {modelLabel(row.model)}
              </th>
              {combined && <td className="px-2.5 py-2 text-muted">{[...tools].map((tool) => tool === "codex" ? "Codex" : "Antigravity").join(" · ")}</td>}
              {columns.map(([key]) => {
                const value = row[key];
                return (
                  <td key={key} className="px-2.5 py-2 text-right tabular-nums text-secondary"
                    title={!cost && value !== null ? tokenNumber.format(value) : undefined}>
                    {value === null ? "—" : cost ? formatUsd(value) : formatTokens(value)}
                  </td>
                );
              })}
              {cost ? <ModelCostCell row={row} /> : (
                <td title={tokenNumber.format(row.total)} className="px-2.5 py-2 text-right font-semibold text-ink tabular-nums">
                  {formatTokens(row.total)}
                </td>
              )}
            </tr>
          ))}
        </tbody>
        <tfoot className="border-t border-edge-strong bg-tint text-ink">
          <tr>
            <th scope="row" colSpan={columns.length + (combined ? 2 : 1)} className="px-2.5 py-2.5 font-semibold">
              {cost && usage.unpricedTokens > 0 && usage.unpricedTokens < usage.localTokens ? "已计价合计" : "本机合计"}
            </th>
            <td title={cost ? undefined : tokenNumber.format(usage.localTokens)} className="px-2.5 py-2.5 text-right font-semibold tabular-nums">
              {cost ? formatUsageCost(usage.totalCostUsd, usage.localTokens, usage.unpricedTokens) : formatTokens(usage.localTokens)}
            </td>
          </tr>
        </tfoot>
      </table>
    </div>
  );
}
