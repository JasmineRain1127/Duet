import { useQueryClient } from "@tanstack/react-query";
import { Bell, BellOff, Sparkles } from "lucide-react";
import { mcpDiscovery } from "../lib/api";
import { mcpDiscoveryKey, useMcpDiscovery } from "../lib/mcpDiscovery";
import { cn } from "../lib/format";
import { SkillSwitch, type SkillAction as Action } from "./SkillDiscoveryPanel";
import type { McpServerEntry, McpServerSpec } from "../types";

function specSummary(spec: McpServerSpec | null | undefined): string {
  if (!spec) return "";
  if (spec.transport === "stdio") {
    return [spec.command, ...spec.args].filter(Boolean).join(" ");
  }
  return spec.url ?? "";
}

export function McpDiscoveryPanel({
  entries,
  ask,
  run,
  share,
  review,
  busy,
}: {
  entries: McpServerEntry[];
  ask: (a: Action) => void;
  run: (a: Action) => void;
  share: (ids: string[], enabled: boolean) => void;
  review: (entry: McpServerEntry) => void;
  busy: boolean;
}) {
  const qc = useQueryClient();
  const { data, error } = useMcpDiscovery();
  const auto = data?.autoShare ?? false;
  const pending = Object.entries(data?.pending ?? {});

  function switchMode() {
    const action: Action = {
      label: "自动共享新增 MCP",
      details:
        "今后任一端新增个人 MCP 时，将自动写入 ~/.duet/mcp/registry.json 并同步给另一端（跳过宿主内置、单向桥接与 Antigravity 不支持的 SSE）。遇到参数冲突会暂停核对。",
      run: async () => {
        qc.setQueryData(mcpDiscoveryKey, await mcpDiscovery(!auto));
        return auto ? "已关闭自动共享，仍会提示新 MCP。" : "已开启自动共享，仅对之后新增的 MCP 生效。";
      },
    };
    if (auto) run(action);
    else ask(action);
  }

  return (
    <section className="glass-card overflow-hidden divide-y divide-divider text-xs" aria-label="MCP 自动发现">
      <header className="flex flex-wrap items-center gap-3 px-4 py-3">
        <span className="flex items-center gap-1.5 font-semibold">
          <Sparkles className="size-4 text-info" />
          自动发现
          {pending.length > 0 && <span className="text-info">{pending.length}</span>}
        </span>
        <p className="text-muted">
          {auto ? "新个人 MCP 自动同步双端，冲突或 SSE 时提醒" : "新个人 MCP 先提醒，由你决定是否共享"}
        </p>
        <div className="ml-auto flex items-center gap-2 text-secondary">
          <button
            type="button"
            aria-label="新 MCP 系统通知"
            aria-pressed={!!data && !data.muted}
            title={data?.muted ? "开启新 MCP 系统通知" : "静音新 MCP 系统通知"}
            disabled={!data || busy}
            className="mr-1 rounded-md p-1 hover:bg-tint-hover"
            onClick={() =>
              run({
                label: "新 MCP 系统通知",
                details: "",
                run: async () => {
                  const next = await mcpDiscovery(undefined, undefined, !data?.muted);
                  qc.setQueryData(mcpDiscoveryKey, next);
                  return next.muted ? "新 MCP 通知已静音，仍会显示工具库角标。" : "已开启新 MCP 系统通知。";
                },
              })
            }
          >
            {data?.muted ? <BellOff className="size-4" /> : <Bell className="size-4" />}
          </button>
          自动共享
          <SkillSwitch label="自动共享新增 MCP" on={auto} disabled={!data || busy} onClick={switchMode} />
        </div>
      </header>

      {error && (
        <p className="px-4 py-2 text-danger" role="alert">
          MCP 自动发现暂停 · {String(error)}
        </p>
      )}

      {pending.map(([id, item]) => {
        const entry = entries.find((m) => m.id === id);
        const source = item.source === "codex" ? "Codex" : "反重力";
        const needsReview = Boolean(entry?.hasConflict || item.error);
        const bothConfigured = Boolean(entry && entry.codexConfigured && entry.agyConfigured);
        const summary = specSummary(entry?.codexSpec ?? entry?.agySpec ?? entry?.ssotSpec);

        return (
          <div key={id} className="flex flex-wrap items-center gap-2 bg-tint px-4 py-3">
            <div className="min-w-32 flex-1">
              <p className="truncate font-mono font-semibold text-ink" title={id}>
                {id}
              </p>
              {summary && (
                <p className="mt-1 truncate font-mono text-[11px] text-secondary" title={summary}>
                  {summary}
                </p>
              )}
              <p className={cn("mt-1 break-words text-[11px]", needsReview ? "text-warning" : "text-muted")}>
                {source} 新增 · {item.error ?? (entry?.hasConflict ? "两端参数不同，请核对" : "等待你的选择")}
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
                    qc.setQueryData(mcpDiscoveryKey, await mcpDiscovery(undefined, id));
                    return "已保留原来的安装范围。";
                  },
                })
              }
            >
              {needsReview || bothConfigured ? "保持现状" : `仅保留在 ${source}`}
            </button>
            <button
              type="button"
              disabled={!entry || busy}
              className="glass-primary rounded-lg px-3 py-1.5 disabled:opacity-50"
              onClick={() => entry && (needsReview ? review(entry) : share([id], true))}
            >
              {needsReview ? "核对参数" : "同时共享"}
            </button>
          </div>
        );
      })}
    </section>
  );
}
