import test from "node:test";
import assert from "node:assert/strict";
import { calendarMonth, dateLabel, localDay, nextMidnight, usageDay, modelBreakdown, presetRange, rangeDays, rangeError, rangeTitle, shiftDay, trendPoints, trendScale, trendTicks, officialDayCount, tokenSource, pointForTool } from "../src/lib/usageRange.ts";

test("official bar totals are independent of model rows and per-client estimates", () => {
  const date = "2026-12-21";
  const rows = [{
    ...day(date), totalTokens: 276597427, codexTokens: 276597357, localTokens: 84721193, codexOfficial: true,
    models: [
      { tool: "codex", model: "gpt-6.3-astra", total: 82175491, estimatedCostUsd: 44 },
      { tool: "codex", model: "codex-auto-review", total: 2545632, estimatedCostUsd: null },
      { tool: "antigravity", model: "gemini", total: 70, estimatedCostUsd: 2 },
    ],
  }];
  const [both] = trendPoints(rows, { from: date, to: date });
  const codex = pointForTool(both, "codex");
  assert.equal(codex.totalTokens, 276597357);
  assert.equal(codex.localTokens, 84721123);
  assert.equal(codex.unpricedTokens, 2545632);
  assert.equal(codex.agyTokens, 0);
  assert.equal(codex.officialDays, 1);
  const agy = pointForTool(both, "antigravity");
  assert.equal(agy.localTokens, 70);
  assert.equal(agy.codexOfficial, false);
  assert.equal(agy.officialDays, 0);
  assert.equal(codex.totalTokens + agy.totalTokens, both.totalTokens);
  assert.equal(codex.localTokens + agy.localTokens, both.localTokens);
});

test("label uncovered, sparse and mixed profile days without shifting day boundaries", () => {
  const range = { from: "2026-12-20", to: "2026-12-26" };
  const profile = { firstDate: "2026-03-11", through: "2026-12-25" };
  assert.equal(officialDayCount(range, null), 0);
  assert.equal(officialDayCount(range, profile), 6);
  const points = trendPoints([], range, profile);
  assert.deepEqual(points.map(b => b.officialDays), [1, 1, 1, 1, 1, 1, 0]);
  assert.equal(tokenSource(0, 1, "codex"), "本机记录");
  assert.equal(tokenSource(1, 1, "codex"), "Codex 官方");
  assert.equal(tokenSource(6, 7, "all"), "Codex 官方与本机 · 反重力本机");
  assert.equal(tokenSource(5, 5, "antigravity"), "本机记录");
  const [group] = trendPoints([], { ...range, to: "2027-02-01" }, profile);
  assert.equal(group.officialDays, 6);
});

test("hover uses only that date, keeps exact counts and sorts by the active metric", () => {
  const from = "2026-11-30", to = "2026-12-01";
  const models = [
    { tool: "codex", model: "gpt-6.2-astra", total: 2347078, estimatedCostUsd: 2.9017184 },
    { tool: "codex", model: "gpt-6.2-sol", total: 11366368, estimatedCostUsd: 3.254208 },
  ];
  const next = [
    { tool: "codex", model: "gpt-6.2-astra", total: 4524472, estimatedCostUsd: 8.223 },
    { tool: "codex", model: "gpt-6.2-sol", total: 2048640, estimatedCostUsd: 0.791 },
  ];
  const records = [{ ...day(from), models }, { ...day(to), models: next }];
  const [first, second, empty] = trendPoints(records, { from, to: "2026-12-02" });
  const rows = modelBreakdown(first.models, "tokens");
  assert.deepEqual(rows.map(r => r.total), [11366368, 2347078]);
  assert.equal(rows.reduce((sum, r) => sum + r.total, 0), 13713446);
  assert.equal(modelBreakdown(second.models, "cost")[0].estimatedCostUsd, 8.223);
  assert.deepEqual(empty.models, []);
  assert.deepEqual(records[0].models, models);
});

test("grouped hover combines identical models across tools without pricing missing models as zero", () => {
  const from = "2026-11-01";
  const records = [
    { ...day(from), models: [
      { model: "shared", tool: "codex", total: 10, estimatedCostUsd: 1 },
      { model: "other", tool: "codex", total: 90, estimatedCostUsd: null },
    ] },
    { ...day("2026-11-02"), models: [{ model: "shared", tool: "antigravity", total: 42, estimatedCostUsd: 3 }] },
  ];
  const [point] = trendPoints(records, { from, to: "2026-12-31" });
  assert.equal(point.end, "2026-11-07");
  assert.deepEqual(modelBreakdown(point.models, "cost"), [
    { model: "shared", total: 52, estimatedCostUsd: 4 },
    { model: "other", total: 90, estimatedCostUsd: null },
  ]);
  assert.equal(modelBreakdown(point.models, "tokens")[0].model, "other");
  assert.equal(records[0].models[0].total, 10);
});

test("rolling ranges include the local day and cross year boundaries", () => {
  const today = localDay(new Date(2026, 11, 19, 0, 5));
  assert.deepEqual(presetRange("today", today), { from: "2026-12-19", to: today });
  assert.deepEqual(presetRange("seven", today), { from: "2026-12-13", to: today });
  assert.equal(presetRange("thirty", today).from, "2026-11-20");
  assert.equal(presetRange("seven", "2027-01-04").from, "2026-12-29");
  assert.equal(dateLabel(presetRange("today", "2027-01-04")), "2027-01-04");
  assert.equal(shiftDay("2024-03-01", -1), "2024-02-29");
});

