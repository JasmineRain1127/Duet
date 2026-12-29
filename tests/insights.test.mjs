import { test } from "node:test";
import assert from "node:assert/strict";
import { aggregate, byClient, percent, slotLabel, slotCount, toolKeys } from "../src/lib/insights.ts";
import { focusWords, layoutWords } from "../src/lib/wordCloudLayout.ts";

function activity(day, messages, tokens, childTokens) {
  const counts = Object.fromEntries([...toolKeys, "mcpFailed", "mcpNamed"].map((k) => [k, 0]));
  const hours = Array(24).fill(0);
  hours[12] = messages;
  return {
    activeDates: [day],
    hours,
    tokens,
    childTokens,
    mainSessions: 1,
    unknownSessions: 0,
    tools: { ...counts, mcp: 3, mcpFailed: 1, mcpNamed: 2 },
    childTools: { ...counts, commands: 4 },
  };
}

test("source and subtask filters keep user activity independent and deduplicate days", () => {
  const rows = [
    { name: "A", codex: activity("2026-11-29", 2, 30, 10), antigravity: activity("2026-11-29", 3, 20, 6) },
    { name: "B", codex: activity("2026-11-29", 5, 10, 5), antigravity: activity("2026-11-30", 7, 7, 4) },
  ];
  const withChildren = aggregate(rows, "all", true),
    direct = aggregate(rows, "all", false);
  assert.equal(withChildren.tokens, 92);
  assert.equal(direct.tokens, 67);
  assert.equal(withChildren.childTokens, 25);
  assert.equal(withChildren.messages, 17);
  assert.equal(withChildren.activeDays, 2);
  assert.equal(withChildren.mainSessions, 4);
  assert.deepEqual(withChildren.hours, direct.hours);
  assert.equal(direct.events, 12); // Failure counts and naming metadata are subsets of MCP events.
  assert.equal(withChildren.events, 28);
  assert.equal(withChildren.tools.mcpFailed, 4);
  const split = byClient(rows, true);
  assert.equal(split.codex.activeDays, 1);
  assert.equal(split.codex.tokens, 55);
  assert.equal(split.antigravity.messages, 10);
  assert.equal(aggregate(rows.slice(0, 1), "codex", false).tokens, 30);
});

test("empty projects and local-time labels handle zero activity and midnight", () => {
  assert.equal(aggregate([], "all", true).available, false);
  assert.equal(percent(0, 0), "—");
  assert.equal(percent(1, 5000), "<0.1%");
  assert.equal(slotLabel(3, 6), "18:00–24:00");
  assert.equal(slotLabel(0, 1), "00:00–01:00");
  const hours = Array.from({ length: 24 }, (_, i) => i);
  assert.equal(slotCount(hours, 2, 6), 12 + 13 + 14 + 15 + 16 + 17);
});

function noCollisions(marks, width, height) {
  for (const [i, a] of marks.entries()) {
    assert.ok(a.x >= a.w / 2 - 0.02 && a.y >= a.h / 2 - 0.02);
    assert.ok(a.x + a.w / 2 <= width + 0.02 && a.y + a.h / 2 <= height + 0.02);
    for (const b of marks.slice(i + 1)) {
      assert.ok(
        Math.abs(a.x - b.x) >= (a.w + b.w) / 2 - 0.02 || Math.abs(a.y - b.y) >= (a.h + b.h) / 2 - 0.02,
        "words " + a.index + " and " + b.index + " overlap",
      );
    }
  }
}

test("cloud and selected peers stay inside the plot at narrow, default and expanded sizes", () => {
  const words = Array.from(
    "模型 文件 项目 Codex 数据 代码 测试 规则 对话 论文 设计 训练 额度 AI Windows 实验 编码 版本 工具 速度 UI Gemini 会话 中文 Antigravity 文档 错误 排版 设计师 图像 视频 边界 Token 账号 设置".split(
      " ",
    ),
    (text, i) => ({
      text,
      count: Math.floor(200 / (1 + i * 0.12)),
      group: i % 3,
      links: Array.from({ length: 8 }, (_, j) => [(i + 1 + j) % 35, 10 - j]),
    }),
  );
  const measure = (s) => Array.from(s).reduce((n, c) => n + (c.charCodeAt(0) < 128 ? 0.63 : 1), 0);
  assert.deepEqual(layoutWords([], 230, 185, measure), []);
  for (const [w, h] of [
    [210, 175],
    [310, 195],
    [402, 245],
    [850, 390],
  ]) {
    const base = layoutWords(words, w, h, measure);
    assert.ok(base.length > 20);
    if (w > 310) assert.equal(base.length, words.length);
    noCollisions(base, w, h);
    for (const { index } of base) {
      const selected = focusWords(words, base, index, w, h);
      const ids = new Set([index, ...selected.links.map(([i]) => i)]);
      assert.ok(ids.size <= 6);
      const peers = selected.marks.filter((m) => ids.has(m.index));
      assert.equal(peers.length, ids.size);
      noCollisions(peers, w, h);
    }
  }
});

