import type {
  CollaborationActivity,
  CollaborationEpicStatus,
  CollaborationProgress,
  CollaborationProgressResponse,
  CollaborationTask,
} from "../types";

export const STALE_UNFINISHED_MS = 5 * 60 * 1000;
export const COLLABORATION_POLL_MS = 15_000;

export type TaskBadgeKind =
  | "accepted"
  | "closed"
  | "review_pending"
  | "needs_resubmit"
  | "paused"
  | "awaiting_finalize"
  | "running"
  | "blocked"
  | "deferred"
  | "waiting_deps"
  | "ready";

export interface TaskClassification {
  kind: TaskBadgeKind;
  label: string;
  spotlight: boolean;
  needsAttention: boolean;
  unmetDepends: string[];
}

export interface EnrichedTask extends CollaborationTask {
  classification: TaskClassification;
  depDetails: { id: string; title: string; satisfied: boolean }[];
}

export interface SnapshotFreshness {
  unconfirmed: boolean;
  reason: string | null;
  observedMs: number | null;
}

export interface ResolvedFeed {
  projects: CollaborationProgress[];
  unconfirmed: boolean;
  unavailableReason: string | null;
  staleProjectIds: ReadonlySet<string>;
}

export interface ActivityPresentation {
  activity: CollaborationActivity | "finished";
  label: string;
  tone: "info" | "muted" | "warning" | "neutral";
}

export type TaskFilter =
  | "all"
  | "attention"
  | "codex"
  | "antigravity"
  | "waiting"
  | "closed";

const ACTIVITY_LABELS: Record<
  CollaborationActivity,
  { label: string; tone: ActivityPresentation["tone"] }
> = {
  running: { label: "运行中", tone: "info" },
  idle: { label: "空闲", tone: "muted" },
  approval: { label: "等待确认", tone: "warning" },
  unknown: { label: "状态未知", tone: "neutral" },
};

export function deriveEpicStatusLabel(
  progress: Pick<CollaborationProgress, "status" | "verified" | "total" | "tasks">,
): string {
  if (progress.status === "closed") return "已完成";
  if (progress.total > 0 && progress.verified >= progress.total) return "待总验收";
  const hasProgress =
    progress.verified > 0 ||
    progress.tasks.some(
      (t) =>
        t.status === "in_progress" ||
        t.status === "closed" ||
        t.status === "blocked" ||
        t.status === "deferred",
    );
  if (progress.status === "in_progress" || hasProgress) return "协作中";
  return "待开始";
}

export function effectiveActivity(
  activity: CollaborationActivity,
  projectStatus: CollaborationEpicStatus,
  unconfirmed = false,
): ActivityPresentation {
  if (projectStatus === "closed") {
    return { activity: "finished", label: "本次已结束", tone: "neutral" };
  }
  if (unconfirmed) {
    return { activity: "unknown", label: ACTIVITY_LABELS.unknown.label, tone: "neutral" };
  }
  const meta = ACTIVITY_LABELS[activity] ?? ACTIVITY_LABELS.unknown;
  return { activity, ...meta };
}

export function assessFreshness(
  progress: Pick<CollaborationProgress, "status" | "observed_at">,
  nowMs = Date.now(),
): SnapshotFreshness {
  const observedMs = Date.parse(progress.observed_at);
  if (!Number.isFinite(observedMs)) {
    return { unconfirmed: true, reason: "更新时间无效，状态待确认", observedMs: null };
  }
  if (observedMs > nowMs) {
    return { unconfirmed: true, reason: "快照时间来自未来，状态待确认", observedMs };
  }
  if (progress.status !== "closed" && nowMs - observedMs > STALE_UNFINISHED_MS) {
    return { unconfirmed: true, reason: "超过 5 分钟未更新，状态待确认", observedMs };
  }
  return { unconfirmed: false, reason: null, observedMs };
}

