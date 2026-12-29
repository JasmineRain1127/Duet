import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { CalendarDays, ChevronDown, ChevronUp, Folders, Info, RefreshCw } from "lucide-react";
import { fetchUsageInsights, isTauriRuntime } from "../../lib/api";
import { aggregate, byClient, clientNames, fmt, type InsightsReport, type Source } from "../../lib/insights";
import { localDay, nextMidnight, shiftDay } from "../../lib/usageRange";
import "./insights.css";
import { Times, Tools } from "./ActivityPanels";
import { Ledger, Comparison } from "./Ledger";
import { MessageCloud } from "./MessageCloud";

export function InsightsPage() {
  const [date, setDate] = useState(() => localDay());
  const desktop = isTauriRuntime();
  useEffect(() => {
    const now = new Date();
    const change = () => setDate(localDay());
    const timer = setTimeout(change, nextMidnight(now, false) - now.getTime() + 100);
    window.addEventListener("focus", change);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("focus", change);
    };
  }, [date]);
  const query = useQuery({
    queryKey: ["insights", "activity", date],
    queryFn: fetchUsageInsights,
    enabled: desktop,
    networkMode: "always",
    staleTime: 60_000,
    retry: 1,
  });
  if (!desktop) return <div className="py-8 text-sm text-muted">请在 Duet 桌面端查看本机使用洞察。</div>;
  if (!query.data)
    return (
      <div className="flex h-60 items-center justify-center gap-3 text-sm text-muted" role="status">
        {query.isError ? (
          <>
            <span>读取本机活动失败</span>
            <button className="glass-button px-3 py-1" onClick={() => void query.refetch()}>
              重试
            </button>
          </>
        ) : (
          <>
            <RefreshCw size={16} className="animate-spin" />
            正在整理本机活动…
          </>
        )}
      </div>
    );
  return <Dashboard report={query.data} failed={query.isError} />;
}

