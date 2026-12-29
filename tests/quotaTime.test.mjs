// Run with node --test tests/quotaTime.test.mjs on Node 22.18+.
import test from "node:test";
import assert from "node:assert/strict";
import {
  agyReadingLabel,
  countdownParts,
  quotaTimes,
  syncIssueLabel,
  formatCodexPlanLabel,
  formatCompactCountdown,
  formatTrayResetSummary,
  isCodexProPlan,
  recoveryView,
  resolveCodexWindowKeys,
} from "../src/lib/quotaTime.ts";

const now = Date.parse("2026-12-12T20:12:00+08:00");
const at = (seconds) => new Date(now + seconds * 1000).toISOString();
const pool = "Gemini";
test("联网暂停、会话额度和用量读取分别提示", () => {
  const pause = "Codex 额度联网查询超时（连续 6 次），12/26 00:57:10 前暂停联网查询";
  const local = [{ tool: "codex", source: "codex-session" }, { tool: "antigravity", source: "pinland" }];
  assert.equal(syncIssueLabel(pause, local), "Codex 联网查询暂缓 · 使用会话额度");
  assert.equal(syncIssueLabel(pause, []), "Codex 联网查询暂缓 · 等待额度更新");
  assert.equal(syncIssueLabel(pause, [{ tool: "codex", source: "app-server" }]), "Codex 联网查询暂缓 · 保留上次额度");
  assert.equal(syncIssueLabel(pause.replace("Codex", "Antigravity"), local), "反重力 联网查询暂缓 · 使用 PINland 额度");
  assert.equal(syncIssueLabel("Codex 用量读取失败", local), "Codex 本机用量读取失败");
  assert.equal(syncIssueLabel("Codex 个人资料更新失败，沿用上次记录", local), "Codex 个人资料更新失败");
  assert.equal(syncIssueLabel("读取本机额度失败", local), "本机额度读取失败");
});
function snapshot(short, weekly, forecast) {
  return {
    quotas: [
      { group: "Gemini Models", window: "5h", remainingPercent: short, resetsAt: at(2460) },
      { group: "Gemini Models", window: "weekly", remainingPercent: weekly, resetsAt: at(219600) },
    ],
    forecasts: [{ pool, ...forecast }],
  };
}

test("翻页钟按天、小时、分钟切换单位", () => {
  for (const [seconds, major, minor, majorUnit, minorUnit] of [
    [219600, 2, 13, "天", "小时"],
    [86400, 1, 0, "天", "小时"],
    [86399, 23, 59, "小时", "分钟"],
    [3600, 1, 0, "小时", "分钟"],
    [3599, 59, 59, "分钟", "秒"],
    [1, 0, 1, "分钟", "秒"],
  ]) {
    assert.deepEqual(countdownParts(seconds), { major, minor, majorUnit, minorUnit });
  }
});

test("等待真正耗尽的额度，两项耗尽时第一次重置后继续等待", () => {
  const both = snapshot(0, 0, { blocked: true, at: at(219600) });
  assert.equal(recoveryView(both, pool, now).detail, "需等周额度重置");
  assert.equal(recoveryView(both, pool, now + 2460000).seconds, 219600 - 2460);
  assert.equal(recoveryView(both, pool, now + 219600000).status, "预计已恢复");
  const short = snapshot(0, 7, { blocked: true, at: at(2460) });
  assert.equal(recoveryView(short, pool, now).detail, "需等 5 小时额度重置");
  const week = snapshot(10, 0, { blocked: true, at: at(219600) });
  assert.equal(recoveryView(week, pool, now).detail, "需等周额度重置");
});

test("可用账号按顺序提示两次重置，漏记消耗时不保证可用", () => {
  const account = snapshot(35, 5, { blocked: false, at: at(2460), laterAt: at(219600) });
  assert.equal(recoveryView(account, pool, now).tone, "available");
  assert.equal(recoveryView(account, pool, now).at, at(2460));
  assert.equal(recoveryView(account, pool, now + 2460000).at, at(219600));
  account.hasUnrecordedActivity = true;
  assert.equal(recoveryView(account, pool, now).detail, "余量待确认");
});