function mergeProjectsById(
  currentProjects: CollaborationProgress[],
  previousProjects: CollaborationProgress[],
): { merged: CollaborationProgress[]; staleIds: Set<string> } {
  const byId = new Map<string, CollaborationProgress>();
  const staleIds = new Set<string>();
  for (const prev of previousProjects) {
    byId.set(prev.project, prev);
    staleIds.add(prev.project);
  }
  for (const item of currentProjects) {
    byId.set(item.project, item);
    staleIds.delete(item.project);
  }
  return { merged: Array.from(byId.values()), staleIds };
}

export function resolveProgressFeed(params: {
  current?: CollaborationProgressResponse;
  previous?: CollaborationProgressResponse | null;
  isError: boolean;
}): ResolvedFeed {
  const { current, previous, isError } = params;
  const cached = previous && previous.projects.length > 0 ? previous.projects : null;

  if (isError) {
    const staleIds = new Set((cached ?? []).map((p) => p.project));
    return {
      projects: cached ?? [],
      unconfirmed: true,
      unavailableReason: cached
        ? "状态待确认 · 暂无法读取最新进度，保留上次快照"
        : "状态待确认 · 暂无法读取协作进度",
      staleProjectIds: staleIds,
    };
  }

  if (current?.unavailable) {
    if (cached && current.projects.length > 0) {
      const { merged, staleIds } = mergeProjectsById(current.projects, cached);
      return {
        projects: merged,
        unconfirmed: true,
        unavailableReason: "状态待确认 · 部分项目读取受限，已保留受影响项目的上次快照",
        staleProjectIds: staleIds,
      };
    }
    const projects = current.projects.length > 0 ? current.projects : cached ?? [];
    const staleIds = new Set(projects.map((p) => p.project));
    return {
      projects,
      unconfirmed: true,
      unavailableReason: projects.length > 0
        ? "状态待确认 · 当前进度读取受限，保留已有快照"
        : "状态待确认 · 当前无法读取协作进度",
      staleProjectIds: staleIds,
    };
  }

  if (current) {
    if (current.projects.length === 0 && cached) {
      return {
        projects: cached,
        unconfirmed: true,
        unavailableReason: "状态待确认 · 暂未读取到新快照，保留上次结果",
        staleProjectIds: new Set(cached.map((p) => p.project)),
      };
    }
    return {
      projects: current.projects,
      unconfirmed: false,
      unavailableReason: null,
      staleProjectIds: new Set(),
    };
  }

  return {
    projects: cached ?? [],
    unconfirmed: false,
    unavailableReason: null,
    staleProjectIds: new Set(),
  };
}

export function selectProject(
  projects: CollaborationProgress[],
  selectedProjectId: string | null,
): CollaborationProgress | null {
  if (projects.length === 0) return null;
  if (selectedProjectId) {
    const matched = projects.find((item) => item.project === selectedProjectId);
    if (matched) return matched;
  }
  return projects.find((item) => item.status !== "closed") ?? projects[0];
}

function isTaskSatisfied(task: CollaborationTask | undefined): boolean {
  if (!task) return false;
  return task.status === "closed" && (task.review === "accepted" || task.review === null);
}

export function classifyTask(
  task: CollaborationTask,
  tasksById: ReadonlyMap<string, CollaborationTask>,
): TaskClassification {
  const unmetDepends = task.depends.filter((depId) => !isTaskSatisfied(tasksById.get(depId)));

  if (task.status === "closed") {
    return task.review === "accepted"
      ? { kind: "accepted", label: "已验收", spotlight: false, needsAttention: false, unmetDepends }
      : { kind: "closed", label: "已完成", spotlight: false, needsAttention: false, unmetDepends };
  }

  if (task.status === "in_progress") {
    if (task.review === "pending") {
      return {
        kind: "review_pending",
        label: "待复核",
        spotlight: true,
        needsAttention: true,
        unmetDepends,
      };
    }
    if (task.review === "changes") {
      return {
        kind: "needs_resubmit",
        label: "待修改重交",
        spotlight: true,
        needsAttention: true,
        unmetDepends,
      };
    }
    if (task.review === "paused") {
      return {
        kind: "paused",
        label: "已暂停",
        spotlight: true,
        needsAttention: true,
        unmetDepends,
      };
    }
    if (task.review === "accepted") {
      return {
        kind: "awaiting_finalize",
        label: "待关闭",
        spotlight: false,
        needsAttention: true,
        unmetDepends,
      };
    }
    return {
      kind: "running",
      label: "进行中",
      spotlight: false,
      needsAttention: false,
      unmetDepends,
    };
  }

  if (task.status === "blocked") {
    return {
      kind: "blocked",
      label: "已阻塞",
      spotlight: true,
      needsAttention: true,
      unmetDepends,
    };
  }

  if (task.status === "deferred") {
    return {
      kind: "deferred",
      label: "已延后",
      spotlight: false,
      needsAttention: true,
      unmetDepends,
    };
  }

  if (unmetDepends.length > 0) {
    return {
      kind: "waiting_deps",
      label: "等待前置",
      spotlight: false,
      needsAttention: false,
      unmetDepends,
    };
  }

  return {
    kind: "ready",
    label: "待认领",
    spotlight: false,
    needsAttention: false,
    unmetDepends,
  };
}

