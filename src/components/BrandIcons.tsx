import { useId } from "react";
import duetIconUrl from "../assets/duet-icon.svg";
import { cn } from "../lib/format";

const GEMINI_STAR_PATH =
  "M12 1.5C12 7.4 7.4 12 1.5 12C7.4 12 12 16.6 12 22.5C12 16.6 16.6 12 22.5 12C16.6 12 12 7.4 12 1.5Z";

interface GeminiSlotPalette {
  stops: string[];
  tile: string;
  badge: string;
}

const GEMINI_PALETTES: GeminiSlotPalette[] = [
  {
    stops: ["#3B82F6", "#6366F1", "#9B72CB", "#D96570"],
    tile: "bg-blue-500/12 ring-1 ring-blue-500/20",
    badge: "bg-blue-500 text-white",
  },
  {
    stops: ["#10B981", "#14B8A6", "#06B6D4"],
    tile: "bg-teal-500/12 ring-1 ring-teal-500/20",
    badge: "bg-teal-500 text-white",
  },
  {
    stops: ["#F59E0B", "#FB923C", "#F43F5E"],
    tile: "bg-amber-500/12 ring-1 ring-amber-500/20",
    badge: "bg-amber-500 text-white",
  },
  {
    stops: ["#EC4899", "#D946EF", "#8B5CF6"],
    tile: "bg-pink-500/12 ring-1 ring-pink-500/20",
    badge: "bg-pink-500 text-white",
  },
];

export function DuetIcon({
  className,
  imgClassName,
}: {
  className?: string;
  imgClassName?: string;
}) {
  return (
    <span
      className={cn(
        "glass-inset inline-grid shrink-0 place-items-center overflow-hidden bg-tint",
        className,
      )}
      aria-hidden="true"
    >
      <img
        src={duetIconUrl}
        alt=""
        draggable={false}
        className={cn("size-full object-contain", imgClassName)}
      />
    </span>
  );
}

export function CodexIcon({ className }: { className?: string }) {
  return (
    <span
      className={cn(
        "inline-grid size-8 shrink-0 place-items-center rounded-lg bg-info-solid text-white shadow-xs",
        className,
      )}
      aria-hidden="true"
    >
      <CodexMark className="size-3/4" />
    </span>
  );
}

export function CodexMark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" className={className} fill="none" aria-hidden="true">
      <path
        d="M12 2.5a4 4 0 0 1 3.7 2.5 3.8 3.8 0 0 1 4.6 3.7c0 .7-.2 1.4-.5 2a3.9 3.9 0 0 1-1.2 6.8 3.8 3.8 0 0 1-6.6 2 3.8 3.8 0 0 1-6.6-2 3.9 3.9 0 0 1-1.2-6.8 3.8 3.8 0 0 1-.5-2A3.8 3.8 0 0 1 8.3 5 4 4 0 0 1 12 2.5Z"
        stroke="currentColor"
        strokeWidth="1.9"
        strokeLinejoin="round"
      />
      <path
        d="m8.2 9.4 2.8 2.3-2.8 2.3m4.3 0h3.3"
        stroke="currentColor"
        strokeWidth="1.9"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export function GeminiMark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" className={className} aria-hidden="true">
      <path d={GEMINI_STAR_PATH} fill="currentColor" />
    </svg>
  );
}

const GEMINI_SIZES = {
  md: {
    box: "size-8 rounded-lg",
    svg: "size-[21px]",
    badge: "-bottom-1 -right-1 size-[14px] text-[9px] ring-[1.5px]",
  },
  sm: {
    box: "size-6 rounded-md",
    svg: "size-[15px]",
    badge: "-bottom-0.5 -right-0.5 size-3 text-[8px] ring-1",
  },
  xs: {
    box: "size-5 rounded-md",
    svg: "size-[13px]",
    badge: "-bottom-0.5 -right-0.5 size-[11px] text-[7.5px] ring-1",
  },
} as const;

export function GeminiAccountIcon({
  id,
  index,
  size = "md",
}: {
  id: string;
  index?: number;
  size?: keyof typeof GEMINI_SIZES;
}) {
  const gradId = useId();
  const slot = typeof index === "number" ? index : id === "primary" ? 0 : 1;
  const palette = GEMINI_PALETTES[slot % GEMINI_PALETTES.length];
  const lastStop = palette.stops.length - 1;
  const sizing = GEMINI_SIZES[size];

  return (
    <span
      className={cn(
        "relative grid shrink-0 place-items-center",
        sizing.box,
        palette.tile,
      )}
      aria-hidden="true"
    >
      <svg viewBox="0 0 24 24" className={sizing.svg}>
        <defs>
          <linearGradient id={gradId} x1="15%" y1="15%" x2="85%" y2="85%">
            {palette.stops.map((color, idx) => (
              <stop
                key={color}
                offset={`${Math.round((idx / lastStop) * 100)}%`}
                stopColor={color}
              />
            ))}
          </linearGradient>
        </defs>
        <path d={GEMINI_STAR_PATH} fill={`url(#${gradId})`} />
      </svg>
      <span
        className={cn(
          "absolute grid place-items-center rounded-full font-bold leading-none ring-white/85 dark:ring-slate-900/85",
          sizing.badge,
          palette.badge,
        )}
      >
        {slot + 1}
      </span>
    </span>
  );
}
