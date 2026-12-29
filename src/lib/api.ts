import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  BackupEntry,
  BackupPruneReport,
  BridgeStatus,
  CollaborationProgressResponse,
  DashboardSnapshot,
  DiffLine,
  DuetSettings,
  ImportAllReport,
  McpAgentRulesStatus,
  McpDiscovery,
  McpInventory,
  McpServerEntry,
  McpServerSpec,
  RulesDraft,
  RulesPair,
  SkillsInventory,
  SkillDiscovery,
  ShareReport,
  ToolKind,
  PriceStatus,
  UsageReport,
} from "../types";
import type { DateRange } from "./usageRange";
import type { InsightsReport, WordCloud } from "./insights";

export function fetchUsageInsights(): Promise<InsightsReport> {
  return invoke<InsightsReport>("get_usage_insights");
}

export function fetchInsightCloud(): Promise<WordCloud> {
  return invoke<WordCloud>("get_insight_cloud");
}

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

const EMPTY_SUMMARY = {
  todayTokens: 0,
  sevenDayTokens: 0,
  thirtyDayTokens: 0,
  todayCostUsd: 0,
  sevenDayCostUsd: 0,
  thirtyDayCostUsd: 0,
  unpricedTokens30d: 0,
  daily: [],
  byModel: [],
};

const FALLBACK_SNAPSHOT: DashboardSnapshot = {
  quotas: [],
  agyAccounts: [
    {
      id: "primary",
      label: "主账号",
      isActive: true,
      quotas: [],
      updatedAt: null,
      boundEmail: null,
      hasUnrecordedActivity: false,
      forecasts: [],
    },
    {
      id: "secondary",
      label: "备用账号",
      isActive: false,
      quotas: [],
      updatedAt: null,
      boundEmail: null,
      hasUnrecordedActivity: false,
      forecasts: [],
    },
  ],
  activeAgyAccountId: "primary",
  codexAccount: null,
  codexUsage: EMPTY_SUMMARY,
  agyUsage: EMPTY_SUMMARY,
  combinedUsage: EMPTY_SUMMARY,
  warnings: [],
  refreshedAt: new Date().toISOString(),
  quotaUpdatedAt: null,
};

const DEFAULT_SETTINGS: DuetSettings = {
  alertThresholds: [20, 5],
  notificationsEnabled: true,
  recoverySince: {},
  earlyReminder: false,
  agySidecarFastQuota: true,
  agyAutoNetwork: false,
  localOnlyAutoRefresh: false,
};

export async function fetchSnapshot(): Promise<DashboardSnapshot> {
  if (!isTauriRuntime()) return FALLBACK_SNAPSHOT;
  return invoke<DashboardSnapshot>("get_snapshot");
}

export async function fetchUsageReport(tool: ToolKind | "all", range: DateRange, utc = false): Promise<UsageReport> {
  if (!isTauriRuntime()) return { daily: [], byModel: [], totalTokens: 0, localTokens: 0, codexProfile: null, totalCostUsd: 0, unpricedTokens: 0 };
  return invoke<UsageReport>("get_usage_report", { tool: tool === "all" ? null : tool, ...range, utc });
}

export async function refreshPrices(force = false): Promise<PriceStatus> {
  if (!isTauriRuntime()) return { updatedAt: null, failed: false };
  return invoke<PriceStatus>("refresh_prices", { force });
}

export async function fetchRefreshing(): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>("get_refreshing");
}

export async function triggerRefresh(force = true): Promise<DashboardSnapshot> {
  if (!isTauriRuntime()) return FALLBACK_SNAPSHOT;
  return invoke<DashboardSnapshot>("refresh_snapshot", { force });
}

export async function fetchSettings(): Promise<DuetSettings> {
  if (!isTauriRuntime()) return DEFAULT_SETTINGS;
  return invoke<DuetSettings>("get_settings");
}

export async function saveSettings(settings: DuetSettings): Promise<DuetSettings> {
  if (!isTauriRuntime()) return settings;
  return invoke<DuetSettings>("update_settings", { settings });
}

