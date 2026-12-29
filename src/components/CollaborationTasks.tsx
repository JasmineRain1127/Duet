import { useId, useState } from "react";
import {
  Check,
  CheckCircle2,
  ChevronRight,
  Circle,
  Clock3,
  Eye,
  Lock,
  PauseCircle,
  PlayCircle,
  RotateCcw,
} from "lucide-react";
import { CodexMark, GeminiMark } from "./BrandIcons";
import type { EnrichedTask, TaskBadgeKind } from "../lib/collaboration";
import { cn } from "../lib/format";
import "./CollaborationTasks.css";

function TaskStatusIcon({ kind }: { kind: TaskBadgeKind }) {
  switch (kind) {
    case "accepted":
    case "closed":
      return <CheckCircle2 className="size-3.5 shrink-0" aria-hidden="true" />;
    case "review_pending":
      return <Eye className="size-3.5 shrink-0" aria-hidden="true" />;
    case "needs_resubmit":
      return <RotateCcw className="size-3.5 shrink-0" aria-hidden="true" />;
    case "paused":
      return <PauseCircle className="size-3.5 shrink-0" aria-hidden="true" />;
    case "awaiting_finalize":
    case "running":
      return <PlayCircle className="size-3.5 shrink-0" aria-hidden="true" />;
    case "blocked":
    case "waiting_deps":
      return <Lock className="size-3.5 shrink-0" aria-hidden="true" />;
    case "deferred":
      return <Clock3 className="size-3.5 shrink-0" aria-hidden="true" />;
    case "ready":
      return <Circle className="size-3.5 shrink-0" aria-hidden="true" />;
  }
}

function TaskOwner({ owner }: { owner: EnrichedTask["owner"] }) {
  if (owner === "codex") {
    return (
      <span className="duet-ctask-owner" data-owner="codex">
        <CodexMark className="duet-ctask-owner-mark" />
        <span>Codex</span>
      </span>
    );
  }
  if (owner === "antigravity") {
    return (
      <span className="duet-ctask-owner" data-owner="antigravity">
        <GeminiMark className="duet-ctask-owner-mark" />
        <span>Antigravity</span>
      </span>
    );
  }
  return (
    <span className="duet-ctask-owner is-unassigned" data-owner="none">
      <span>未认领</span>
    </span>
  );
}

/**
 * Compact, keyboard-accessible read-only task list designed to live inside a
 * flush `glass-card` provided by CollaborationPage (`--collab-inset` horizontal padding).
 */
export function CollaborationTasks({ tasks }: { tasks: EnrichedTask[] }) {
  const baseId = useId();
  const [expandedIds, setExpandedIds] = useState<ReadonlySet<string>>(() => new Set());

  const toggleTaskDeps = (taskId: string) => {
    setExpandedIds((prev) => {
      const next = new Set(prev);
      if (next.has(taskId)) {
        next.delete(taskId);
      } else {
        next.add(taskId);
      }
      return next;
    });
  };

  return (
    <ul className="duet-ctasks" role="list">
      {tasks.map((task) => {
        const deps = task.depDetails;
        const hasDeps = deps.length > 0;
        const unmetCount = task.classification.unmetDepends.length;
        const hasUnmet = unmetCount > 0;
        const isExpanded = hasDeps && expandedIds.has(task.id);
        const panelId = `${baseId}-deps-${task.id}`;
        const depLabel = hasUnmet ? `还差 ${unmetCount} 项前置` : `${deps.length} 项前置已完成`;

        return (
          <li
            key={task.id}
            className="duet-ctask-row"
            data-kind={task.classification.kind}
          >
            <div className="duet-ctask-row__grid">
              <span className="duet-ctask-status" data-kind={task.classification.kind}>
                <TaskStatusIcon kind={task.classification.kind} />
                <span>{task.classification.label}</span>
              </span>

              <div className="duet-ctask-main">
                <span className="duet-ctask-title">{task.title}</span>

                {hasDeps && (
                  <button
                    type="button"
                    aria-expanded={isExpanded}
                    aria-controls={panelId}
                    onClick={() => toggleTaskDeps(task.id)}
                    className={cn(
                      "duet-ctask-dep-toggle",
                      hasUnmet ? "is-unmet" : "is-satisfied",
                    )}
                  >
                    <ChevronRight
                      className={cn("duet-ctask-chevron size-3.5 shrink-0", isExpanded && "is-open")}
                      aria-hidden="true"
                    />
                    <span>{depLabel}</span>
                    <span className="sr-only">
                      ：{task.id} {task.title}
                    </span>
                  </button>
                )}
              </div>

              <div className="duet-ctask-meta">
                <TaskOwner owner={task.owner} />
                <span className="duet-ctask-id" title={task.id}>
                  {task.id}
                </span>
              </div>
            </div>

            {hasDeps && (
              <div id={panelId} className="duet-ctask-deps-panel" hidden={!isExpanded}>
                <ul className="duet-ctask-deps-list" role="list" aria-label={`${task.title} 的前置任务`}>
                  {deps.map((dep) => (
                    <li
                      key={dep.id}
                      className={cn(
                        "duet-ctask-dep-item",
                        dep.satisfied ? "is-satisfied" : "is-unmet",
                      )}
                    >
                      <span className="duet-ctask-dep-state" aria-hidden="true">
                        {dep.satisfied ? (
                          <Check className="size-3 shrink-0" />
                        ) : (
                          <Clock3 className="size-3 shrink-0" />
                        )}
                      </span>
                      <span className="duet-ctask-dep-state-label">
                        {dep.satisfied ? "已完成" : "未完成"}
                      </span>
                      <span className="duet-ctask-dep-id" title={dep.id}>
                        {dep.id}
                      </span>
                      <span className="duet-ctask-dep-title">{dep.title}</span>
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}
