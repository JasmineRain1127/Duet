import { useLayoutEffect, useRef, useState } from "react";
import { CalendarDays, ChevronDown, ChevronLeft, ChevronRight } from "lucide-react";
import { cn } from "../lib/format";
import { calendarMonth, rangeDays, rangeError, rangeTitle, type DateRange } from "../lib/usageRange";

type PickerProps = {
  range: DateRange;
  today: string;
  active: boolean;
  onApply: (range: DateRange) => void;
};

export function UsageRangePicker({ range, today, active, onApply }: PickerProps) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [draft, setDraft] = useState<DateRange | null>(null);
  const { from, to } = range;
  const compactTitle = from === to ? from : `${from} – ${to.slice(from.slice(0, 4) === to.slice(0, 4) ? 5 : 2)}`;
  return (
    <>
      <button ref={trigger} type="button" aria-haspopup="dialog" aria-expanded={!!draft}
        aria-pressed={active} aria-label={active ? `自定义日期，${rangeTitle(range)}` : "自定义日期"}
        onClick={() => setDraft(range)}
        className="glass-pill inline-flex shrink-0 items-center gap-2 px-3 py-1 text-xs font-medium whitespace-nowrap">
        <CalendarDays className="size-3.5" aria-hidden="true" />
        {active ? (
          <>
            <span className="@max-[710px]/main:hidden">{rangeTitle(range)}</span>
            <span className="@min-[710px]/main:hidden">{compactTitle.replace(/-/g, "/")}</span>
          </>
        ) : "自定义"}
        <ChevronDown className="size-3" aria-hidden="true" />
      </button>
      {draft && (
        <RangeDialog range={draft} today={today} anchor={trigger.current!}
          onChange={setDraft} onCancel={() => setDraft(null)} onApply={onApply} />
      )}
    </>
  );
}

function RangeDialog({ range, today, anchor, onChange, onCancel, onApply }: Omit<PickerProps, "active"> & {
  anchor: HTMLButtonElement;
  onChange: (range: DateRange) => void;
  onCancel: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const error = rangeError(range, today);
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    function position() {
      const card = (anchor.closest("section") ?? anchor).getBoundingClientRect();
      const { bottom } = anchor.getBoundingClientRect();
      const x = card.left + (card.width - dialog.offsetWidth) / 2;
      const y = bottom + 7;
      // The usage card can be near the bottom of the scroll view. Keep both
      // calendars and the action buttons on screen without scrolling the page.
      dialog.style.left = `clamp(12px, ${x}px, ${innerWidth - dialog.offsetWidth - 12}px)`;
      dialog.style.top = `${y + dialog.offsetHeight + 12 <= innerHeight ? y : (innerHeight - dialog.offsetHeight) / 2}px`;
    }
    position();
    window.addEventListener("resize", position);
    return () => window.removeEventListener("resize", position);
  }, [anchor]);

  return (
    <dialog ref={ref} aria-labelledby="date-picker-title" onClose={onCancel}
      onClick={e => { if (e.target === e.currentTarget) e.currentTarget.close(); }}
      className="glass-scroll fixed m-0 max-h-[calc(100vh-24px)] w-[570px] max-w-[calc(100vw-24px)] overflow-y-auto rounded-2xl border border-edge bg-[var(--glass-tooltip)] text-ink shadow-xl backdrop:bg-slate-950/10">
      <div className="p-4 px-5">
        <h3 id="date-picker-title" className="mb-3 text-sm font-semibold">自定义日期</h3>
        <div className="grid grid-cols-2 divide-x divide-divider">
          {(["from", "to"] as const).map(side => (
            <MonthPanel key={side} side={side} range={range} today={today}
              onSelect={date => onChange({ ...range, [side]: date })} />
          ))}
        </div>
        <footer className="mt-3 flex items-center gap-2 border-t border-divider pt-3 text-xs">
          <span aria-live="polite" className={cn("mr-auto", error ? "text-danger" : "text-secondary")}>
            {error || <>已选 <strong className="text-sm text-ink">{rangeDays(range)}</strong> 天</>}
          </span>
          <button type="button" onClick={() => ref.current?.close()} className="rounded-full px-4 py-1.5 hover:bg-tint">取消</button>
          <button type="button" disabled={!!error} className="glass-primary rounded-full px-4 py-1.5 font-medium disabled:opacity-40"
            onClick={() => { ref.current?.close(); onApply(range); }}>
            应用
          </button>
        </footer>
      </div>
    </dialog>
  );
}