export async function setActiveAgyAccount(
  accountId: string,
  refreshNow = false,
): Promise<DashboardSnapshot> {
  if (!isTauriRuntime()) return FALLBACK_SNAPSHOT;
  return invoke<DashboardSnapshot>("set_active_agy_account", {
    accountId,
    refreshNow,
  });
}

export async function upsertAgyAccount(
  id: string | null,
  label: string,
): Promise<DashboardSnapshot> {
  if (!isTauriRuntime()) return FALLBACK_SNAPSHOT;
  return invoke<DashboardSnapshot>("upsert_agy_account", { id, label });
}

export async function deleteAgyAccount(
  accountId: string,
): Promise<DashboardSnapshot> {
  if (!isTauriRuntime()) return FALLBACK_SNAPSHOT;
  return invoke<DashboardSnapshot>("delete_agy_account", { accountId });
}

export async function subscribeSnapshotUpdates(
  onSnapshot: (snap: DashboardSnapshot) => void,
  onRefreshing: (busy: boolean) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  const u1 = await listen<DashboardSnapshot>("duet://snapshot-updated", (e) => {
    onSnapshot(e.payload);
  });
  const u2 = await listen<boolean>("duet://refresh-state", (e) => {
    onRefreshing(e.payload);
  });
  return () => {
    u1();
    u2();
  };
}

// --- Phase 3: Skills / MCP / Rules ---

export function installLocalSkill(folder: string, targets: ToolKind[]) {
  return invoke<string>("install_local_skill", { folder, targets });
}

export function detachSkill(id: string, tool: ToolKind) {
  return invoke<void>("detach_skill", { id, tool });
}

export type TranslationResult = {
  status: "ready" | "partial" | "missingLanguages" | "unsupported" | "failed" | "timeout";
  translations: Record<string, string>;
};

export function translateSkillTexts(texts: string[]) {
  return invoke<TranslationResult>("translate_skill_texts", { texts });
}

export async function listSkills(): Promise<SkillsInventory> {
  if (!isTauriRuntime()) {
    return { userSkills: [], pluginSkills: [], ssotDir: "~/.duet/skills" };
  }
  return invoke<SkillsInventory>("list_skills");
}

export async function importSkillToSsot(
  id: string,
  preferredSource: ToolKind,
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("import_skill_to_ssot", { id, preferredSource });
}

export async function importAllSkillsToSsot(): Promise<ImportAllReport> {
  if (!isTauriRuntime()) {
    return { imported: [], conflicts: [], backupDir: "~/.duet/backups" };
  }
  return invoke<ImportAllReport>("import_all_skills_to_ssot");
}

export async function toggleSkill(
  id: string,
  tool: ToolKind,
  enabled: boolean,
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("toggle_skill", { id, tool, enabled });
}

export async function readSkillMarkdown(
  id: string,
  source?: ToolKind,
): Promise<string> {
  if (!isTauriRuntime()) return "";
  return invoke<string>("read_skill_markdown", {
    id,
    source: source ?? null,
  });
}

export async function listMcpInventory(): Promise<McpInventory> {
  if (!isTauriRuntime()) {
    return {
      userServers: [],
      systemServers: [],
      pluginServers: [],
      ssotDir: "~/.duet/mcp",
      registryPath: "~/.duet/mcp/registry.json",
      serversDir: "~/.duet/mcp/servers",
      agentRules: {
        codexConfigured: false,
        agyConfigured: false,
        codexPath: "~/.codex/AGENTS.md",
        agyPath: "~/.gemini/config/rules/GEMINI.md",
      },
    };
  }
  return invoke<McpInventory>("list_mcp_inventory");
}

export async function listMcpServers(): Promise<McpServerEntry[]> {
  if (!isTauriRuntime()) return [];
  return invoke<McpServerEntry[]>("list_mcp_servers");
}

export function setMcpShared(ids: string[], enabled: boolean): Promise<ShareReport> {
  return invoke<ShareReport>("set_mcp_shared", { ids, enabled });
}