test("无快照、不同模型池、未知时间和满额状态分别处理", () => {
  const account = snapshot(0, 0, { blocked: true, at: null });
  assert.equal(recoveryView(account, pool, now).status, "待确认");
  assert.equal(recoveryView(account, "Claude & GPT", now).status, "待同步");
  account.quotas.pop();
  assert.equal(recoveryView(account, pool, now).status, "待同步");
  const full = snapshot(100, 100, { blocked: false, at: null });
  assert.equal(recoveryView(full, pool, now).status, "可用");
});

test("Codex 订阅识别与 Pro 单窗口自适应", () => {
  assert.equal(isCodexProPlan("pro"), true);
  assert.equal(isCodexProPlan("pro_monthly"), true);
  assert.equal(isCodexProPlan("plus"), false);

  assert.deepEqual(formatCodexPlanLabel({ planType: "pro" }), {
    badge: "Pro",
    full: "ChatGPT Pro",
  });
  assert.deepEqual(formatCodexPlanLabel({ planType: "plus" }), {
    badge: "Plus",
    full: "ChatGPT Plus",
  });
  assert.deepEqual(formatCodexPlanLabel({ authType: "api_key" }), {
    badge: "API",
    full: "OpenAI API",
  });

  // Plus with 2 windows keeps 5h + weekly
  assert.deepEqual(
    resolveCodexWindowKeys([{ window: "weekly" }, { window: "5h" }], "plus"),
    ["5h", "weekly"],
  );
  // Pro with weekly-only returns single ["weekly"]
  assert.deepEqual(resolveCodexWindowKeys([{ window: "weekly" }], "pro"), ["weekly"]);
  // Pro with empty cache defaults to ["weekly"], Plus defaults to ["5h", "weekly"]
  assert.deepEqual(resolveCodexWindowKeys([], "pro"), ["weekly"]);
  assert.deepEqual(resolveCodexWindowKeys([], "plus"), ["5h", "weekly"]);
  // Monthly-only falls back to ["monthly"]
  assert.deepEqual(resolveCodexWindowKeys([{ window: "monthly" }], "pro"), ["monthly"]);
});

test("紧凑倒计时按天/小时/分钟格式化", () => {
  assert.equal(formatCompactCountdown(null, now, 100), "满额");
  assert.equal(formatCompactCountdown(null, now, 40), "—");
  assert.equal(formatCompactCountdown(at(-10), now, 40), "待确认");
  assert.equal(formatCompactCountdown(at(2 * 86400 + 12 * 3600), now), "2d12h");
  assert.equal(formatCompactCountdown(at(2 * 86400), now), "2d");
  assert.equal(formatCompactCountdown(at(4 * 3600 + 44 * 60), now), "4h44m");
  assert.equal(formatCompactCountdown(at(4 * 3600), now), "4h");
  assert.equal(formatCompactCountdown(at(12 * 60), now), "12m");
  assert.equal(formatCompactCountdown(at(10), now), "1m");
});

