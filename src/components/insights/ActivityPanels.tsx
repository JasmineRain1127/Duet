import { useEffect, useId, useRef, useState, type CSSProperties } from "react";
import {
  Blocks,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Clock3,
  Ellipsis,
  FilePenLine,
  FileSearch,
  Globe,
  Image,
  Images,
  MoonStar,
  Network,
  Plug,
  Sun,
  Sunrise,
  Sunset,
  Terminal,
  X,
} from "lucide-react";
import {
  clientNames,
  clients,
  fmt,
  percent,
  slotCount,
  projectColor,
  slotLabel,
  toolKeys,
  toolLabels,
  width,
  type Sides,
  type Source,
  type Totals,
} from "../../lib/insights";
import { CodexMark, GeminiMark } from "../BrandIcons";

export const brands = { codex: CodexMark, antigravity: GeminiMark };
type PanelProps = { sides: Sides; total: Totals; source: Source };
type TimesProps = PanelProps & {
  projects: { id: number; name: string; stats: Totals }[];
  onFocus: (id: number) => void;
};
const periods = ["凌晨", "上午", "下午", "晚间"];
const icons = [MoonStar, Sunrise, Sun, Sunset];
const color = (k: (typeof clients)[number]) => (k === "codex" ? "c0" : "c1");
export function Times({ sides, total, source, projects, onFocus }: TimesProps) {
  const id = useId();
  const [step, setStep] = useState(1);
  const [selection, select] = useState(-1);
  const [open, setOpen] = useState(false);
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (event: PointerEvent) => {
      if (!panel.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", close);
    return () => document.removeEventListener("pointerdown", close);
  }, [open]);
  const active = clients.filter((c) => source === "all" || source === c);
  const buckets = Array.from({ length: 24 / step }, (_, j) => ({
    j,
    sum: slotCount(total.hours, j, step),
    codex: slotCount(sides.codex.hours, j, step),
    antigravity: slotCount(sides.antigravity.hours, j, step),
  }));
  const selected = buckets[selection] ?? buckets.reduce((a, b) => (a.sum >= b.sum ? a : b));
  const max = Math.max(1, ...buckets.flatMap((b) => active.map((c) => b[c])));
  const unit = max > 20 ? 10 : 2,
    ceil = Math.ceil(max / unit) * unit;
  const px = (n: number) => ((n + 0.5) * 100) / 24,
    py = (n: number) => 100 - (n * 100) / ceil;
  const label = (b: typeof selected) =>
    slotLabel(b.j, step) + " · " + active.map((c) => clientNames[c] + " " + b[c] + " 条").join(" · ");
  const distribution = projects
    .map((p) => ({ ...p, n: slotCount(p.stats.hours, selected.j, step) }))
    .filter((p) => p.n)
    .sort((a, b) => b.n - a.n);
  return (
    <section
      className="glass clockbox"
      ref={panel}
      onKeyDown={(e) => {
        if (e.key === "Escape") setOpen(false);
      }}
    >
      <div className="cap">
        <h2 className="tit">
          <Clock3 size={16} />
          消息时段
        </h2>
        <div className="segments" role="group" aria-label="显示方式">
          {[1, 6].map((n) => (
            <button
              key={n}
              aria-pressed={step === n}
              onClick={() => {
                setStep(n);
                select(-1);
                setOpen(false);
              }}
            >
              {n === 1 ? "按小时" : "分时段"}
            </button>
          ))}
        </div>
      </div>
      {step === 1 ? (
        <div className="area">
          {[0, 0.5, 1].map((v) => (
            <div className="guide" key={v} style={{ top: py(ceil * v) + "%" }}>
              <small>{ceil * v}</small>
            </div>
          ))}
          <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
            {active.map((c) => {
              const points = buckets.map((b) => px(b.j) + "," + py(b[c])).join(" ");
              return (
                <g key={c} className={color(c)}>
                  <defs>
                    <linearGradient id={id + c} x1="0" y1="0" x2="0" y2="1">
                      <stop stopColor="currentColor" stopOpacity=".24" />
                      <stop offset="1" stopColor="currentColor" stopOpacity=".025" />
                    </linearGradient>
                  </defs>
                  <polygon fill={`url(#${id + c})`} points={`${px(0)},100 ${points} ${px(23)},100`} />
                  <polyline
                    stroke="currentColor"
                    fill="none"
                    strokeWidth="2.1"
                    strokeLinejoin="round"
                    strokeLinecap="round"
                    vectorEffect="non-scaling-stroke"
                    points={points}
                  />
                </g>
              );
            })}
          </svg>
          <div className="ticks" role="group" aria-label="按当地小时统计">
            {buckets.map((b) => (
              <button
                className="slot"
                key={b.j}
                aria-pressed={b === selected}
                aria-label={label(b)}
                title={label(b)}
                onClick={() => select(b.j)}
                onKeyDown={(e) => {
                  if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
                    e.preventDefault();
                    const next = (b.j + (e.key === "ArrowLeft" ? 23 : 1)) % 24;
                    select(next);
                    (e.currentTarget.parentElement!.children[next] as HTMLButtonElement).focus();
                  }
                }}
              >
                {active.map((c) => (
                  <i key={c} className={color(c)} style={{ top: py(b[c]) + "%" }} />
                ))}
                {[0, 4, 8, 12, 16, 20, 23].includes(b.j) && (
                  <span className="xlabel">{String(b.j).padStart(2, "0")}</span>
                )}
              </button>
            ))}
          </div>
        </div>
      ) : (
        <div className="periods">
          {buckets.map((b) => {
            const Icon = icons[b.j];
            return (
              <button
                key={b.j}
                className={"period p" + [7, 3, 2, 9][b.j]}
                aria-pressed={b === selected}
                title={label(b)}
                onClick={() => select(b.j)}
              >
                <span className="row">
                  <Icon size={13} />
                  {periods[b.j]}
                </span>
                <b>{fmt(b.sum)}</b>
                <span className="track">
                  <i style={{ width: width(b.sum, total.messages) }} />
                </span>
              </button>
            );
          })}
        </div>
      )}
      <div className="slot-summary">
        <button
          className="time-label"
          aria-expanded={open}
          title="查看这段时间的项目分布"
          onClick={() => setOpen(!open)}
        >
          {slotLabel(selected.j, step)} · {fmt(selected.sum)} 条
          {open ? <ChevronUp size={12} /> : <ChevronDown size={12} />}
        </button>
        <div className="slot-values" aria-live="polite">
          {active.map((c) => {
            const Brand = brands[c];
            return (
              <span key={c} className={color(c)} title={clientNames[c]}>
                <Brand className="size-3.5" />
                {fmt(selected[c])}
              </span>
            );
          })}
        </div>
      </div>
      {open && (
        <div className="pop glass-scroll" role="group" aria-label="时段项目分布">
          <div className="cap">
            <strong>
              {slotLabel(selected.j, step)} · {fmt(selected.sum)} 条
            </strong>
            <button className="iconbutton" aria-label="关闭时段明细" onClick={() => setOpen(false)}>
              <X size={13} />
            </button>
          </div>
          {distribution.length
            ? distribution.map((p) => (
                <button
                  key={p.id}
                  className={"poprow " + projectColor(p.id)}
                  onClick={() => {
                    onFocus(p.id);
                    setOpen(false);
                  }}
                >
                  <span className="truncate" title={p.name}>
                    {p.name}
                  </span>
                  <i className="track">
                    <i style={{ width: width(p.n, selected.sum) }} />
                  </i>
                  <span>{fmt(p.n)} 条</span>
                </button>
              ))
            : "这个时段没有消息"}
        </div>
      )}
    </section>
  );
}

