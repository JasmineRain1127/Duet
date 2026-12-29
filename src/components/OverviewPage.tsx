import { AlertTriangle, Layers2 } from "lucide-react";
import type { DashboardSnapshot, ToolKind } from "../types";
import { CodexMark, GeminiMark } from "./BrandIcons";
import { HarnessQuotaBento } from "./QuotaCards";
import { UsageOverview } from "./UsageOverview";

export type HarnessView = ToolKind | "all";

const harnesses = [
  { id: "all", label: "全部", icon: Layers2 },
  { id: "codex", label: "Codex", icon: CodexMark },
  { id: "antigravity", label: "Antigravity", icon: GeminiMark },
] as const;

export function OverviewHeader({
  harness,
  onHarness,
}: {
  harness: HarnessView;
  onHarness: (harness: HarnessView) => void;
}) {
  return (
    <div className="mx-auto flex w-full max-w-[1680px] flex-wrap items-center justify-between gap-x-4 gap-y-2">
      <h1 className="text-[21px] font-semibold tracking-tight">额度与用量</h1>
      <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="额度与用量范围">
        {harnesses.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            type="button"
            aria-pressed={harness === id}
            onClick={() => onHarness(id)}
            className="glass-pill flex items-center gap-1.5 px-2.5 py-1 text-xs font-semibold"
          >
            <span className="grid size-4 place-items-center rounded-full bg-current/10">
              <Icon className="size-3" aria-hidden="true" />
            </span>
            {label}
          </button>
        ))}
      </div>
    </div>
  );
}

export function OverviewPage({
  snapshot,
  isRefreshing,
  harness,
}: {
  snapshot: DashboardSnapshot;
  isRefreshing: boolean;
  harness: HarnessView;
}) {
  const usage =
    harness === "codex"
      ? snapshot.codexUsage
      : harness === "antigravity"
        ? snapshot.agyUsage
        : snapshot.combinedUsage;

  return (
    <div className="@container/main flex min-h-full flex-col gap-3 @min-[960px]/main:gap-4">
      {snapshot.warnings.length === 1 && (
        <p className="flex items-center gap-2 rounded-lg border border-warning/15 bg-warning/[.08] px-3 py-1.5 text-xs text-warning">
          <AlertTriangle className="size-3.5 shrink-0" aria-hidden="true" />
          {snapshot.warnings[0]}
        </p>
      )}
      {snapshot.warnings.length > 1 && (
        <details className="rounded-lg border border-warning/15 bg-warning/[.08] px-3 py-1.5 text-xs text-warning">
          <summary className="cursor-pointer list-none [&::-webkit-details-marker]:hidden">
            <span className="inline-flex items-center gap-2">
              <AlertTriangle className="size-3.5 shrink-0" aria-hidden="true" />
              {`${snapshot.warnings.length} 条数据提示`}
            </span>
          </summary>
          <ul className="mt-1 space-y-1 pl-5">
            {snapshot.warnings.map((warning, index) => (
              <li key={index}>{warning}</li>
            ))}
          </ul>
        </details>
      )}

      <HarnessQuotaBento
        harness={harness}
        quotas={snapshot.quotas}
        agyAccounts={snapshot.agyAccounts}
        codexAccount={snapshot.codexAccount}
        isRefreshing={isRefreshing}
      />
      <UsageOverview usage={usage} harness={harness} refreshedAt={snapshot.refreshedAt} />
    </div>
  );
}
