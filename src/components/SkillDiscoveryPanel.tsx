import { useQueryClient } from "@tanstack/react-query";
import { Bell, BellOff, Sparkles } from "lucide-react";
import { skillDiscovery } from "../lib/api";
import { discoveryKey, useSkillDiscovery } from "../lib/skillDiscovery";
import { skillGuide, type SkillTranslations } from "../lib/skillGuide";
import { cn } from "../lib/format";
import type { SkillEntry } from "../types";

export type SkillAction = { label: string; details: string; run: () => Promise<string> };

export function SkillSwitch({
  label,
  on,
  mixed,
  disabled,
  onClick,
}: {
  label: string;
  on: boolean;
  mixed?: boolean;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      role={mixed ? "checkbox" : "switch"}
      aria-checked={mixed ? "mixed" : on}
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={onClick}
      className={cn(
        "flex h-[18px] w-8 shrink-0 items-center rounded-full p-0.5 transition-colors disabled:opacity-40",
        mixed ? "bg-amber-500" : on ? "bg-blue-500" : "bg-indicator",
      )}
    >
      <span
        className={cn(
          "size-3.5 rounded-full bg-white shadow-sm transition-transform",
          mixed ? "translate-x-[7px]" : on && "translate-x-3.5",
        )}
      />
    </button>
  );
}

export function SkillDiscoveryPanel({
  entries,
  translations,
  original,
  ask,
  run,
  share,
  review,
  busy,
}: {
  entries: SkillEntry[];
  translations: SkillTranslations;
  original: boolean;
  ask: (a: SkillAction) => void;
  run: (a: SkillAction) => void;
  share: (ids: string[], enabled: boolean) => void;
  review: (s: SkillEntry) => void;
  busy: boolean;
}) {
  const qc = useQueryClient();
  const { data, error } = useSkillDiscovery();
  const auto = data?.autoShare ?? false;
  const pending = Object.entries(data?.pending ?? {});
  function switchMode() {
    const action = {
      label: "自动共享新增技能",
      details:
        "今后从任一端新安装的个人技能将自动备份并共享给另一端，包括附带脚本。已有技能、待处理项和插件不会自动修改。遇到冲突会暂停，请仅安装可信技能。",
      run: async () => {
        qc.setQueryData(discoveryKey, await skillDiscovery(!auto));
        return auto ? "已关闭自动共享，仍会提示新技能。" : "已开启自动共享，仅对之后新增的技能生效。";
      },
    };
    if (auto) run(action);
    else ask(action);
  }
  return (
    <section className="glass-card overflow-hidden divide-y divide-divider text-xs" aria-label="自动发现">
      <header className="flex flex-wrap items-center gap-3 px-4 py-3">
        <span className="flex items-center gap-1.5 font-semibold">
          <Sparkles className="size-4 text-info" />
          自动发现
          {pending.length > 0 && <span className="text-info">{pending.length}</span>}
        </span>
        <p className="text-muted">{auto ? "新技能自动共享，冲突时提醒" : "新技能先提醒，由你决定是否共享"}</p>
        <div className="ml-auto flex items-center gap-2 text-secondary">
          <button
            type="button"
            aria-label="新技能系统通知"
            aria-pressed={!!data && !data.muted}
            title={data?.muted ? "开启新技能系统通知" : "静音新技能系统通知"}
            disabled={!data || busy}
            className="mr-1 rounded-md p-1 hover:bg-tint-hover"
            onClick={() =>
              run({
                label: "新技能系统通知",
                details: "",
                run: async () => {
                  const next = await skillDiscovery(undefined, undefined, !data?.muted);
                  qc.setQueryData(discoveryKey, next);
                  return next.muted ? "新技能通知已静音，仍会显示工具库角标。" : "已开启新技能系统通知。";
                },
              })
            }
          >
            {data?.muted ? <BellOff className="size-4" /> : <Bell className="size-4" />}
          </button>
          自动共享
          <SkillSwitch label="自动共享新增技能" on={auto} disabled={!data || busy} onClick={switchMode} />
        </div>
      </header>
      {error && (
        <p className="px-4 py-2 text-danger" role="alert">
          自动发现暂停 · {String(error)}
        </p>
      )}
      {pending.map(([id, item]) => {
        const entry = entries.find((s) => s.id === id);
        const guide = entry && !original ? skillGuide(entry, translations) : undefined;
        const source = item.source === "codex" ? "Codex" : "反重力";
        const needsReview = entry?.hasConflict || item.error;
        const bothInstalled = entry && entry.codexStatus !== "missing" && entry.agyStatus !== "missing";
        return (
          <div key={id} className="flex flex-wrap items-center gap-2 bg-tint px-4 py-3">
            <div className="min-w-32 flex-1">
              <p className="truncate font-semibold" title={id}>
                {guide && guide.title !== id ? guide.title + " · " + id : entry?.name || id}
              </p>
              {(guide?.summary || entry?.description) && (
                <p className="mt-1 line-clamp-2 break-words text-[11px] text-secondary">
                  {guide?.automatic && <span className="mr-1 text-muted">系统翻译 ·</span>}
                  {guide?.summary || entry?.description}
                </p>
              )}
              <p className={cn("mt-1 break-words text-[11px]", needsReview ? "text-warning" : "text-muted")}>
                {source} 新增 ·{" "}
                {item.error ??
                  (item.checking
                    ? "正在确认文件已写完"
                    : entry?.hasConflict
                      ? "存在冲突，请核对"
                      : "等待你的选择")}
              </p>
            </div>
            <button
              type="button"
              disabled={busy}
              className="glass-button px-2.5 py-1.5"
              onClick={() =>
                run({
                  label: "保持现状",
                  details: "",
                  run: async () => {
                    qc.setQueryData(discoveryKey, await skillDiscovery(undefined, id));
                    return "已保留原来的安装范围。";
                  },
                })
              }
            >
              {needsReview || bothInstalled ? "保持现状" : `仅保留在 ${source}`}
            </button>
            <button
              type="button"
              disabled={!entry || busy || item.checking}
              className="glass-primary rounded-lg px-3 py-1.5 disabled:opacity-50"
              onClick={() => entry && (needsReview ? review(entry) : share([id], true))}
            >
              {item.checking ? "检查中" : needsReview ? "核对版本" : "同时共享"}
            </button>
          </div>
        );
      })}
    </section>
  );
}
