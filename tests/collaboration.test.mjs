import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import {
  assessFreshness,
  buildProjectViewModel,
  classifyTask,
  deriveEpicStatusLabel,
  effectiveActivity,
  filterTasks,
  resolveProgressFeed,
  selectProject,
  STALE_UNFINISHED_MS,
} from "../src/lib/collaboration.ts";

function sampleProgress(overrides = {}) {
  return {
    schema: 1,
    project: "a1b2c3d4e5f60718293a4b5c",
    project_name: "Duet",
    goal: "重做协作空间只读进度页",
    epic: "dx-root",
    status: "open",
    observed_at: "2026-12-29T08:40:00.000Z",
    verified: 1,
    total: 4,
    agents: {
      codex: "running",
      antigravity: "idle",
    },
    tasks: [
      {
        id: "dx-1",
        title: "后端快照读取",
        status: "closed",
        owner: "codex",
        review: "accepted",
        depends: [],
      },
      {
        id: "dx-2",
        title: "前端进度界面",
        status: "in_progress",
        owner: "antigravity",
        review: "pending",
        depends: ["dx-1"],
      },
      {
        id: "dx-3",
        title: "异常边界修复",
        status: "in_progress",
        owner: "codex",
        review: "changes",
        depends: ["dx-1"],
      },
      {
        id: "dx-4",
        title: "联调验收",
        status: "open",
        owner: null,
        review: null,
        depends: ["dx-2", "dx-3"],
      },
    ],
    ...overrides,
  };
}

test("deriveEpicStatusLabel infers active, ready-to-finish, open, and closed from subtasks", () => {
  // Beads leaves epic.status="open" until finish(); active child work must show 协作中.
  assert.equal(deriveEpicStatusLabel(sampleProgress({ status: "open" })), "协作中");
  assert.equal(
    deriveEpicStatusLabel(
      sampleProgress({
        status: "open",
        verified: 0,
        tasks: [
          { id: "dx-1", title: "t1", status: "open", owner: null, review: null, depends: [] },
        ],
      }),
    ),
    "待开始",
  );
  assert.equal(
    deriveEpicStatusLabel(sampleProgress({ status: "open", verified: 4, total: 4 })),
    "待总验收",
  );
  assert.equal(deriveEpicStatusLabel(sampleProgress({ status: "closed", verified: 4 })), "已完成");
});

test("freshness marks unfinished stale (>5m), future, or invalid timestamps as unconfirmed", () => {
  const now = Date.parse("2026-12-29T08:45:00.000Z");
  const fresh = sampleProgress({ observed_at: new Date(now - 60_000).toISOString() });
  assert.equal(assessFreshness(fresh, now).unconfirmed, false);

  const staleUnfinished = sampleProgress({
    status: "open",
    observed_at: new Date(now - STALE_UNFINISHED_MS - 1).toISOString(),
  });
  assert.equal(assessFreshness(staleUnfinished, now).unconfirmed, true);

  const closedOld = sampleProgress({
    status: "closed",
    observed_at: new Date(now - STALE_UNFINISHED_MS * 10).toISOString(),
  });
  assert.equal(assessFreshness(closedOld, now).unconfirmed, false);

  const fromFuture = sampleProgress({
    status: "closed",
    observed_at: new Date(now + 10_000).toISOString(),
  });
  assert.equal(assessFreshness(fromFuture, now).unconfirmed, true);

  const invalid = sampleProgress({ observed_at: "not-a-date" });
  assert.equal(assessFreshness(invalid, now).unconfirmed, true);
});

test("activity shows unknown when unconfirmed/stale and finished when closed", () => {
  assert.equal(effectiveActivity("running", "open", false).activity, "running");
  assert.equal(effectiveActivity("running", "open", true).activity, "unknown");
  assert.equal(effectiveActivity("running", "open", true).label, "状态未知");
  assert.equal(effectiveActivity("running", "closed", false).label, "本次已结束");
  assert.equal(effectiveActivity("idle", "closed", false).label, "本次已结束");
  assert.equal(effectiveActivity("approval", "in_progress", false).label, "等待确认");

  const staleVm = buildProjectViewModel(
    sampleProgress({ observed_at: "2026-12-29T08:00:00.000Z" }),
    Date.parse("2026-12-29T08:45:00.000Z"),
  );
  assert.equal(staleVm.unconfirmed, true);
  assert.equal(staleVm.codexActivity.label, "状态未知");
});