function Dashboard({ report, failed = false }: { report: InsightsReport; failed?: boolean }) {
  const [days, setDays] = useState(30);
  const [sub, setSub] = useState(true);
  const [project, setProject] = useState<{ id: number; name: string }>();
  const [client, setClient] = useState<Source>("all");
  const [zoom, setZoom] = useState(false);
  const [help, setHelp] = useState(false);
  const records = days === 30 ? report.month : report.week;
  const options = records
    .map((row, id) => ({ name: row.name, id }))
    .filter((p) => aggregate([records[p.id]], "all", sub).available);
  // A refresh can add workspaces and shift the positions in the report.
  const active = options.find((p) => p.id === project?.id && p.name === project.name)?.id ?? -1;
  const chosen = active === -1 ? records : [records[active]];
  const sides = byClient(chosen, sub);
  const source = client === "all" || sides[client].available ? client : "all";
  const all = aggregate(records, source, sub);
  const total = aggregate(chosen, source, sub);
  const projects = options
    .map((p) => ({ ...p, stats: aggregate([records[p.id]], source, sub) }))
    .filter((p) => p.stats.available);
  const scope =
    [records[active]?.name, source === "all" ? "" : clientNames[source]].filter(Boolean).join(" · ") ||
    "本机记录";
  const short = (iso: string) => iso.slice(5).replace("-", "/");
  const period = short(shiftDay(report.through, 1 - days)) + " – " + short(report.through);
  const pick = (id: number) => {
    if (id >= 0 && client !== "all" && !aggregate([records[id]], client, sub).available) setClient("all");
    setProject(options.find((p) => p.id === id));
  };
  const panels = { sides, source, total };
  return (
    <div
      className="insights"
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          if (zoom) setZoom(false);
          else setHelp(false);
        }
      }}
    >
      <header className="topline">
        <div className="heading">
          <h1>使用洞察</h1>
          <small title="按本机时区统计，截至昨天">{period}</small>
        </div>
        <div className="control-strip">
          <button
            className="toggle"
            aria-pressed={sub}
            title="子任务计入 Tokens 和工具事件，发送消息数保持不变"
            onClick={() => setSub(!sub)}
          >
            <i />
            含子任务
          </button>
          <label className={"pick " + (active >= 0 ? "chosen" : "")}>
            <Folders size={14} />
            <select
              aria-label="选择项目"
              value={active}
              title={records[active]?.name ?? "全部项目"}
              onChange={(e) => pick(Number(e.target.value))}
            >
              <option value={-1}>全部项目</option>
              {options.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
            <ChevronDown size={13} />
          </label>
          <div className="du-pills" role="group" aria-label="日期范围">
            {[7, 30].map((n) => (
              <button
                key={n}
                aria-pressed={days === n}
                title="最近的完整自然日，不影响词云"
                onClick={() => setDays(n)}
              >
                近 {n} 天
              </button>
            ))}
          </div>
        </div>
      </header>
      {failed && (
        <p className="linehint" role="alert">
          刷新失败，保留上次的统计。
        </p>
      )}
      {report.warnings.length > 0 && (
        <div role="status" className="linehint">
          {report.warnings.join(" ")}
        </div>
      )}
      <div className={"canvas " + (zoom ? "enlarged" : "")}>
        <Comparison {...panels} sub={sub} onSource={setClient} />
        <div className="bookside">
          {!zoom && (
            <Ledger
              key={days + source}
              source={source}
              onSource={setClient}
              sub={sub}
              active={active}
              onSelect={pick}
              projects={projects}
              all={all}
            />
          )}
          <MessageCloud zoom={zoom} onZoom={setZoom} />
        </div>
        {!zoom && (
          <div className="detailside">
            <Times
              {...panels}
              key={days + source}
              projects={projects.filter((p) => active < 0 || p.id === active)}
              onFocus={pick}
            />
            <Tools {...panels} />
          </div>
        )}
      </div>
      {help && (
        <section className="glass help">
          <h2 className="tit">
            <Info size={15} />
            统计口径
          </h2>
          <p>
            <b>范围</b>　按本地时间统计截至 {report.through} 的 {days} 个完整自然日。只汇总能关联到本地记录的
            Tokens。额度页的官方日总量可能不同，差额不分摊到项目。
          </p>
          <p>
            <b>发送消息</b>　主动发送的消息、选项回复和独立附件各计一条，排除自动审查、子任务回放及 AI 回复。
            {total.unknownSessions > 0 &&
              `有 ${total.unknownSessions} 个会话的层级未识别，保留明确发送的消息，不计入主会话数。`}
          </p>
          <p>
            <b>项目账本</b>
            　同一登记项目的多个工作区合并统计。占比以所选来源的全部项目为分母，斜纹表示子任务用量。点击项目可联动查看用量、时段和工具。
          </p>
          <p>
            <b>消息词云</b>　在本机从你发送的全部历史消息中提取高频词，词频按消息计数，至少跨 2 个会话和 3
            条消息。颜色表示共现分组，连线表示两个词曾出现在同一条消息。页面筛选不改变词云。可用眼睛按钮隐藏。
          </p>
          <p>
            <b>工具事件</b>　按客户端记录的操作计数。条长以使用最多的工具为基准，橙色为 Codex，蓝色为
            Antigravity。调用记录可能缺少执行结果。
          </p>
        </section>
      )}
      <div className="between insight-status">
        <div className="row">
          <CalendarDays size={13} />
          <span>{total.activeDays} 天有消息</span>
          <span className="foot-metrics">{fmt(total.mainSessions)} 个主会话</span>
          <span className="foot-metrics truncate" title={scope}>
            {scope}
          </span>
        </div>
        <button className="txt" aria-expanded={help} onClick={() => setHelp(!help)}>
          统计口径{help ? <ChevronUp size={13} /> : <ChevronDown size={13} />}
        </button>
      </div>
    </div>
  );
}