test("UTC calendar uses UTC midnight for presets, including the year boundary", () => {
  const time = new Date("2026-01-01T01:00:00+08:00");
  assert.equal(usageDay(time, true), "2025-12-31");
  assert.equal(usageDay(time, false), localDay(time));
  assert.equal(presetRange("seven", usageDay(time, true)).from, "2025-12-25");
  assert.equal(nextMidnight(time, true), Date.parse("2026-01-01T00:00:00Z"));
  assert.equal(nextMidnight(time, false), new Date(time.getFullYear(), time.getMonth(), time.getDate() + 1).getTime());
});

test("custom ranges include both dates, allow a single day and reject incomplete or inverted ranges", () => {
  const check = (from, to) => rangeError({ from, to }, "2026-12-19");
  assert.equal(check("2026-01-01", "2026-12-19"), null);
  assert.equal(check("2026-12-19", "2026-12-19"), null);
  assert.ok(check("2026-12-18", "2026-12-17"));
  assert.ok(check("", "2026-12-17"));
  assert.ok(check("2026-12-17", "2026-12-20"));
  assert.ok(check("2026-02-29", "2026-12-19"));
});

test("picker uses local date labels, starts on Monday and counts both endpoints", () => {
  const october = calendarMonth("2026-10");
  assert.equal(october.leading, 3);
  assert.equal(october.dates.at(-1), "2026-10-31");
  assert.equal(calendarMonth("2024-02").dates.length, 29);
  assert.equal(calendarMonth("2027-01").previous, "2026-12");
  assert.equal(calendarMonth("2026-12").next, "2027-01");
  const range = { from: "2026-10-01", to: "2026-12-19" };
  assert.equal(rangeDays(range), 80);
  assert.equal(rangeTitle(range), "2026年10月1日 – 12月19日");
  assert.equal(rangeTitle({ ...range, from: "2026-12-17" }), "2026年12月17日 – 19日");
  assert.equal(rangeTitle({ ...range, to: range.from }), "2026年10月1日");
  assert.equal(rangeTitle({ ...range, to: "2027-01-03" }), "2026年10月1日 – 2027年1月3日");
});

const day = (date) => ({
  date, totalTokens: 100, codexTokens: 30, agyTokens: 70, unpricedTokens: 10,
  totalCostUsd: 3, codexCostUsd: 1, agyCostUsd: 2,
});

test("80-day custom chart labels all 12 groups at normal width and drills into the final 3 days", () => {
  const range = { from: "2026-10-01", to: "2026-12-19" };
  const records = Array.from({ length: 80 }, (_, i) => day(shiftDay(range.from, i)));
  const bars = trendPoints(records, range);
  assert.equal(bars.length, 12);
  assert.equal(trendTicks(bars, 540).length, 12);
  const narrow = trendTicks(bars, 322);
  assert.ok(narrow.length < 12);
  assert.ok(narrow.slice(1).every((tick, i) => tick.index - narrow[i].index >= 2));
  assert.equal(trendTicks(bars, 540).at(-1).label, "12/17");
  const last = bars.at(-1);
  const slice = trendPoints(records, { from: last.date, to: last.end });
  assert.deepEqual(slice.map(d => d.date), ["2026-12-17", "2026-12-18", "2026-12-19"]);
  for (const key of ["totalTokens", "totalCostUsd", "unpricedTokens", "agyTokens", "codexCostUsd"]) {
    assert.equal(slice.reduce((n, d) => n + d[key], 0), last[key]);
  }
  assert.equal(trendScale(273.41), 300);
  assert.equal(trendScale(0), 0);
});

test("short charts label each day and longer charts keep the first and last dates", () => {
  const seven = trendPoints([], presetRange("seven", "2026-12-19"));
  assert.deepEqual(trendTicks(seven).map(t => t.label), ["12/13", "12/14", "12/15", "12/16", "12/17", "12/18", "12/19"]);
  const month = trendTicks(trendPoints([], presetRange("thirty", "2026-12-19")));
  assert.equal(month.length, 5);
  assert.deepEqual(month[0], { index: 0, label: "11/20" });
  assert.deepEqual(month.at(-1), { index: 29, label: "12/19" });
  const custom = trendTicks(trendPoints([], { from: "2026-11-01", to: "2026-12-19" }));
  assert.equal(custom.at(-1).label, "12/19");
  const years = trendTicks(trendPoints([], { from: "2025-11-01", to: "2026-12-19" }));
  assert.equal(years[0].label, "25/11");
  assert.equal(years.at(-1).label, "26/12");
});

test("the trend fills gaps and preserves missing prices, both tool totals and the last day", () => {
  const records = ["2026-01-01", "2026-10-31", "2026-11-02", "2026-11-03"].map(day);
  const days = trendPoints(records, { from: "2026-10-31", to: "2026-11-02" });
  assert.deepEqual(days.map(d => d.totalTokens), [100, 0, 100]);
  assert.deepEqual(days.map(d => d.unpricedTokens), [10, 0, 10]);
  const long = trendPoints(records, { from: "2025-01-01", to: "2026-11-03" });
  assert.ok(long.length <= 45);
  assert.equal(long.at(-1).end, "2026-11-03");
  for (const key of Object.keys(records[0]).filter(key => key !== "date")) {
    assert.equal(long.reduce((sum, d) => sum + d[key], 0), records.length * records[0][key]);
  }
});