function MonthPanel({ side, range, today, onSelect }: {
  side: keyof DateRange;
  range: DateRange;
  today: string;
  onSelect: (date: string) => void;
}) {
  const [month, setMonth] = useState(range[side].slice(0, 7));
  const title = side === "from" ? "开始日期" : "结束日期";
  const { leading, dates, previous, next } = calendarMonth(month);
  const latest = today.slice(0, 7);
  const year = Number(month.slice(0, 4));
  const thisYear = Number(latest.slice(0, 4));
  const arrow = "grid size-6 place-items-center rounded-full enabled:hover:bg-tint disabled:opacity-35";
  return (
    <div className={side === "from" ? "pr-4" : "pl-4"}>
      <div className="flex items-center justify-between rounded-lg bg-tint px-3 py-2 text-[11px] text-muted">
        {title}<span className="text-xs font-semibold text-ink">{range[side].replace(/-/g, "/")}</span>
      </div>
      <div className="my-2 flex items-center justify-between">
        <button type="button" className={arrow} aria-label={title + "上个月"} disabled={month === "0001-01"}
          onClick={() => setMonth(previous)}><ChevronLeft className="size-3.5" /></button>
        <div className="flex items-center gap-1 text-xs font-semibold">
          <select className="cursor-pointer appearance-none rounded-md px-1 py-1 hover:bg-tint"
            aria-label={title + "年份"} value={year} onChange={e => {
              const target = e.target.value.padStart(4, "0") + month.slice(4);
              setMonth(target > latest ? latest : target);
            }}>
            {Array.from({ length: thisYear - Math.min(1970, year) + 1 }, (_, i) => (
              <option key={i} value={thisYear - i}>{thisYear - i} 年</option>
            ))}
          </select>
          <label className="relative">
            <select className="cursor-pointer appearance-none rounded-md py-1 pr-4 pl-1 text-right hover:bg-tint"
              aria-label={title + "月份"} value={month} onChange={e => setMonth(e.target.value)}>
              {Array.from({ length: 12 }, (_, i) => {
                const value = month.slice(0, 5) + String(i + 1).padStart(2, "0");
                return <option key={value} value={value} disabled={value > latest}>{i + 1} 月</option>;
              })}
            </select>
            <ChevronDown aria-hidden="true" className="pointer-events-none absolute top-1/2 right-0 size-3 -translate-y-1/2" />
          </label>
        </div>
        <button type="button" className={arrow} aria-label={title + "下个月"} disabled={month >= latest}
          onClick={() => setMonth(next)}><ChevronRight className="size-3.5" /></button>
      </div>
      <div className="grid grid-cols-7 text-center text-[10.5px] text-muted" aria-hidden="true">
        {Array.from("一二三四五六日", day => <span key={day}>{day}</span>)}
      </div>
      <div className="mt-1.5 grid grid-cols-7 grid-rows-6 gap-y-1 text-center text-xs" role="group" aria-label={title}>
        {dates.map((date, i) => {
          const within = range.from <= date && date <= range.to;
          const before = within && date > range.from && i > 0 && (leading + i) % 7 !== 0;
          const after = within && date < range.to && i < dates.length - 1 && (leading + i) % 7 !== 6;
          return (
            <button key={date} type="button" disabled={date > today} aria-label={title + " " + date}
              aria-pressed={date === range[side]} onClick={() => onSelect(date)}
              style={i === 0 ? { gridColumnStart: leading + 1 } : undefined}
              className={cn("group grid h-7 place-items-center outline-offset-0 disabled:pointer-events-none disabled:opacity-30",
                within && "bg-tint-hover", !before && "rounded-l-full", !after && "rounded-r-full")}>
              <span className={cn("grid size-7 place-items-center rounded-full group-hover:bg-info-solid group-hover:text-on-solid",
                (date === range.from || date === range.to) && "bg-[var(--glass-selected)] font-semibold text-[var(--glass-on-selected)]")}>
                {i + 1}
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