const toolIcons = {
  commands: Terminal,
  images: Image,
  reads: FileSearch,
  edits: FilePenLine,
  mcp: Blocks,
  web: Globe,
  collaboration: Network,
  generation: Images,
  other: Ellipsis,
};
export function DualBar({
  a,
  b,
  maximum = a + b,
  hero = false,
}: {
  a: number;
  b: number;
  maximum?: number;
  hero?: boolean;
}) {
  return (
    <span
      aria-hidden="true"
      className={hero ? "dualbar hero-bar" : "dualbar"}
      style={{ width: width(a + b, maximum) }}
    >
      {a > 0 && <i className="orange" style={{ width: width(a, a + b) }} />}
      {b > 0 && <i className="blue" style={{ width: width(b, a + b) }} />}
    </span>
  );
}
export function Tools({ sides, total, source }: PanelProps) {
  const [mcp, setMcp] = useState(false);
  const active = clients.filter((c) => source === "all" || source === c);
  const rows = toolKeys.filter((k) => total.tools[k]).sort((a, b) => total.tools[b] - total.tools[a]);
  const largest = total.tools[rows[0]];
  return (
    <section className="glass toolbox">
      <div className="cap">
        <h2 className="tit">
          {mcp ? <Plug size={16} /> : <Blocks size={16} />}
          {mcp ? "MCP 调用" : "工具事件"}
          <small>{fmt(mcp ? total.tools.mcp : total.events)} 次</small>
        </h2>
        <button className="txt" aria-expanded={mcp} onClick={() => setMcp(!mcp)}>
          {mcp ? (
            <>
              <ChevronLeft size={13} />
              全部工具
            </>
          ) : (
            <>
              MCP 详情
              <ChevronRight size={13} />
            </>
          )}
        </button>
      </div>
      {mcp ? (
        <div className="mcpstats">
          {active.map((c) => {
            const Brand = brands[c],
              { mcp: n, mcpFailed, mcpNamed } = sides[c].tools;
            return (
              <div key={c} className={"mcp-row " + color(c)}>
                <div className="between">
                  <span className="row">
                    <Brand className="size-4" />
                    {clientNames[c]}
                  </span>
                  <b>{fmt(n)} 次</b>
                </div>
                <p>
                  {!n
                    ? "当前范围内没有 MCP 记录。"
                    : c === "codex"
                      ? `记录失败 ${fmt(mcpFailed)} 次，占 ${percent(mcpFailed, n)}。`
                      : `明确记录 ${fmt(mcpNamed)} 次，按名称前缀识别 ${fmt(n - mcpNamed)} 次。结果不完整，无法统计失败率。`}
                </p>
              </div>
            );
          })}
        </div>
      ) : rows.length ? (
        <div className="tools" style={{ "--rowcount": Math.ceil(rows.length / 2) } as CSSProperties}>
          {rows.map((k) => {
            const Icon = toolIcons[k];
            return (
              <div
                className="toolitem"
                key={k}
                title={active.map((c) => clientNames[c] + " " + fmt(sides[c].tools[k]) + " 次").join(" · ")}
              >
                <span className="row">
                  <Icon size={13} />
                  {toolLabels[k]}
                </span>
                <i className="scale">
                  <DualBar
                    a={source === "antigravity" ? 0 : sides.codex.tools[k]}
                    b={source === "codex" ? 0 : sides.antigravity.tools[k]}
                    maximum={largest}
                  />
                </i>
                <b>{fmt(total.tools[k])}</b>
                <small>{percent(total.tools[k], total.events)}</small>
              </div>
            );
          })}
          {rows.length % 2 === 1 && (
            <div className="tools-key">
              {active.map((c) => (
                <span className="gloss" key={c}>
                  <i className={"dot " + color(c)} />
                  {clientNames[c]}
                </span>
              ))}
            </div>
          )}
        </div>
      ) : (
        <div className="empty">没有工具记录</div>
      )}
    </section>
  );
}
