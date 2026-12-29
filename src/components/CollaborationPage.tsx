import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  CircleDashed,
  Clock3,
  Eye,
  FolderClosed,
  GitBranch,
  ListFilter,
  UsersRound,
} from "lucide-react";
import { CodexIcon, GeminiMark } from "./BrandIcons";
import { CollaborationTasks } from "./CollaborationTasks";
import { getCollaborationProgress, subscribeCollaborationUpdates } from "../lib/api";
import {
  buildProjectViewModel,
  COLLABORATION_POLL_MS,
  filterTasks,
  resolveProgressFeed,
  selectProject,
  type ActivityPresentation,
  type EnrichedTask,
  type TaskFilter,
} from "../lib/collaboration";
import { formatDateTimeZh } from "../lib/format";
import type { CollaborationProgress, CollaborationProgressResponse } from "../types";
import "./CollaborationPage.css";

const CACHE_QUERY_KEY = ["collaboration-progress-cache"] as const;
type Owner = "codex" | "antigravity";
type Status = Exclude<TaskFilter, Owner>;
type ProjectView = ReturnType<typeof buildProjectViewModel>;

const filters: { id: Status; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "waiting", label: "进行与等待" },
  { id: "attention", label: "需关注" },
  { id: "closed", label: "已验收" },
];

function projectName(project: CollaborationProgress) {
  return project.project_name || project.project.slice(0, 8);
}

function pendingCounts(tasks: EnrichedTask[]) {
  const counts = new Map<string, number>();
  for (const task of tasks) {
    if (task.status === "closed") continue;
    const { label } = task.classification;
    counts.set(label, (counts.get(label) ?? 0) + 1);
  }
  return [...counts];
}

function ProgressDial({ project, percent }: { project: CollaborationProgress; percent: number }) {
  const { verified, total } = project;
  return (
    <div
      className="duet-collab-dial"
      role="progressbar"
      aria-label="已验收任务进度"
      aria-valuemin={0}
      aria-valuemax={total || 1}
      aria-valuenow={verified}
      aria-valuetext={total ? `共 ${total} 项，已验收 ${verified} 项` : "暂无任务"}
    >
      <svg viewBox="0 0 104 104" fill="none" aria-hidden="true">
        <circle cx="52" cy="52" r="46" stroke="var(--glass-edge)" strokeWidth="7" />
        {verified > 0 && (
          <circle
            cx="52" cy="52" r="46" stroke="currentColor" strokeWidth="7"
            transform="rotate(-90 52 52)" pathLength="100"
            strokeDasharray={`${percent} 100`} strokeLinecap="round"
          />
        )}
      </svg>
      <strong>{percent}<small>%</small></strong>
      <span>验收进度</span>
    </div>
  );
}

function AgentSummary({ owner, activity, tasks }: {
  owner: Owner;
  activity: ActivityPresentation;
  tasks: EnrichedTask[];
}) {
  const name = owner === "codex" ? "Codex" : "Antigravity";
  const completed = tasks.filter((t) => t.status === "closed").length;
  const pending = pendingCounts(tasks);
  return (
    <section className="duet-collab-agent" aria-label={`${name} 负责工作`}>
      {owner === "codex" ? <CodexIcon /> : (
        <span className="duet-collab-star"><GeminiMark className="size-6" /></span>
      )}
      <div>
        <h3>{name}</h3>
        <p>
          {tasks.length === 0 ? "暂未认领" : `已完成 ${completed} / ${tasks.length} 项`}
          {pending.map(([label, count]) => ` · ${label} ${count} 项`)}
        </p>
      </div>
      <span className="duet-collab-activity" data-tone={activity.tone}>
        {activity.label}
      </span>
    </section>
  );
}

