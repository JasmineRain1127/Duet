import type { ToolKind } from "../types";

export const clients = ["codex", "antigravity"] as const;
export const clientNames = { codex: "Codex", antigravity: "Antigravity" };
export const projectColor = (id: number) => "p" + [9, 2, 3, 7, 1, 0][id % 6];
export const toolLabels = {
  commands: "终端命令",
  images: "查看图片",
  reads: "读取与检索",
  edits: "文件改动",
  mcp: "MCP",
  web: "网页与浏览",
  collaboration: "协作调度",
  generation: "图像生成",
  other: "其他工具",
};
export type ToolKey = keyof typeof toolLabels;
export const toolKeys = Object.keys(toolLabels) as ToolKey[];
type Counts = Record<ToolKey | "mcpNamed" | "mcpFailed", number>;
export interface Activity {
  activeDates: string[];
  hours: number[];
  mainSessions: number;
  unknownSessions: number;
  tokens: number;
  childTokens: number;
  tools: Counts;
  childTools: Counts;
}
export type ProjectRow = { name: string } & Record<ToolKind, Activity>;
export interface InsightsReport {
  through: string;
  week: ProjectRow[];
  month: ProjectRow[];
  warnings: string[];
}
export interface CloudWord {
  text: string;
  count: number;
  group: number;
  links: [number, number][];
}
export interface WordCloud {
  messages: number;
  words: CloudWord[];
  labels: string[];
  warnings: string[];
}

export const fmt = (n: number) => n.toLocaleString("zh-CN");
export const tokens = (n: number) =>
  n >= 1e8 ? `${(n / 1e8).toFixed(2)}亿` : n >= 1e4 ? `${(n / 1e4).toFixed(n >= 1e7 ? 0 : 1)}万` : fmt(n);
export const percent = (n: number, total: number) =>
  !total ? "—" : n && n / total < 0.001 ? "<0.1%" : ((100 * n) / total).toFixed(1) + "%";
export const width = (n: number, total: number) => (total > 0 ? (100 * n) / total : 0) + "%";
export type Source = ToolKind | "all";
export type Order = "tokens" | "messages" | "events";

export function aggregate(projects: ProjectRow[], source: Source, includeChildren: boolean) {
  const hours = Array<number>(24).fill(0);
  const active = new Set<string>();
  const totals: Counts = {
    commands: 0,
    images: 0,
    reads: 0,
    edits: 0,
    mcp: 0,
    web: 0,
    collaboration: 0,
    generation: 0,
    other: 0,
    mcpFailed: 0,
    mcpNamed: 0,
  };
  let mainSessions = 0,
    unknownSessions = 0,
    tokenCount = 0,
    childTokens = 0;
  for (const project of projects) {
    for (const client of clients) {
      if (source !== "all" && client !== source) continue;
      const row = project[client];
      row.hours.forEach((n, i) => (hours[i] += n));
      row.activeDates.forEach((d) => active.add(d));
      mainSessions += row.mainSessions;
      unknownSessions += row.unknownSessions;
      tokenCount += row.tokens;
      if (includeChildren) childTokens += row.childTokens;
      for (const k of Object.keys(totals) as (keyof Counts)[]) {
        totals[k] += row.tools[k] + (includeChildren ? row.childTools[k] : 0);
      }
    }
  }
  const messages = hours.reduce((a, b) => a + b, 0);
  const events = toolKeys.reduce((a, k) => a + totals[k], 0);
  return {
    messages,
    events,
    tokens: tokenCount + childTokens,
    childTokens,
    hours,
    activeDays: active.size,
    mainSessions,
    unknownSessions,
    tools: totals,
    available: !!(messages || events || tokenCount || childTokens),
  };
}
export type Totals = ReturnType<typeof aggregate>;
export type Sides = Record<ToolKind, Totals>;
export function byClient(rows: ProjectRow[], sub: boolean): Sides {
  return { codex: aggregate(rows, "codex", sub), antigravity: aggregate(rows, "antigravity", sub) };
}
export function slotCount(hours: number[], index: number, step: number) {
  return hours.slice(index * step, (index + 1) * step).reduce((a, b) => a + b, 0);
}
export function slotLabel(index: number, step: number) {
  const hour = (n: number) => String(n * step).padStart(2, "0") + ":00";
  return hour(index) + "–" + hour(index + 1);
}
