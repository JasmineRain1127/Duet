export type ToolKind = "codex" | "antigravity";

export interface QuotaWindow {
  tool: ToolKind;
  group: string;
  window: string;
  remainingPercent: number;
  usedPercent: number;
  resetsAt: string | null;
  source: string;
  fetchedAt: string;
}

export interface DailyToolUsage {
  date: string;
  codexTokens: number;
  agyTokens: number;
  totalTokens: number;
  localTokens: number;
  codexOfficial: boolean;
  codexCostUsd: number;
  agyCostUsd: number;
  totalCostUsd: number;
  unpricedTokens: number;
  models?: DailyModelUsage[];
}

export type DailyModelUsage = Pick<ModelUsageRow, "tool" | "model" | "total" | "estimatedCostUsd">;

export interface ModelPricing {
  inputPerMillion: number;
  cachedInputPerMillion: number;
  outputPerMillion: number;
}

export interface ModelUsageRow {
  tool: ToolKind;
  model: string;
  input: number;
  cachedInput: number;
  output: number;
  reasoning: number;
  total: number;
  estimatedCostUsd: number | null;
  inputCostUsd: number | null;
  cachedInputCostUsd: number | null;
  outputCostUsd: number | null;
  pricing: ModelPricing | null;
  onlinePrice: boolean;
}

export interface PriceStatus {
  updatedAt: string | null;
  failed: boolean;
}

export interface CodexProfileInfo {
  fetchedAt: string;
  firstDate: string;
  through: string;
  summary: {
    lifetimeTokens: number | null;
    peakDailyTokens: number | null;
    currentStreakDays: number | null;
    longestStreakDays: number | null;
  };
}

export interface UsageReport {
  codexProfile: CodexProfileInfo | null;
  localTokens: number;
  utcCalendar?: DailyToolUsage[];
  totalTokens: number;
  unpricedTokens: number;
  totalCostUsd: number;
  daily: DailyToolUsage[];
  byModel: ModelUsageRow[];
}

export interface UsageSummary {
  todayTokens: number;
  sevenDayTokens: number;
  thirtyDayTokens: number;
  todayCostUsd: number;
  sevenDayCostUsd: number;
  thirtyDayCostUsd: number;
  unpricedTokens30d: number;
  daily: DailyToolUsage[];
  byModel: ModelUsageRow[];
}

export interface AgyAccountSnapshot {
  id: string;
  label: string;
  isActive: boolean;
  quotas: QuotaWindow[];
  updatedAt: string | null;
  boundEmail: string | null;
  hasUnrecordedActivity: boolean;
  forecasts: { pool: string; at: string | null; laterAt: string | null; blocked: boolean }[];
}

export interface CodexAccountInfo {
  planType: string | null;
  authType: string | null;
  email: string | null;
  source: string | null;
}

export interface DashboardSnapshot {
  quotas: QuotaWindow[];
  agyAccounts: AgyAccountSnapshot[];
  activeAgyAccountId: string;
  codexAccount?: CodexAccountInfo | null;
  codexUsage: UsageSummary;
  agyUsage: UsageSummary;
  combinedUsage: UsageSummary;
  warnings: string[];
  refreshedAt: string;
  quotaUpdatedAt: string | null;
}

export interface DuetSettings {
  alertThresholds: number[];
  notificationsEnabled: boolean;
  recoverySince: Record<string, string>;
  earlyReminder: boolean;
  agySidecarFastQuota: boolean;
  agyAutoNetwork: boolean;
  localOnlyAutoRefresh: boolean;
}

export type NavTab = "overview" | "insights" | "tools" | "collaboration" | "settings";

export type SkillSyncStatus =
  | "linkedToSsot"
  | "localCopySame"
  | "localCopyDiffers"
  | "missing";

export interface SkillEntry {
  id: string;
  name: string;
  description: string;
  inSsot: boolean;
  ssotHash: string | null;
  codexStatus: SkillSyncStatus;
  codexHash: string | null;
  agyStatus: SkillSyncStatus;
  agyHash: string | null;
  hasConflict: boolean;
  duplicateCodex: boolean;
}

export interface PluginSkillEntry {
  tool: ToolKind;
  pluginName: string;
  id: string;
  name: string;
  description: string;
  path: string;
}

export interface SkillsInventory {
  userSkills: SkillEntry[];
  pluginSkills: PluginSkillEntry[];
  ssotDir: string;
}