function Summary({ project, view }: { project: CollaborationProgress; view: ProjectView }) {
  const done = project.status === "closed";
  const pending = pendingCounts(view.tasks);
  return (
    <section className="glass-card duet-collab-overview" aria-label="协作目标与验收进度">
      <div className="duet-collab-hero" data-finished={done}>
        <svg className="duet-collab-ribbon" viewBox="0 0 480 144" preserveAspectRatio="none" fill="none" aria-hidden="true">
          {Array.from({ length: 14 }, (_, i) => (
            <path key={i} d={`M0 ${125 + i * 3} C158 ${-95 + i * 4} 260 ${292 - i * 10} 480 ${-52 + i * 7}`} />
          ))}
        </svg>
        <div className="duet-collab-intro">
          <div className="duet-collab-context">
            <span className="duet-collab-state">
              {done ? <CheckCircle2 size={14} aria-hidden="true" /> : <CircleDashed size={14} aria-hidden="true" />}
              {view.epicStatusLabel}
            </span>
            <code className="truncate" title={project.epic}>{project.epic}</code>
          </div>
          <h2>{project.goal}</h2>
          <ul className="duet-collab-counts" aria-label="任务状态统计">
            <li>已验收 <strong>{project.verified}</strong> / {project.total}</li>
            {pending.map(([label, count]) => (
              <li key={label}>{label} <strong>{count}</strong></li>
            ))}
          </ul>
        </div>
        <ProgressDial project={project} percent={view.ratioPercent} />
      </div>
      <div className="duet-collab-agents">
        <AgentSummary owner="codex" activity={view.codexActivity} tasks={view.codexTasks} />
        <AgentSummary owner="antigravity" activity={view.agyActivity} tasks={view.agyTasks} />
      </div>
    </section>
  );
}

function taskRank({ classification, status }: EnrichedTask) {
  if (classification.spotlight) return 0;
  if (status === "in_progress") return 1;
  return status === "closed" ? 3 : 2;
}

function TaskPanel({ tasks }: { tasks: EnrichedTask[] }) {
  const [status, setStatus] = useState<Status>("all");
  const [owner, setOwner] = useState<Owner | "all">("all");
  const assigned = filterTasks(tasks, owner);
  const attention = filterTasks(assigned, "attention").length;
  const visible = [...filterTasks(assigned, status)].sort((a, b) => taskRank(a) - taskRank(b));
  const filtering = status !== "all" || owner !== "all";
  return (
    <section className="glass-card duet-collab-tasks" aria-label="任务与前置依赖明细">
      <div className="duet-collab-toolbar">
        <h2>任务清单 <span>{filtering ? `${visible.length} / ${tasks.length}` : tasks.length}</span></h2>
        <div className="duet-collab-filters" role="group" aria-label="按状态筛选任务">
          {filters.map(({ id, label }) => (
            <button key={id} type="button" aria-pressed={status === id} onClick={() => setStatus(id)}>
              {label}
              {id === "attention" && attention > 0 && <span>{attention}</span>}
            </button>
          ))}
        </div>
        <label className="duet-collab-picker" data-active={owner !== "all"}>
          <UsersRound size={14} aria-hidden="true" />
          <select
            value={owner}
            aria-label="按负责人筛选任务"
            onChange={(e) => setOwner(e.target.value as Owner | "all")}
          >
            <option value="all">全部成员</option>
            <option value="codex">Codex</option>
            <option value="antigravity">Antigravity</option>
          </select>
          <ChevronDown size={13} aria-hidden="true" />
        </label>
      </div>
      {visible.length > 0 ? (
        <CollaborationTasks tasks={visible} />
      ) : (
        <div className="duet-collab-empty">
          <ListFilter size={22} aria-hidden="true" />
          <p>{filtering ? "没有匹配的任务" : "还没有任务"}</p>
          {filtering && <button type="button" onClick={() => { setOwner("all"); setStatus("all"); }}>清除筛选</button>}
        </div>
      )}
    </section>
  );
}

