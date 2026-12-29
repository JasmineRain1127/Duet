import { useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  BookOpen,
  Check,
  ChevronLeft,
  ChevronRight,
  CircleHelp,
  Folder,
  ListFilter,
  X,
} from "lucide-react";
import {
  clientNames,
  clients,
  fmt,
  percent,
  projectColor,
  tokens,
  width,
  type Order,
  type Source,
  type Sides,
  type Totals,
} from "../../lib/insights";
import { brands, DualBar } from "./ActivityPanels";

const messageTip = "每次主动发送计一条，包含选项回复和单独发送的附件。自动审查、子任务回放和 AI 回复不计入。";
interface FilterProps {
  source: Source;
  onSource: (value: Source) => void;
  sub: boolean;
}

export function Comparison({ sides, source, onSource, sub }: FilterProps & { sides: Sides }) {
  const total = sides.codex.tokens + sides.antigravity.tokens;
  return (
    <section className="glass hero" aria-label="双端用量对照">
      {clients.map((client, i) => {
        const Brand = brands[client],
          x = sides[client],
          active = source === client;
        return (
          <div key={client} className={"half c" + i}>
            <div className="brandline">
              <button
                className="brand"
                disabled={!x.available}
                aria-pressed={active}
                onClick={() => onSource(active ? "all" : client)}
                title={active ? "清除来源筛选" : "账本、时段和工具只看 " + clientNames[client]}
              >
                <Brand className="size-5" />
                {clientNames[client]}
                {x.available && (
                  <span className="filter-chev">{active ? <X size={13} /> : <ListFilter size={13} />}</span>
                )}
              </button>
              <span className="hmessages" title={messageTip}>
                已发 {fmt(x.messages)} 条消息
              </span>
            </div>
            <div className="val" title={fmt(x.tokens) + " Tokens"}>
              {x.available ? tokens(x.tokens) : "—"} <small>Tokens</small>
            </div>
            <div className="desc">
              {x.available ? (
                <>
                  <span>
                    用量占比 <b>{percent(x.tokens, total)}</b>
                  </span>
                  {sub && x.tokens > 0 && (
                    <span>
                      其中子任务 <b>{percent(x.childTokens, x.tokens)}</b>
                    </span>
                  )}
                </>
              ) : (
                "暂无用量记录"
              )}
            </div>
          </div>
        );
      })}
      <div className="total" title={fmt(total) + " Tokens"}>
        <span>用量合计</span>
        <b>
          {tokens(total)} <small>Tokens</small>
        </b>
      </div>
      <DualBar hero a={sides.codex.tokens} b={sides.antigravity.tokens} />
    </section>
  );
}

function Meter({
  n,
  child = 0,
  all,
  unit,
}: {
  n: number;
  child?: number;
  all: number;
  unit: "消息" | "Tokens";
}) {
  return (
    <span
      className="datum"
      title={`${fmt(n)} ${unit}，占 ${percent(n, all)}${child ? "，其中子任务 " + percent(child, n) : ""}`}
    >
      <span>
        <b className="amount">{unit === "Tokens" ? tokens(n) : fmt(n)}</b>
        <small>{percent(n, all)}</small>
      </span>
      <i className={unit === "消息" ? "track m" : "track"}>
        <i style={{ width: width(n - child, all) }} />
        {child > 0 && <i className="stripe" style={{ width: width(child, all) }} />}
      </i>
    </span>
  );
}

interface LedgerProps extends FilterProps {
  projects: { id: number; name: string; stats: Totals }[];
  all: Totals;
  active: number;
  onSelect: (id: number) => void;
}