export async function toggleMcpClient(
  id: string,
  tool: ToolKind,
  active: boolean,
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("toggle_mcp_client", { id, tool, active });
}

export async function setMcpEnabled(
  id: string,
  tool: ToolKind,
  enabled: boolean,
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("set_mcp_enabled", { id, tool, enabled });
}

export async function copyMcpServer(
  id: string,
  from: ToolKind,
  to: ToolKind,
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("copy_mcp_server", { id, from, to });
}

export async function importMcpToSsot(
  id: string,
  preferredSource: ToolKind,
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("import_mcp_to_ssot", { id, preferredSource });
}

export async function importAllMcpToSsot(): Promise<ImportAllReport> {
  if (!isTauriRuntime()) {
    return { imported: [], conflicts: [], backupDir: "~/.duet/backups" };
  }
  return invoke<ImportAllReport>("import_all_mcp_to_ssot");
}

export async function consolidateLocalMcp(id: string): Promise<string> {
  if (!isTauriRuntime()) return "~/.duet/mcp/servers/" + id;
  return invoke<string>("consolidate_local_mcp", { id });
}

export async function upsertMcpServer(
  id: string,
  spec: McpServerSpec,
  enableCodex: boolean,
  enableAgy: boolean,
  description?: string,
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("upsert_mcp_server", {
    id,
    spec,
    description: description ?? null,
    enableCodex,
    enableAgy,
  });
}

export async function importMcpJson(
  rawJson: string,
  fallbackId: string | null,
  enableCodex: boolean,
  enableAgy: boolean,
): Promise<string[]> {
  if (!isTauriRuntime()) return [];
  return invoke<string[]>("import_mcp_json", {
    rawJson,
    fallbackId,
    enableCodex,
    enableAgy,
  });
}

export async function importLocalMcpFolder(params: {
  id: string;
  folder: string;
  command: string;
  entryArgs: string[];
  env: Record<string, string>;
  description: string | null;
  enableCodex: boolean;
  enableAgy: boolean;
}): Promise<string> {
  if (!isTauriRuntime()) return "~/.duet/mcp/servers/" + params.id;
  return invoke<string>("import_local_mcp_folder", params);
}

export async function deleteMcpServer(
  id: string,
  tool: ToolKind,
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("delete_mcp_server", { id, tool });
}

export async function deleteMcpFromSsot(
  id: string,
  removeLocalFiles: boolean,
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("delete_mcp_from_ssot", { id, removeLocalFiles });
}

export async function syncMcpAgentRules(): Promise<McpAgentRulesStatus> {
  if (!isTauriRuntime()) {
    return {
      codexConfigured: true,
      agyConfigured: true,
      codexPath: "~/.codex/AGENTS.md",
      agyPath: "~/.gemini/config/rules/GEMINI.md",
    };
  }
  return invoke<McpAgentRulesStatus>("sync_mcp_agent_rules");
}

export async function mcpDiscovery(
  autoShare?: boolean,
  dismiss?: string,
  muted?: boolean,
): Promise<McpDiscovery> {
  if (!isTauriRuntime()) return { autoShare: false, muted: false, pending: {} };
  return invoke<McpDiscovery>("mcp_discovery", {
    autoShare: autoShare ?? null,
    dismiss: dismiss ?? null,
    muted: muted ?? null,
  });
}

let browserPreviewRulesDraft: RulesDraft = {
  selectedAgyFile: null,
  codexContent: null,
  agyContents: {},
};

export async function getRulesDraft(): Promise<RulesDraft> {
  if (!isTauriRuntime()) {
    return {
      selectedAgyFile: browserPreviewRulesDraft.selectedAgyFile,
      codexContent: browserPreviewRulesDraft.codexContent,
      agyContents: { ...browserPreviewRulesDraft.agyContents },
    };
  }
  return invoke<RulesDraft>("get_rules_draft");
}

export async function setRulesDraft(draft: RulesDraft): Promise<void> {
  if (!isTauriRuntime()) {
    browserPreviewRulesDraft = {
      selectedAgyFile: draft.selectedAgyFile,
      codexContent: draft.codexContent,
      agyContents: { ...draft.agyContents },
    };
    return;
  }
  return invoke("set_rules_draft", { draft });
}