export function CollaborationPage() {
  const qc = useQueryClient();
  const [selectedProjectId, setSelectedProjectId] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const query = useQuery({
    queryKey: ["collaboration-progress"],
    queryFn: getCollaborationProgress,
    networkMode: "always",
    refetchInterval: COLLABORATION_POLL_MS,
  });

  const cachedFeed = qc.getQueryData<CollaborationProgressResponse>(CACHE_QUERY_KEY) ?? null;

  useEffect(() => {
    if (query.data && query.data.projects.length > 0) {
      const merged = resolveProgressFeed({
        current: query.data,
        previous: qc.getQueryData<CollaborationProgressResponse>(CACHE_QUERY_KEY) ?? null,
        isError: false,
      });
      qc.setQueryData<CollaborationProgressResponse>(CACHE_QUERY_KEY, {
        projects: merged.projects,
        unavailable: false,
      });
    }
  }, [qc, query.data]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    subscribeCollaborationUpdates(() => {
      setNowMs(Date.now());
      void qc.invalidateQueries({ queryKey: ["collaboration-progress"] });
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => {
        // Keep 15s polling alive when event subscription is unavailable.
      });

    const clock = window.setInterval(() => setNowMs(Date.now()), COLLABORATION_POLL_MS);
    return () => {
      active = false;
      unlisten?.();
      window.clearInterval(clock);
    };
  }, [qc]);

  const feed = resolveProgressFeed({
    current: query.data,
    previous: cachedFeed,
    isError: query.isError,
  });
  const activeProject = selectProject(feed.projects, selectedProjectId);
  const projectFeedUnconfirmed =
    feed.unconfirmed &&
    (feed.staleProjectIds.size === 0 ||
      (activeProject ? feed.staleProjectIds.has(activeProject.project) : true));
  const viewModel = activeProject
    ? buildProjectViewModel(activeProject, Math.max(query.dataUpdatedAt, nowMs), projectFeedUnconfirmed)
    : null;
  const isUnconfirmed = Boolean(projectFeedUnconfirmed || viewModel?.unconfirmed);
  const unconfirmedReason =
    (projectFeedUnconfirmed ? feed.unavailableReason : null) ??
    viewModel?.freshness.reason ??
    null;
  return (
    <div className="duet-collab-page">
      <header className="duet-collab-header">
        <h1>协作空间</h1>
        {activeProject && (
          <div className="duet-collab-project">
            <FolderClosed size={15} aria-hidden="true" />
            {feed.projects.length > 1 ? (
              <label className="duet-collab-picker" title={projectName(activeProject)}>
                <select
                  aria-label="切换协作项目"
                  value={activeProject.project}
                  onChange={(e) => setSelectedProjectId(e.target.value)}
                >
                  {feed.projects.map((project) => (
                    <option key={project.project} value={project.project}>
                      {projectName(project)} · {project.verified}/{project.total}
                    </option>
                  ))}
                </select>
                <ChevronDown size={14} aria-hidden="true" />
              </label>
            ) : (
              <span className="truncate" title={projectName(activeProject)}>{projectName(activeProject)}</span>
            )}
          </div>
        )}
        <div className="duet-collab-meta">
          <span><Eye size={14} aria-hidden="true" />只读</span>
          {activeProject && (
            <span title={activeProject.observed_at}>
              <Clock3 size={13} aria-hidden="true" />
              更新于 {formatDateTimeZh(activeProject.observed_at)}
            </span>
          )}
        </div>
      </header>
      {isUnconfirmed && (
        <div role="status" className="duet-collab-banner">
          <AlertTriangle className="shrink-0" size={16} aria-hidden="true" />
          {unconfirmedReason || "状态待确认"}
        </div>
      )}
      {activeProject && viewModel ? (
        <>
          <Summary project={activeProject} view={viewModel} />
          <TaskPanel key={`${activeProject.project}:${activeProject.epic}`} tasks={viewModel.tasks} />
        </>
      ) : (
        <section className="glass-card duet-collab-empty" role="status">
          <GitBranch size={28} aria-hidden="true" />
          {query.isLoading ? (
            <p>正在读取协作进度…</p>
          ) : isUnconfirmed ? (
            <p>请检查本地协作数据目录是否可访问。</p>
          ) : (
            <>
              <h2>暂无协作项目</h2>
              <p>在 Codex 或 Antigravity 里说「你们一起做」，就能在这里查看协作进度。</p>
            </>
          )}
        </section>
      )}
    </div>
  );
}