const pageSize = 6;
export function Ledger({ projects, all, active, onSelect, source, onSource, sub }: LedgerProps) {
  const [order, setOrder] = useState<Order>("tokens");
  const [asc, setAsc] = useState(false);
  const [page, setPage] = useState(0);
  const [explain, setExplain] = useState(false);
  const rows = [...projects].sort(
    (a, b) => (a.stats[order] - b.stats[order]) * (asc ? 1 : -1) || b.stats.tokens - a.stats.tokens,
  );
  const pages = Math.max(1, Math.ceil(rows.length / pageSize));
  const shown = Math.min(page, pages - 1);
  const chosen = rows.find((p) => p.id === active);
  function header(k: Order, text: string) {
    const Icon = k === order ? (asc ? ArrowUp : ArrowDown) : ArrowUpDown;
    return (
      <button
        className="order"
        aria-label={"按" + text + "排序"}
        aria-pressed={order === k}
        onClick={() => {
          setAsc(k === order ? !asc : false);
          setOrder(k);
          setPage(0);
        }}
      >
        {text}
        <Icon size={13} />
      </button>
    );
  }
  return (
    <section className="glass ledger">
      <div className="cap">
        <div className="row">
          <h2 className="tit">
            <BookOpen size={16} />
            项目账本
          </h2>
          {source !== "all" && (
            <button
              className={"scope-pill " + (source === "codex" ? "c0" : "c1")}
              aria-label="清除来源筛选"
              onClick={() => onSource("all")}
            >
              {clientNames[source]}
              <X size={11} />
            </button>
          )}
          {chosen && (
            <button
              className="reset"
              aria-label="清除所选项目"
              title={chosen.name}
              onClick={() => onSelect(-1)}
            >
              <span className="truncate">{chosen.name}</span>
              <X size={12} />
            </button>
          )}
        </div>
        {sub && all.tokens > 0 && !(chosen && source !== "all") && (
          <span className="striped" title="斜纹表示子任务占用的 Tokens">
            <i />
            子任务 {percent(all.childTokens, all.tokens)}
          </span>
        )}
      </div>
      <div className="tabline cols">
        <span>项目</span>
        <span className="m-head">
          {header("messages", "发送消息")}
          <button
            className="hint"
            aria-label="发送消息如何统计"
            title={messageTip}
            aria-expanded={explain}
            onClick={() => setExplain(!explain)}
          >
            <CircleHelp size={13} />
          </button>
        </span>
        {header("tokens", "Tokens")}
        {header("events", "工具事件")}
      </div>
      {explain && (
        <div className="linehint" role="note">
          {messageTip}
        </div>
      )}
      {rows.slice(shown * pageSize, (shown + 1) * pageSize).map(({ id, name, stats: x }) => {
        const Icon = active === id ? Check : Folder;
        return (
          <button
            className={"tabline project-row " + projectColor(id)}
            key={id}
            aria-pressed={active === id}
            onClick={() => onSelect(active === id ? -1 : id)}
          >
            <span className="project-name" title={name}>
              <i className="tile">
                <Icon size={15} />
              </i>
              <span className="truncate">{name}</span>
            </span>
            <Meter unit="消息" n={x.messages} all={all.messages} />
            <Meter unit="Tokens" n={x.tokens} child={x.childTokens} all={all.tokens} />
            <span className="tnum">{fmt(x.events)}</span>
          </button>
        );
      })}
      {!rows.length && <div className="empty">本机未记录这段时间的活动</div>}
      <div className="tabline tfoot">
        <b>
          {pages === 1 ? (
            "合计"
          ) : (
            <span className="row page-nav" title="全部项目合计">
              <span className="nav-total">合计</span>
              <button aria-label="上一页项目" disabled={!shown} onClick={() => setPage(shown - 1)}>
                <ChevronLeft size={13} />
              </button>
              {shown + 1}/{pages}
              <button
                aria-label="下一页项目"
                disabled={shown >= pages - 1}
                onClick={() => setPage(shown + 1)}
              >
                <ChevronRight size={13} />
              </button>
            </span>
          )}
        </b>
        <b title="全部项目合计">{fmt(all.messages)}</b>
        <b title={fmt(all.tokens) + " Tokens"}>{tokens(all.tokens)}</b>
        <b>{fmt(all.events)}</b>
      </div>
    </section>
  );
}