export async function loadRules(agyFilename?: string): Promise<RulesPair> {
  if (!isTauriRuntime()) {
    return {
      codexPath: "~/.codex/AGENTS.md",
      codexContent: "",
      agyFiles: [],
      selectedAgyFile: "GEMINI.md",
      agyPath: "~/.gemini/config/rules/GEMINI.md",
      agyContent: "",
    };
  }
  return invoke<RulesPair>("load_rules", {
    agyFilename: agyFilename ?? null,
  });
}

export async function saveRule(
  tool: ToolKind,
  filename: string | null,
  content: string,
): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("save_rule", { tool, filename, content });
}

export async function diffRules(
  left: string,
  right: string,
): Promise<DiffLine[]> {
  if (!isTauriRuntime()) return [];
  return invoke<DiffLine[]>("diff_rules", { left, right });
}

export async function listBackups(): Promise<BackupEntry[]> {
  if (!isTauriRuntime()) return [];
  return invoke<BackupEntry[]>("list_backups");
}

export async function clearBackups(): Promise<BackupPruneReport> {
  return invoke<BackupPruneReport>("clear_backups");
}

export async function openBackupsDir(): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke<void>("open_backups_dir");
}

// --- Phase 4 & 5: Collaboration Progress (Read-only) & Bridge ---

export async function getCollaborationProgress(): Promise<CollaborationProgressResponse> {
  if (!isTauriRuntime()) {
    return { projects: [], unavailable: false };
  }
  return invoke<CollaborationProgressResponse>("get_collaboration_progress");
}

export async function subscribeCollaborationUpdates(
  onChanged: () => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen("duet://collaboration-changed", () => {
    onChanged();
  });
}

export async function getBridgeStatus(): Promise<BridgeStatus> {
  if (!isTauriRuntime()) {
    return {
      codexAgyBridgeInstalled: false,
      uvxPath: null,
      agyPath: null,
      tmuxInstalled: false,
      agyCodexBridgeSkillEnabled: false,
      agySidecarSocketReady: false,
    };
  }
  return invoke<BridgeStatus>("get_bridge_status");
}

export async function installCodexAgyBridge(): Promise<BridgeStatus> {
  return invoke<BridgeStatus>("install_codex_agy_bridge");
}

export async function uninstallCodexAgyBridge(): Promise<BridgeStatus> {
  return invoke<BridgeStatus>("uninstall_codex_agy_bridge");
}

export async function skillDiscovery(autoShare?: boolean, dismiss?: string, muted?: boolean): Promise<SkillDiscovery> {
  if (!isTauriRuntime()) return { autoShare: false, muted: false, pending: {} };
  return invoke("skill_discovery", { autoShare: autoShare ?? null, dismiss: dismiss ?? null, muted: muted ?? null });
}

export function setSkillsShared(ids: string[], enabled: boolean): Promise<ShareReport> {
  return invoke("set_skills_shared", { ids, enabled });
}

export async function openMainWindow(): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("open_main_window");
}

export async function hideTrayPopover(): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("hide_tray_popover");
}

export async function resizeTrayPopover(height: number): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("resize_tray_popover", { height });
}

export async function setTrayPopoverTheme(mode: "system" | "light" | "dark"): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("set_tray_popover_theme", { mode: mode === "system" ? null : mode });
}

export async function quitApp(): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke("quit_app");
}

export type PinlandStatus = "disconnected" | "waiting" | "accessLost" | "invalid"
  | "identityPending" | "stale" | "connected";

export async function getPinlandStatus(): Promise<PinlandStatus> {
  return isTauriRuntime() ? invoke<PinlandStatus>("pinland_status") : "disconnected";
}

export async function configurePinland(connect: boolean): Promise<PinlandStatus> {
  if (!isTauriRuntime()) throw new Error("请在 Duet 桌面端操作。");
  return invoke<PinlandStatus>("configure_pinland", { connect });
}