export interface ImportAllReport {
  imported: string[];
  conflicts: string[];
  backupDir: string;
}

export type McpTransport = "stdio" | "http" | "sse";

export type McpCategory = "user" | "hostBuiltin" | "singleSideBridge";

export type McpSyncStatus = "syncedToSsot" | "localOnly" | "differs" | "missing";

export interface McpServerSpec {
  transport: McpTransport;
  command: string | null;
  args: string[];
  cwd: string | null;
  url: string | null;
  headers: Record<string, string>;
  env: Record<string, string>;
}

export interface McpServerEntry {
  id: string;
  category: McpCategory;
  description: string;
  inSsot: boolean;
  ssotSpec: McpServerSpec | null;
  localServerDir: string | null;
  consolidatableLocalDir: string | null;
  codexStatus: McpSyncStatus;
  agyStatus: McpSyncStatus;
  hasConflict: boolean;
  codexConfigured: boolean;
  codexEnabled: boolean;
  codexSpec: McpServerSpec | null;
  agyConfigured: boolean;
  agyEnabled: boolean;
  agySpec: McpServerSpec | null;
  specDiffers: boolean;
}

export interface PluginMcpEntry {
  tool: ToolKind;
  pluginName: string;
  id: string;
  transport: McpTransport;
  summary: string;
  path: string;
}

export interface McpAgentRulesStatus {
  codexConfigured: boolean;
  agyConfigured: boolean;
  codexPath: string;
  agyPath: string;
}

export interface McpInventory {
  userServers: McpServerEntry[];
  systemServers: McpServerEntry[];
  pluginServers: PluginMcpEntry[];
  ssotDir: string;
  registryPath: string;
  serversDir: string;
  agentRules: McpAgentRulesStatus;
}

export interface McpDiscovery {
  autoShare: boolean;
  muted: boolean;
  pending: Record<string, { source: ToolKind; error: string | null }>;
}

export interface RuleFile {
  filename: string;
  path: string;
}

export interface RulesPair {
  codexPath: string;
  codexContent: string;
  agyFiles: RuleFile[];
  selectedAgyFile: string;
  agyPath: string;
  agyContent: string;
}

export interface RulesDraft {
  selectedAgyFile: string | null;
  codexContent: string | null;
  agyContents: Record<string, string>;
}

export interface DiffLine {
  kind: "equal" | "removed" | "added";
  leftLine: number | null;
  rightLine: number | null;
  text: string;
}

export interface BackupEntry {
  name: string;
  path: string;
  createdAt: string;
  sizeBytes: number;
}

export interface BackupPruneReport {
  removedCount: number;
  freedBytes: number;
  remainingCount: number;
  remainingBytes: number;
}

export type CollaborationActivity = "running" | "idle" | "approval" | "unknown";

export type CollaborationEpicStatus = "open" | "in_progress" | "closed";

export type CollaborationTaskStatus =
  | "open"
  | "in_progress"
  | "closed"
  | "blocked"
  | "deferred";

export type CollaborationOwner = "codex" | "antigravity" | null;

export type CollaborationReviewStatus =
  | "pending"
  | "accepted"
  | "changes"
  | "paused"
  | null;

export interface CollaborationTask {
  id: string;
  title: string;
  status: CollaborationTaskStatus;
  owner: CollaborationOwner;
  review: CollaborationReviewStatus;
  depends: string[];
}

export interface CollaborationProgress {
  schema: 1;
  project: string;
  project_name: string | null;
  goal: string;
  epic: string;
  status: CollaborationEpicStatus;
  observed_at: string;
  verified: number;
  total: number;
  agents: {
    codex: CollaborationActivity;
    antigravity: CollaborationActivity;
  };
  tasks: CollaborationTask[];
}

export interface CollaborationProgressResponse {
  projects: CollaborationProgress[];
  unavailable: boolean;
}

export interface BridgeStatus {
  codexAgyBridgeInstalled: boolean;
  uvxPath: string | null;
  agyPath: string | null;
  tmuxInstalled: boolean;
  agyCodexBridgeSkillEnabled: boolean;
  agySidecarSocketReady: boolean;
}

export interface SkillDiscovery {
  autoShare: boolean;
  muted: boolean;
  pending: Record<string, { source: ToolKind; checking: boolean; error: string | null }>;
}

export interface ShareReport {
  completed: string[];
  failed: Record<string, string>;
}