test("dense clouds keep readable labels and reveal more terms on expansion", () => {
  const words = Array.from({ length: 180 }, (_, i) => ({
    text: i % 12 === 3 ? "Antigravity" : i % 8 === 5 ? "关键词" : "词条",
    count: Math.round(220 / (1 + i * 0.08)),
    group: i % 3,
    links: Array.from({ length: 10 }, (_, j) => [(i + 1 + j) % 180, 12 - j]),
  }));
  const measure = (s) => (s === "Antigravity" ? 5.6 : s.length);
  let previous = 0;
  for (const [w, h, minimum] of [
    [220, 175, 40],
    [312, 195, 65],
    [400, 250, 95],
    [760, 345, 165],
  ]) {
    const marks = layoutWords(words, w, h, measure);
    assert.ok(marks.length >= minimum && marks.length > previous);
    previous = marks.length;
    assert.ok(marks.every((m) => m.size >= 11.5));
    assert.ok(marks[0].size > marks.at(-1).size * 1.8);
    assert.equal(marks[0].index, 0);
    assert.ok(Math.abs(marks[0].x - w / 2) <= 1 && Math.abs(marks[0].y - h / 2) < h * 0.03);
    // Preserve the rounded silhouette even at the densest setting.
    assert.ok(marks.every(({ x, y }) => Math.abs(x / w - 0.5) < 0.4 || Math.abs(y / h - 0.5) < 0.4));
    assert.ok(marks.reduce((a, m) => a + m.w * m.h, 0) > w * h * 0.7);
    noCollisions(marks, w, h);
    for (const { index } of marks) {
      const focus = focusWords(words, marks, index, w, h);
      const peers = new Set([index, ...focus.links.map(([j]) => j)]);
      noCollisions(
        focus.marks.filter((m) => peers.has(m.index)),
        w,
        h,
      );
    }
  }
});

test("only short Chinese terms weave vertically between horizontal labels", () => {
  const labels =
    "模型 文件 项目 Codex 数据 代码 测试 规则 对话 论文 设计 训练 额度 AI Windows 实验 编码 版本 工具 速度 UI Gemini 会话 中文 Antigravity 文档 错误 排版 设计师 图像 视频 边界 Token 账号 设置 神经网络 反重力 AI模型 子代理".split(
      " ",
    );
  const words = labels.map((text, i) => ({
    text,
    count: Math.round(200 / (1 + 0.1 * i)),
    group: i % 3,
    links: [[(i + 1) % labels.length, 5]],
  }));
  const measure = (s) => [...s].reduce((n, c) => n + (c.charCodeAt(0) < 128 ? 0.6 : 1), 0);
  for (const [w, h] of [
    [312, 196],
    [758, 322],
  ]) {
    const marks = layoutWords(words, w, h, measure);
    assert.deepEqual(layoutWords(words, w, h, measure), marks);
    const columns = marks.filter((m) => m.vertical);
    assert.ok(columns.length >= 4 && columns.length < marks.length / 2);
    assert.ok(columns.some((m) => m.index < 10));
    for (const [i, col] of columns.entries()) {
      assert.ok(col.index >= 3);
      assert.match(words[col.index].text, /^[\u4e00-\u9fff]{2,3}$/u);
      assert.ok(col.h >= col.size * words[col.index].text.length && col.h > col.w);
      for (const other of columns.slice(i + 1)) {
        const sideGap = Math.abs(col.x - other.x) - (col.w + other.w) / 2;
        const endGap = Math.abs(col.y - other.y) - (col.h + other.h) / 2;
        assert.ok(sideGap >= Math.min(col.size, other.size) || endGap > 0, "adjacent columns read across");
      }
      const focus = focusWords(words, marks, col.index, w, h);
      assert.ok(focus.marks.find((m) => m.index === col.index).vertical);
    }
    noCollisions(marks, w, h);
  }
});