test("小窗重置时间平时只显示 5h，周额度低于 5% 时切为每周重置时间", () => {
  const fiveHAt = at(3 * 3600 + 57 * 60);
  const weekAt = at(6 * 86400 + 15 * 3600);

  // 周额度 >= 5%（含正好 5%）时只显示 5h 倒计时（不带 "5h" 前缀）
  assert.deepEqual(
    formatTrayResetSummary(
      [
        { window: "5h", remainingPercent: 28, resetsAt: fiveHAt },
        { window: "weekly", remainingPercent: 88, resetsAt: weekAt },
      ],
      ["5h", "weekly"],
      now,
    ),
    { text: "3h57m 后重置", isWeeklyWarning: false },
  );
  assert.deepEqual(
    formatTrayResetSummary(
      [
        { window: "5h", remainingPercent: 50, resetsAt: fiveHAt },
        { window: "weekly", remainingPercent: 5, resetsAt: weekAt },
      ],
      ["5h", "weekly"],
      now,
    ),
    { text: "3h57m 后重置", isWeeklyWarning: false },
  );
  assert.deepEqual(
    formatTrayResetSummary(
      [
        { window: "5h", remainingPercent: 100, resetsAt: null },
        { window: "weekly", remainingPercent: 90, resetsAt: weekAt },
      ],
      ["5h", "weekly"],
      now,
    ),
    { text: "满额", isWeeklyWarning: false },
  );

  // 周额度 < 5%（如 4.9% 或 0%）切为每周重置并高亮预警
  assert.deepEqual(
    formatTrayResetSummary(
      [
        { window: "5h", remainingPercent: 100, resetsAt: null },
        { window: "weekly", remainingPercent: 4.9, resetsAt: weekAt },
      ],
      ["5h", "weekly"],
      now,
    ),
    { text: "每周 6d15h 后重置", isWeeklyWarning: true },
  );
  assert.deepEqual(
    formatTrayResetSummary(
      [
        { window: "5h", remainingPercent: 0, resetsAt: fiveHAt },
        { window: "weekly", remainingPercent: 0, resetsAt: weekAt },
      ],
      ["5h", "weekly"],
      now,
    ),
    { text: "每周 6d15h 后重置", isWeeklyWarning: true },
  );

  // 已过重置时间的旧周额度不触发，回退显示 5h
  assert.deepEqual(
    formatTrayResetSummary(
      [
        { window: "5h", remainingPercent: 80, resetsAt: fiveHAt },
        { window: "weekly", remainingPercent: 2, resetsAt: at(-60) },
      ],
      ["5h", "weekly"],
      now,
    ),
    { text: "3h57m 后重置", isWeeklyWarning: false },
  );

  // Codex Pro 单周窗口始终显示每周
  assert.deepEqual(
    formatTrayResetSummary(
      [{ window: "weekly", remainingPercent: 60, resetsAt: weekAt }],
      ["weekly"],
      now,
    ),
    { text: "每周 6d15h 后重置", isWeeklyWarning: false },
  );
  assert.deepEqual(
    formatTrayResetSummary(
      [{ window: "weekly", remainingPercent: 4, resetsAt: weekAt }],
      ["weekly"],
      now,
    ),
    { text: "每周 6d15h 后重置", isWeeklyWarning: true },
  );

  // 空数据
  assert.deepEqual(formatTrayResetSummary([], ["5h", "weekly"], now), {
    text: "等待同步",
    isWeeklyWarning: false,
  });
});

test("each provider keeps its own last confirmed reading", () => {
  const date = new Date(2026, 11, 18, 14, 30, 15);
  const row = (tool, age) => ({ tool, fetchedAt: new Date(+date - age * 1000).toISOString() });
  const rows = [row("codex", 0), row("antigravity", 120), row("codex", 60)];
  assert.equal(quotaTimes(rows, date), "Codex 14:30:15 · 反重力 14:28:15");
  assert.equal(quotaTimes(rows.slice(0, 1), date, true), "Codex 14:30 · 反重力 待同步");
  assert.equal(quotaTimes([row("codex", 86400)], date), "Codex 12/17 14:30 · 反重力 待同步");
});

test("反重力以源时间区分本机、待更新、联网结果和备用快照", () => {
  const account = { isActive: true, updatedAt: at(0), quotas: [{ source: "agy-prism" }] };
  assert.equal(agyReadingLabel(account, now), "本机");
  assert.equal(agyReadingLabel(account, now + 1800_000), "待更新");
  assert.equal(agyReadingLabel({ ...account, isActive: false }, now + 1800_000), "快照");
  assert.equal(agyReadingLabel({ ...account, quotas: [{ source: "agy-cli" }] }, now), "查询");
  assert.equal(agyReadingLabel({ ...account, updatedAt: null }, now), "待同步");
});

test("PINland 按实际报告时间标记过期，周额度耗尽时不依赖 5 小时记录", () => {
  const a = { ...snapshot(80, 0, { blocked: true, at: at(219600) }), updatedAt: at(0), isActive: true };
  a.quotas.shift();
  a.quotas[0].source = "pinland";
  assert.equal(agyReadingLabel(a, now + 179_999), "PINland");
  assert.equal(agyReadingLabel(a, now + 180_000), "待更新");
  assert.equal(agyReadingLabel({ ...a, isActive: false }, now + 180_000), "快照");
  assert.equal(recoveryView(a, pool, now).detail, "需等周额度重置");
  assert.equal(recoveryView(a, pool, now).seconds, 219600);
  a.quotas[0].remainingPercent = 0.2;
  assert.equal(recoveryView(a, pool, now).status, "待同步");
});