export function buildProjectViewModel(
  progress: CollaborationProgress,
  nowMs = Date.now(),
  feedUnconfirmed = false,
) {
  const tasksById = new Map<string, CollaborationTask>();
  for (const task of progress.tasks) {
    tasksById.set(task.id, task);
  }

  const enrichedTasks: EnrichedTask[] = progress.tasks.map((task) => ({
    ...task,
    classification: classifyTask(task, tasksById),
    depDetails: task.depends.map((depId) => {
      const target = tasksById.get(depId);
      return {
        id: depId,
        title: target?.title ?? depId,
        satisfied: isTaskSatisfied(target),
      };
    }),
  }));

  const freshness = assessFreshness(progress, nowMs);
  const unconfirmed = feedUnconfirmed || freshness.unconfirmed;
  const ratioPercent =
    progress.total > 0 ? Math.min(100, Math.round((progress.verified / progress.total) * 100)) : 0;

  return {
    epicStatusLabel: deriveEpicStatusLabel(progress),
    freshness,
    unconfirmed,
    ratioPercent,
    codexActivity: effectiveActivity(progress.agents.codex, progress.status, unconfirmed),
    agyActivity: effectiveActivity(progress.agents.antigravity, progress.status, unconfirmed),
    tasks: enrichedTasks,
    spotlightTasks: enrichedTasks.filter((t) => t.classification.spotlight),
    codexTasks: enrichedTasks.filter((t) => t.owner === "codex"),
    agyTasks: enrichedTasks.filter((t) => t.owner === "antigravity"),
    counts: {
      accepted: enrichedTasks.filter(
        (t) => t.classification.kind === "accepted" || t.classification.kind === "closed",
      ).length,
      reviewPending: enrichedTasks.filter((t) => t.classification.kind === "review_pending").length,
      needsResubmit: enrichedTasks.filter((t) => t.classification.kind === "needs_resubmit").length,
      blocked: enrichedTasks.filter(
        (t) => t.classification.kind === "blocked" || t.classification.kind === "paused",
      ).length,
      waitingDeps: enrichedTasks.filter((t) => t.classification.kind === "waiting_deps").length,
      running: enrichedTasks.filter(
        (t) => t.classification.kind === "running" || t.classification.kind === "awaiting_finalize",
      ).length,
      ready: enrichedTasks.filter((t) => t.classification.kind === "ready").length,
    },
  };
}

export function filterTasks(tasks: EnrichedTask[], filter: TaskFilter): EnrichedTask[] {
  switch (filter) {
    case "all":
      return tasks;
    case "attention":
      return tasks.filter((t) => t.classification.spotlight);
    case "codex":
      return tasks.filter((t) => t.owner === "codex");
    case "antigravity":
      return tasks.filter((t) => t.owner === "antigravity");
    case "waiting":
      return tasks.filter(
        (t) =>
          t.classification.kind === "waiting_deps" ||
          t.classification.kind === "ready" ||
          t.classification.kind === "running",
      );
    case "closed":
      return tasks.filter((t) => t.status === "closed");
  }
}
