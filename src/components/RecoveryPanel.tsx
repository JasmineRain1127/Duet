import { useState, type ReactNode } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Clock3, Sparkle } from "lucide-react";
import { fetchSettings, saveSettings } from "../lib/api";
import { cn, formatDateTimeZh } from "../lib/format";
import { countdownParts, recoveryView } from "../lib/quotaTime";
import type { AgyAccountSnapshot } from "../types";

function FlipTile({ value, unit }: { value: number; unit: string }) {
  const digits = String(value).padStart(2, "0");
  const [frame, setFrame] = useState({ current: digits, previous: "" });
  if (digits !== frame.current) setFrame({ current: digits, previous: frame.current });
  return (
    <div className="flex flex-col items-center gap-1.5">
      <div className="flip-tile" key={digits}>
        <span className="tile-top">{digits}</span>
        <span className="tile-bottom">{digits}</span>
        {frame.previous && (
          <>
            <span className="tile-bottom tile-old">{frame.previous}</span>
            <span className="tile-top tile-fold">{frame.previous}</span>
            <span className="tile-bottom tile-unfold">{digits}</span>
          </>
        )}
      </div>
      <span className="text-xs font-medium text-secondary">{unit}</span>
    </div>
  );
}

function FlipClock({ seconds }: { seconds: number }) {
  const { major, minor, majorUnit, minorUnit } = countdownParts(seconds);
  return (
    <div role="timer" aria-label={`${major} ${majorUnit} ${minor} ${minorUnit}`}>
      <div aria-hidden="true" className="flip-time">
        <FlipTile value={major} unit={majorUnit} key={majorUnit} />
        <span className="tile-colon" />
        <FlipTile value={minor} unit={minorUnit} key={minorUnit} />
      </div>
    </div>
  );
}

function ReminderSwitch({ pool }: { pool: string }) {
  const qc = useQueryClient();
  const { data: settings } = useQuery({ queryKey: ["settings"], queryFn: fetchSettings });
  const enabled = Boolean(settings?.recoverySince[pool]);
  const change = useMutation({
    mutationFn: saveSettings,
    onSuccess: (next) => qc.setQueryData(["settings"], next),
  });
  return (
    <>
      <button
        type="button"
        role="switch"
        aria-checked={enabled}
        disabled={!settings || change.isPending}
        title={`提醒所有未使用账号的 ${pool} 额度重置或恢复，切号后自动跟随`}
        className="flex w-full items-center justify-between border-t border-divider py-2.5 text-xs font-medium disabled:opacity-50"
        onClick={() => {
          if (!settings) return;
          const recoverySince = { ...settings.recoverySince };
          if (enabled) delete recoverySince[pool];
          else recoverySince[pool] = new Date().toISOString();
          change.mutate({ ...settings, recoverySince });
        }}
      >
        到点提醒
        <span
          className={cn(
            "flex h-5 w-9 rounded-full p-0.5 transition-colors",
            enabled ? "bg-blue-500" : "bg-indicator",
          )}
        >
          <span
            className={cn(
              "size-4 rounded-full bg-white shadow-sm transition-transform",
              enabled && "translate-x-4",
            )}
          />
        </span>
      </button>
      {change.error && (
        <p role="alert" className="text-xs text-danger">
          {String(change.error)}
        </p>
      )}
    </>
  );
}

export function RecoveryPanel({
  accounts,
  pool,
  now,
  management,
}: {
  accounts: AgyAccountSnapshot[];
  pool: string;
  now: number;
  management: ReactNode;
}) {
  const [selectedId, setSelectedId] = useState("");
  const inactive = accounts.filter((a) => !a.isActive);
  const account = inactive.find((a) => a.id === selectedId) ?? inactive[0];
  const view = account && recoveryView(account, pool, now);
  const updated = account?.updatedAt ? `${formatDateTimeZh(account.updatedAt)} 快照` : "未同步";
  return (
    <section
      className="glass-card @container/clock flex min-w-0 flex-col px-4 pb-3 pt-4"
      aria-label="其他账号恢复时间"
    >
      <h2
        className="flex items-center justify-center gap-1 text-xs font-semibold @min-[201px]/clock:gap-1.5 @min-[201px]/clock:text-[15px]"
        title={updated}
      >
        <Sparkle
          className="size-3.5 shrink-0 fill-blue-500 text-blue-500 @min-[201px]/clock:size-4"
          aria-hidden="true"
        />
        {inactive.length > 1 ? (
          <select
            className="min-w-0 truncate bg-transparent"
            aria-label="查看未使用的账号"
            value={account.id}
            onChange={(event) => setSelectedId(event.target.value)}
          >
            {inactive.map((a) => (
              <option key={a.id} value={a.id}>
                {a.label}
              </option>
            ))}
          </select>
        ) : (
          account && <span className="truncate">{account.label}</span>
        )}
        <span className="shrink-0">
          {account && "· "}
          {pool}
        </span>
      </h2>
      <div
        className="flex flex-1 flex-col items-center justify-center gap-2 py-3 text-center"
        title={updated}
      >
        {view?.at ? (
          <>
            <FlipClock key={account.id + pool} seconds={view.seconds} />
            <p className="text-xs font-medium @min-[201px]/clock:text-[13px]">
              {view.blocked ? "预计 " : "下次重置 "}
              <time dateTime={view.at}>
                {formatDateTimeZh(view.at).replace(/^(\d+)-(\d+)/, "$1 月 $2 日")}
              </time>
              {view.blocked && " 恢复"}
            </p>
            <p className="flex items-center gap-1.5 text-[11px] text-secondary">
              <span
                className={cn("size-2 rounded-full", {
                  "bg-violet-500": view.tone === "weekly",
                  "bg-blue-500": view.tone === "5h",
                  "bg-emerald-500": view.tone === "available",
                  "bg-warning": view.tone === "pending",
                })}
              />
              {view.detail}
            </p>
          </>
        ) : (
          <>
            <span className="glass-inset grid size-12 place-items-center rounded-full">
              {view?.status === "可用" ? (
                <Check className="text-success" />
              ) : (
                <Clock3 className="text-secondary" />
              )}
            </span>
            <p className="text-lg font-semibold">{view?.status ?? "暂无其他账号"}</p>
            <p className="text-xs text-muted">{view?.detail ?? "在账号管理中添加账号"}</p>
          </>
        )}
      </div>
      <ReminderSwitch pool={pool} />
      {management}
    </section>
  );
}
