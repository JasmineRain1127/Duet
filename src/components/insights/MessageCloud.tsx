import { useQuery } from "@tanstack/react-query";
import { EyeOff, Link2, LockKeyhole, Maximize2, Minimize2, WholeWord, X } from "lucide-react";
import { useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { fetchInsightCloud } from "../../lib/api";
import { fmt, type WordCloud } from "../../lib/insights";
import { focusWords, layoutWords } from "../../lib/wordCloudLayout";
import "./cloud.css";

const hideKey = "duet:insights:hide-cloud";
function CloudGraph({ data, zoom }: { data: WordCloud; zoom: boolean }) {
  const plot = useRef<HTMLDivElement>(null);
  const [selected, setSelected] = useState("");
  const [{ width, height, font }, resize] = useState({ width: 0, height: 0, font: "" });
  useLayoutEffect(() => {
    const el = plot.current!;
    const measure = () => {
      resize({ width: el.clientWidth, height: el.clientHeight, font: getComputedStyle(el).fontFamily });
    };
    // Switch between the ledger and the full-width view before the first paint.
    // ResizeObserver alone can leave the previous layout visible for a frame.
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [zoom]);
  const base = useMemo(() => {
    const ctx = document.createElement("canvas").getContext("2d");
    if (ctx) ctx.font = `bold 100px ${font}`;
    return layoutWords(data.words, width, height, (text) =>
      ctx ? ctx.measureText(text).width / 100 : text.length,
    );
  }, [data, width, height, font]);
  const selectedIndex = base.find((m) => data.words[m.index].text === selected)?.index ?? -1;
  const { marks, links } = focusWords(data.words, base, selectedIndex, width, height);
  const head = marks.find((m) => m.index === selectedIndex);
  const current = data.words[selectedIndex];
  const pair = useMemo(() => {
    const visible = new Set(base.map((m) => m.index));
    let best: { a: string; b: string; n: number } | undefined;
    for (const { index } of base) {
      const w = data.words[index];
      // Links are strongest first. Only describe terms that fit this view.
      const link = w.links.find(([j]) => j > index && visible.has(j));
      if (link && (!best || link[1] > best.n)) {
        best = { a: w.text, b: data.words[link[0]].text, n: link[1] };
      }
    }
    return best;
  }, [base, data]);
  const terms = links
    .slice(0, 3)
    .map(([i, n]) => `${data.words[i].text} ${n}`)
    .join(" · ");
  return (
    <div
      className={`cloud-body ${current ? "focused" : ""}`}
      onKeyDown={(e) => {
        if (e.key === "Escape" && current) {
          e.stopPropagation();
          setSelected("");
        }
      }}
    >
      <div ref={plot} className="plot" role="group" aria-label="全部历史消息的共现词云">
        <svg className="links" aria-hidden="true">
          {head &&
            links.map(([j, n], index) => {
              const b = marks.find((m) => m.index === j)!;
              const dx = b.x - head.x,
                dy = b.y - head.y,
                knot = index % 2 ? 0.15 : -0.15;
              return (
                <path
                  key={j}
                  className={`t${data.words[j].group}`}
                  fill="none"
                  stroke="var(--tone)"
                  strokeWidth={1 + (1.65 * n) / links[0][1]}
                  opacity={0.65}
                  d={`M${head.x} ${head.y} Q${head.x + dx / 2 - dy * knot},${head.y + dy / 2 + dx * knot} ${b.x},${b.y}`}
                />
              );
            })}
        </svg>
        {marks.map((m) => {
          const w = data.words[m.index],
            isHead = m.index === selectedIndex;
          const state = !head ? "" : isHead ? "chosen" : links.some(([i]) => m.index === i) ? "peer" : "dull";
          const label = `${w.text}，${fmt(w.count)} 条消息`;
          return (
            <button
              type="button"
              key={w.text}
              title={label}
              aria-label={label}
              aria-pressed={isHead}
              className={`item term t${w.group} ${m.ratio > 0.41 ? "bold" : ""} ${state}`}
              style={
                {
                  left: m.x,
                  top: m.y,
                  fontSize: m.size,
                  "--mass": Math.round(435 + 295 * m.ratio ** 0.63),
                  "--strength": `${Math.round(7 + 93 * m.ratio ** 0.67)}%`,
                } as CSSProperties
              }
              onClick={() => setSelected(isHead ? "" : w.text)}
            >
              <span className={m.vertical ? "glyph upright" : "glyph"}>{w.text}</span>
            </button>
          );
        })}
      </div>
      <div className="footer-cloud">
        <div className="legend">
          {data.labels.map((label, i) => (
            <span key={label} className={`t${i}`} title={`与「${label}」常一起出现的词`}>
              <i />
              {label}
            </span>
          ))}
        </div>
        <div className="tail" aria-live="polite">
          {current ? (
            <>
              <div className="meta">
                <div className="row">
                  <strong>{current.text}</strong>
                  <span>{fmt(current.count)} 条消息</span>
                </div>
                <button className="cancel" aria-label="取消选词" onClick={() => setSelected("")}>
                  <X size={14} />
                </button>
              </div>
              <div className="cloud-caption">
                {terms ? (
                  <>
                    <span>常一起出现</span>
                    <span className="pairs" title={terms}>
                      {terms}
                    </span>
                  </>
                ) : (
                  "暂无同时出现的高频词"
                )}
              </div>
            </>
          ) : (
            <>
              <div className="meta">
                {pair ? (
                  <>
                    <div className="row" title={pair.a + " ＋ " + pair.b}>
                      <Link2 size={15} />
                      <strong>
                        {pair.a} ＋ {pair.b}
                      </strong>
                    </div>
                    <span>{fmt(pair.n)} 条消息同时提到</span>
                  </>
                ) : (
                  <strong>{fmt(data.messages)} 条消息</strong>
                )}
              </div>
              <div className="cloud-caption">词越大，提到它的消息越多</div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

export function MessageCloud({ zoom, onZoom }: { zoom: boolean; onZoom: (value: boolean) => void }) {
  const [hidden, setHidden] = useState(() => localStorage.getItem(hideKey) === "1");
  const toggle = () => {
    localStorage.setItem(hideKey, hidden ? "0" : "1");
    setHidden(!hidden);
  };
  return (
    <section className={`glass wordbox ${zoom ? "zoomed" : ""}`} aria-label="消息词云">
      {hidden ? (
        <div className="cloud-idle">
          <LockKeyhole size={21} />
          <strong>消息词云已隐藏</strong>
          <span>仅在本机处理你的消息</span>
          <button className="pill" onClick={toggle}>
            显示词云
          </button>
        </div>
      ) : (
        <VisibleCloud zoom={zoom} onZoom={onZoom} hide={toggle} />
      )}
    </section>
  );
}

function VisibleCloud({
  zoom,
  onZoom,
  hide,
}: {
  zoom: boolean;
  onZoom: (value: boolean) => void;
  hide: () => void;
}) {
  const query = useQuery({
    queryKey: ["insights", "words"],
    queryFn: fetchInsightCloud,
    networkMode: "always",
    staleTime: 5 * 60_000,
    gcTime: 0,
    retry: false,
  });
  const data = query.data;
  const tip = data
    ? `本机全部历史 · ${fmt(data.messages)} 条消息。日期、来源及项目筛选不影响词云。`
    : "仅在本机处理你发送的消息";
  return (
    <>
      <div className="cap">
        <h2 className="tit">
          <WholeWord size={16} />
          消息词云
        </h2>
        <div className="cloud-actions">
          <span className="scope" title={tip}>
            全部历史{data && <em> · {fmt(data.messages)} 条消息</em>}
          </span>
          {!zoom && (
            <button className="peek" aria-label="隐藏词云" title="隐藏词云，停止后续分词" onClick={hide}>
              <EyeOff size={15} />
            </button>
          )}
          <button
            className="expand"
            aria-label={zoom ? "还原词云" : "放大词云"}
            aria-expanded={zoom}
            onClick={() => onZoom(!zoom)}
          >
            {zoom ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
            <span>{zoom ? "还原" : "放大"}</span>
          </button>
        </div>
      </div>
      {query.isError ? (
        <div className="cloud-idle">
          词云生成失败
          <button className="pill" onClick={() => void query.refetch()}>
            重试
          </button>
        </div>
      ) : !data ? (
        <div role="status" className="cloud-idle">
          正在本机整理历史消息…
        </div>
      ) : !data.words.length ? (
        <div className="cloud-idle">
          还没有跨会话的高频词<span>{data.warnings[0] ?? "关键词至少出现在 2 个会话、3 条消息中"}</span>
        </div>
      ) : (
        <CloudGraph data={data} zoom={zoom} />
      )}
      {data?.warnings.length ? (
        <span className="cloud-warning" title={data.warnings.join(" ")}>
          部分历史不可用
        </span>
      ) : null}
    </>
  );
}