test("resolveProgressFeed merges multi-project snapshots and preserves data on error or transient empty", () => {
  const p1 = sampleProgress({ project: "111111111111111111111111", project_name: "A" });
  const p2 = sampleProgress({ project: "222222222222222222222222", project_name: "B" });
  const previous = { projects: [p1, p2], unavailable: false };

  const onError = resolveProgressFeed({ previous, isError: true });
  assert.equal(onError.unconfirmed, true);
  assert.equal(onError.projects.length, 2);
  assert.equal(onError.projects[0].observed_at, p1.observed_at);
  assert.match(onError.unavailableReason, /状态待确认/);

  // Partial failure: p1 refreshed, p2 missing under unavailable=true -> keep p2 from cache.
  const p1Updated = sampleProgress({
    project: "111111111111111111111111",
    project_name: "A",
    verified: 2,
  });
  const onPartial = resolveProgressFeed({
    current: { projects: [p1Updated], unavailable: true },
    previous,
    isError: false,
  });
  assert.equal(onPartial.unconfirmed, true);
  assert.equal(onPartial.projects.length, 2);
  assert.equal(onPartial.projects.find((p) => p.project === p1.project)?.verified, 2);
  assert.equal(onPartial.projects.find((p) => p.project === p2.project)?.project_name, "B");
  assert.equal(onPartial.staleProjectIds.has(p2.project), true);
  assert.equal(onPartial.staleProjectIds.has(p1.project), false);

  // Transient empty after having data must preserve prior snapshot and mark unconfirmed.
  const transientEmpty = resolveProgressFeed({
    current: { projects: [], unavailable: false },
    previous,
    isError: false,
  });
  assert.equal(transientEmpty.unconfirmed, true);
  assert.equal(transientEmpty.projects.length, 2);
  assert.equal(transientEmpty.projects[0].observed_at, p1.observed_at);
});

test("spotlight highlights blockers, pending reviews, and resubmits while leaving normal waiting in details", () => {
  const now = Date.parse("2026-12-29T08:41:00.000Z");
  const vm = buildProjectViewModel(sampleProgress(), now);
  assert.equal(vm.ratioPercent, 25);
  assert.equal(vm.counts.accepted, 1);
  assert.equal(vm.counts.reviewPending, 1);
  assert.equal(vm.counts.needsResubmit, 1);
  assert.equal(vm.counts.waitingDeps, 1);
  assert.deepEqual(
    vm.spotlightTasks.map((t) => [t.id, t.classification.kind]),
    [
      ["dx-2", "review_pending"],
      ["dx-3", "needs_resubmit"],
    ],
  );
  assert.deepEqual(filterTasks(vm.tasks, "codex").map((t) => t.id), ["dx-1", "dx-3"]);
  assert.deepEqual(filterTasks(vm.tasks, "antigravity").map((t) => t.id), ["dx-2"]);
  assert.deepEqual(filterTasks(vm.tasks, "waiting").map((t) => t.id), ["dx-4"]);

  const map = new Map(vm.tasks.map((t) => [t.id, t]));
  assert.deepEqual(classifyTask(vm.tasks[3], map).unmetDepends, ["dx-2", "dx-3"]);
});

test("selectProject supports multi-project switching and prefers active project by default", () => {
  const closedProj = sampleProgress({ project: "111111111111111111111111", status: "closed" });
  const activeProj = sampleProgress({ project: "222222222222222222222222", status: "open" });
  assert.equal(selectProject([closedProj, activeProj], null)?.project, activeProj.project);
  assert.equal(
    selectProject([closedProj, activeProj], closedProj.project)?.project,
    closedProj.project,
  );
  assert.equal(selectProject([closedProj], "missing")?.project, closedProj.project);
  assert.equal(selectProject([], null), null);
});

test("legacy DiscussPage and discuss APIs are completely removed and replaced by read-only collaboration", () => {
  const root = path.resolve(import.meta.dirname, "..");
  assert.equal(fs.existsSync(path.join(root, "src/components/DiscussPage.tsx")), false);
  const apiText = fs.readFileSync(path.join(root, "src/lib/api.ts"), "utf8");
  assert.equal(/discuss/i.test(apiText), false);
  assert.match(apiText, /invoke<CollaborationProgressResponse>\("get_collaboration_progress"\)/);
  assert.match(apiText, /duet:\/\/collaboration-changed/);

  const pageText = fs.readFileSync(path.join(root, "src/components/CollaborationPage.tsx"), "utf8");
  assert.equal(/startDiscussRoom|interjectDiscussRoom|deleteDiscussRoom|stopDiscussRoom/.test(pageText), false);
  assert.equal(/<(textarea|form)\b/i.test(pageText), false);
  assert.equal(/formatTimeZh\(/.test(pageText), false);
});
