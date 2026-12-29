import { useState } from "react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Edit3,
  Eye,
  FolderInput,
  FolderSync,
  Plus,
  RefreshCw,
  Search,
  ShieldCheck,
  Trash2,
  X,
} from "lucide-react";
import {
  consolidateLocalMcp,
  deleteMcpFromSsot,
  importAllMcpToSsot,
  importLocalMcpFolder,
  importMcpJson,
  importMcpToSsot,
  setMcpEnabled,
  setMcpShared,
  syncMcpAgentRules,
  toggleMcpClient,
  upsertMcpServer,
} from "../lib/api";
import { cn } from "../lib/format";
import { mcpDiscoveryKey, mcpInventoryKey, useMcpInventory } from "../lib/mcpDiscovery";
import { McpDiscoveryPanel } from "./McpDiscoveryPanel";
import { SkillSwitch, type SkillAction as Action } from "./SkillDiscoveryPanel";
import type { McpServerEntry, McpServerSpec, McpSyncStatus, McpTransport, ToolKind } from "../types";

const names = { codex: "Codex", antigravity: "反重力" };
const clients = ["codex", "antigravity"] as const;
const filters = ["全部", "仅单端", "已共享", "待核对"] as const;
const button =
  "glass-button inline-flex items-center justify-center gap-1 px-2.5 py-1.5 text-xs disabled:opacity-40";
const columns =
  "grid grid-cols-[1.1rem_minmax(0,1fr)_4rem_5rem_5.5rem_3.6rem] items-center gap-2 px-4 text-xs";

type AddMode = "json" | "form" | "folder";

function statusOf(m: McpServerEntry, t: ToolKind): McpSyncStatus {
  return t === "codex" ? m.codexStatus : m.agyStatus;
}

function isSharedSynced(m: McpServerEntry): boolean {
  return (
    m.inSsot &&
    m.codexStatus === "syncedToSsot" &&
    m.agyStatus === "syncedToSsot" &&
    m.codexEnabled &&
    m.agyEnabled &&
    !m.hasConflict
  );
}

function primarySpec(m: McpServerEntry): McpServerSpec | null {
  return m.ssotSpec ?? m.codexSpec ?? m.agySpec;
}

function summarizeSpec(m: McpServerEntry): string {
  const spec = primarySpec(m);
  if (!spec) return "";
  if (spec.transport === "stdio") {
    return [spec.command, ...spec.args].filter(Boolean).join(" ");
  }
  return spec.url ?? "";
}

function parseKeyValueLines(text: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of text.split("\n")) {
    const trimmed = line.trim();
    if (!trimmed || !trimmed.includes("=")) continue;
    const idx = trimmed.indexOf("=");
    const k = trimmed.slice(0, idx).trim();
    if (k) out[k] = trimmed.slice(idx + 1).trim();
  }
  return out;
}

function formatKeyValueLines(rec?: Record<string, string>): string {
  if (!rec) return "";
  return Object.entries(rec)
    .map(([k, v]) => `${k}=${v}`)
    .join("\n");
}

function splitArgsText(raw: string): string[] {
  const args: string[] = [];
  let current = "";
  let quote: '"' | "'" | null = null;
  for (const ch of raw) {
    if (quote) {
      if (ch === quote) quote = null;
      else current += ch;
    } else if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (/\s/.test(ch)) {
      if (current) {
        args.push(current);
        current = "";
      }
    } else {
      current += ch;
    }
  }
  if (current) args.push(current);
  return args;
}

function formatArgsText(args?: string[]): string {
  if (!args?.length) return "";
  return args.map((a) => (/\s/.test(a) ? `"${a}"` : a)).join(" ");
}

export function McpTab() {
  const qc = useQueryClient();
  const [selection, setSelection] = useState<string[]>([]);
  const [filter, setFilter] = useState<(typeof filters)[number]>("全部");
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState("");
  const [showSystem, setShowSystem] = useState(false);
  const [showPlugins, setShowPlugins] = useState(false);
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const [confirm, setConfirm] = useState<Action | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<{
    entry: McpServerEntry;
    removeLocal: boolean;
  } | null>(null);
  const [preview, setPreview] = useState<McpServerEntry | null>(null);

  // Add / Edit modal state
  const [modalOpen, setModalOpen] = useState(false);
  const [editingExisting, setEditingExisting] = useState(false);
  const [addMode, setAddMode] = useState<AddMode>("json");

  // JSON snippet tab state
  const [jsonText, setJsonText] = useState("");
  const [jsonFallbackId, setJsonFallbackId] = useState("");

  // Form / Edit tab state
  const [formId, setFormId] = useState("");
  const [formDesc, setFormDesc] = useState("");
  const [transport, setTransport] = useState<McpTransport>("stdio");
  const [command, setCommand] = useState("");
  const [argsText, setArgsText] = useState("");
  const [cwd, setCwd] = useState("");
  const [url, setUrl] = useState("");
  const [headersText, setHeadersText] = useState("");
  const [envText, setEnvText] = useState("");

  // Folder import tab state
  const [folderId, setFolderId] = useState("");
  const [folderPath, setFolderPath] = useState("");
  const [folderCmd, setFolderCmd] = useState("node");
  const [folderArgsText, setFolderArgsText] = useState("server.mjs");
  const [folderEnvText, setFolderEnvText] = useState("");
  const [folderDesc, setFolderDesc] = useState("");

  const [enableCodex, setEnableCodex] = useState(true);
  const [enableAgy, setEnableAgy] = useState(true);

  const { data: inventory, isFetching, error: loadError, refetch } = useMcpInventory();

  const action = useMutation({
    mutationFn: (a: Action) => a.run(),
    onSuccess: (message) => {
      setNotice(message);
      setSelection([]);
    },
    onError: (err) => setError(String(err)),
    onSettled: () => {
      setConfirm(null);
      void qc.invalidateQueries({ queryKey: mcpInventoryKey });
      void qc.invalidateQueries({ queryKey: mcpDiscoveryKey });
    },
  });

  function run(a: Action) {
    setError("");
    setNotice("");
    action.mutate(a);
  }

  function ask(a: Action) {
    setError("");
    setNotice("");
    setConfirm(a);
  }

  function share(ids: string[], enabled: boolean) {
    const change: Action = {
      label: enabled ? "两端共享 MCP" : "关闭两端共享 MCP",
      details: enabled
        ? "将所选 MCP 写入统一配置库 ~/.duet/mcp/registry.json，并同步启用到 Codex 与 Antigravity。冲突或不支持的 SSE 项会跳过。"
        : "仅移除 Codex 与 Antigravity 的启用配置，统一库 ~/.duet/mcp/ 中的配置与本地源码仍保留。",
      run: async () => {
        const report = await setMcpShared(ids, enabled);
        const failures = Object.entries(report.failed);
        const msg = enabled
          ? `已为 ${report.completed.length} 个 MCP 开启两端共享。`
          : `已关闭 ${report.completed.length} 个 MCP 的两端共享。`;
        if (failures.length) {
          throw new Error(msg + failures.map(([id, e]) => `${id} · ${e}`).join("；"));
        }
        return msg + (enabled ? "请在新会话中确认可用。" : "统一库记录仍保留。");
      },
    };
    if (ids.length > 1) ask(change);
    else run(change);
  }

  function openAddModal() {
    setError("");
    setEditingExisting(false);
    setAddMode("json");
    setJsonText("");
    setJsonFallbackId("");
    setFormId("");
    setFormDesc("");
    setTransport("stdio");
    setCommand("");
    setArgsText("");
    setCwd("");
    setUrl("");
    setHeadersText("");
    setEnvText("");
    setFolderId("");
    setFolderPath("");
    setFolderCmd("node");
    setFolderArgsText("server.mjs");
    setFolderEnvText("");
    setFolderDesc("");
    setEnableCodex(true);
    setEnableAgy(true);
    setModalOpen(true);
  }

  function openEditModal(entry: McpServerEntry) {
    const spec = primarySpec(entry);
    setError("");
    setEditingExisting(true);
    setAddMode("form");
    setFormId(entry.id);
    setFormDesc(entry.description || "");
    setTransport(spec?.transport ?? "stdio");
    setCommand(spec?.command ?? "");
    setArgsText(formatArgsText(spec?.args));
    setCwd(spec?.cwd ?? "");
    setUrl(spec?.url ?? "");
    setHeadersText(formatKeyValueLines(spec?.headers));
    setEnvText(formatKeyValueLines(spec?.env));
    setEnableCodex(entry.codexConfigured);
    setEnableAgy(entry.agyConfigured);
    setModalOpen(true);
  }

  const saveModalMutation = useMutation({
    mutationFn: async () => {
      if (addMode === "json") {
        const ids = await importMcpJson(
          jsonText,
          jsonFallbackId.trim() || null,
          enableCodex,
          enableAgy,
        );
        return `已导入并同步 MCP：${ids.join("、")}（原配置已自动备份）。`;
      }
      if (addMode === "folder") {
        const dest = await importLocalMcpFolder({
          id: folderId.trim(),
          folder: folderPath.trim(),
          command: folderCmd.trim(),
          entryArgs: splitArgsText(folderArgsText),
          env: parseKeyValueLines(folderEnvText),
          description: folderDesc.trim() || null,
          enableCodex,
          enableAgy,
        });
        return `已将「${folderId.trim()}」单一副本收纳到 ${dest}，并同步配置双端 AI。`;
      }
      const spec: McpServerSpec = {
        transport,
        command: transport === "stdio" ? command.trim() || null : null,
        args: transport === "stdio" ? splitArgsText(argsText) : [],
        cwd: transport === "stdio" ? cwd.trim() || null : null,
        url: transport !== "stdio" ? url.trim() || null : null,
        headers: transport !== "stdio" ? parseKeyValueLines(headersText) : {},
        env: transport === "stdio" ? parseKeyValueLines(envText) : {},
      };
      await upsertMcpServer(
        formId.trim(),
        spec,
        enableCodex,
        enableAgy,
        formDesc.trim() || undefined,
      );
      return `已保存 MCP「${formId.trim()}」到 ~/.duet/mcp/registry.json（原配置已自动备份）。`;
    },
    onSuccess: (msg) => {
      setError("");
      setNotice(msg);
      setModalOpen(false);
      void qc.invalidateQueries({ queryKey: mcpInventoryKey });
      void qc.invalidateQueries({ queryKey: mcpDiscoveryKey });
    },
    onError: (err) => setError(String(err)),
  });

  const userServers = inventory?.userServers ?? [];
  const systemServers = inventory?.systemServers ?? [];
  const pluginServers = inventory?.pluginServers ?? [];
  const rules = inventory?.agentRules;
  const bothRulesReady = Boolean(rules?.codexConfigured && rules?.agyConfigured);

  const q = query.trim().toLowerCase();
  const matchesQuery = (text: string) => !q || text.toLowerCase().includes(q);

  const userMatches = userServers.filter((m) => {
    const searchBlob = `${m.id} ${m.description} ${summarizeSpec(m)} ${m.localServerDir ?? ""}`;
    if (!matchesQuery(searchBlob)) return false;
    if (filter === "仅单端") return m.codexConfigured !== m.agyConfigured;
    if (filter === "待核对") return m.hasConflict;
    if (filter === "已共享") return isSharedSynced(m);
    return true;
  });

  const systemMatches = systemServers.filter((m) =>
    matchesQuery(`${m.id} ${summarizeSpec(m)}`),
  );
  const pluginMatches = pluginServers.filter((p) =>
    matchesQuery(`${p.id} ${p.pluginName} ${p.summary}`),
  );

  const selectable = userMatches.filter((m) => !m.hasConflict);
  const selected = selectable.filter((m) => selection.includes(m.id));

  return (
    <div className="space-y-3">
      {/* 统一目录与双端 AI 识别规则状态栏 */}
      <div className="glass-card flex flex-wrap items-center justify-between gap-3 px-4 py-3 text-xs">
        <div className="min-w-0 flex-1 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <span className="font-semibold text-ink">MCP 统一配置与源码目录</span>
            <code className="rounded bg-tint px-1.5 py-0.5 font-mono text-[11px] text-secondary">
              {inventory?.ssotDir ?? "~/.duet/mcp"}
            </code>
          </div>
          <div className="flex flex-wrap items-center gap-2 text-[11px]">
            {bothRulesReady ? (
              <span className="inline-flex items-center gap-1 text-success">
                <CheckCircle2 className="size-3.5 shrink-0" />
                双端 AI 识别规则已配置（Codex 与反重力查找 MCP 时均优先查 ~/.duet/mcp/）
              </span>
            ) : (
              <span className="inline-flex items-center gap-1 text-warning">
                <AlertTriangle className="size-3.5 shrink-0" />
                {!rules
                  ? "正在检查双端 AI 识别规则…"
                  : `尚未在${!rules.codexConfigured && !rules.agyConfigured ? " Codex 与反重力 " : !rules.codexConfigured ? " Codex (AGENTS.md) " : "反重力 (GEMINI.md) "}写入统一目录查找规则`}
              </span>
            )}
          </div>
        </div>

        <button
          type="button"
          disabled={action.isPending}
          onClick={() =>
            run({
              label: "同步双端 AI 识别规则",
              details: "",
              run: async () => {
                const res = await syncMcpAgentRules();
                return `已更新双端识别规则：Codex (${res.codexPath}) 与 Antigravity (${res.agyPath})，以后都会优先在 ~/.duet/mcp/ 查找与维护 MCP。`;
              },
            })
          }
          className={cn(bothRulesReady ? button : "glass-primary inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium")}
        >
          <ShieldCheck className="size-3.5" />
          {bothRulesReady ? "重新同步识别规则" : "一键写入双端 AI 识别规则"}
        </button>
      </div>

      <McpDiscoveryPanel
        entries={userServers}
        ask={ask}
        run={run}
        share={share}
        busy={action.isPending}
        review={(m) => {
          setFilter("全部");
          setQuery(m.id);
          setExpanded(m.id);
          setPreview(m);
        }}
      />

      {/* 工具栏 */}
      <div className="flex flex-wrap items-center gap-2">
        <label className="glass-input flex min-w-40 flex-1 items-center gap-2 px-3 py-2">
          <Search className="size-4 text-muted" />
          <input
            className="min-w-0 flex-1 bg-transparent text-xs outline-none"
            type="search"
            aria-label="搜索 MCP"
            placeholder="搜索 MCP 名称、命令、URL 或插件"
            value={query}
            onChange={(e) => {
              const val = e.target.value;
              setQuery(val);
              if (val.trim()) {
                setShowPlugins(true);
              }
            }}
          />
        </label>

        <button
          type="button"
          className={button}
          aria-label="刷新 MCP"
          onClick={() => {
            void refetch();
            void qc.invalidateQueries({ queryKey: mcpDiscoveryKey });
          }}
        >
          <RefreshCw className={cn("size-4", isFetching && "animate-spin")} />
        </button>

        <button
          type="button"
          className={button}
          disabled={!userServers.length || action.isPending}
          onClick={() =>
            ask({
              label: "整理已有 MCP",
              details:
                "备份后，将两端一致或仅单端存在的个人 MCP 录入 ~/.duet/mcp/registry.json，保留当前启用端，跳过参数冲突与宿主/桥接项。",
              run: async () => {
                const r = await importAllMcpToSsot();
                return `整理完成，新增 ${r.imported.length} 个统一配置，跳过 ${r.conflicts.length} 个待核对项目。`;
              },
            })
          }
        >
          整理已有 MCP
        </button>

        <button
          type="button"
          onClick={openAddModal}
          className="glass-primary flex items-center gap-1 rounded-lg px-3 py-2 text-xs font-medium"
        >
          <Plus className="size-4" />
          添加 MCP
        </button>
      </div>

      {/* 主用户 MCP 表格卡片 */}
      <div className="glass-card overflow-hidden" aria-busy={action.isPending}>
        <div className="flex flex-wrap items-center gap-1 border-b border-divider p-3 text-xs">
          {filters.map((f) => (
            <button
              type="button"
              className="glass-pill px-3 py-1.5"
              aria-pressed={filter === f}
              key={f}
              onClick={() => setFilter(f)}
            >
              {f}
            </button>
          ))}
          <span className="ml-auto pr-1 text-muted">{userMatches.length} 个个人 MCP</span>
        </div>

        {notice && (
          <p className="px-4 pt-3 text-xs text-success" role="status">
            {notice}
          </p>
        )}
        {(error || loadError) && (
          <p className="px-4 pt-3 text-xs text-danger" role="alert">
            {error || String(loadError)}
          </p>
        )}

        {selected.length > 0 && (
          <div className="flex items-center gap-2 px-4 py-2 text-xs">
            <span className="mr-auto">已选 {selected.length} 个 MCP</span>
            <button
              type="button"
              className={button}
              disabled={action.isPending}
              onClick={() => share(selected.map((m) => m.id), true)}
            >
              两端共享
            </button>
            <button
              type="button"
              className={button}
              disabled={action.isPending}
              onClick={() => share(selected.map((m) => m.id), false)}
            >
              关闭两端共享
            </button>
            <button type="button" className={button} onClick={() => setSelection([])}>
              取消选择
            </button>
          </div>
        )}

        <div className={cn(columns, "bg-tint py-2.5 text-muted")}>
          <input
            type="checkbox"
            aria-label="全选可共享 MCP"
            disabled={!selectable.length}
            checked={!!selectable.length && selected.length === selectable.length}
            ref={(el) => {
              if (el) el.indeterminate = selected.length > 0 && selected.length < selectable.length;
            }}
            onChange={(e) => setSelection(e.target.checked ? selectable.map((m) => m.id) : [])}
          />
          <span>MCP 服务器</span>
          <span className="text-center">两端共享</span>
          <span className="text-center">Codex</span>
          <span className="text-center">反重力</span>
          <span className="text-center">操作</span>
        </div>

        {!userMatches.length && (
          <p className="p-8 text-center text-sm text-muted">
            {isFetching
              ? "正在读取…"
              : userServers.length
                ? "没有符合条件的个人 MCP"
                : "未找到个人 MCP，点击右上角「添加 MCP」可粘贴 JSON 或导入本地目录"}
          </p>
        )}

        {userMatches.map((m) => {
          const spec = primarySpec(m);
          const shared = isSharedSynced(m);
          const anyConfigured = m.codexConfigured || m.agyConfigured;
          const open = expanded === m.id;
          const summary = summarizeSpec(m);

          return (
            <section key={m.id} aria-label={m.id} className="border-b border-divider last:border-0">
              <div className={cn(columns, "py-3", selection.includes(m.id) && "bg-tint")}>
                <input
                  type="checkbox"
                  aria-label={`选择 ${m.id}`}
                  checked={selection.includes(m.id)}
                  disabled={m.hasConflict}
                  onChange={(e) =>
                    setSelection(
                      e.target.checked ? [...selection, m.id] : selection.filter((id) => id !== m.id),
                    )
                  }
                />

                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="truncate font-mono text-xs font-semibold text-ink">{m.id}</span>
                    {spec && (
                      <span className="rounded bg-tint-selected px-1.5 py-0.5 text-[10px] uppercase text-secondary">
                        {spec.transport}
                      </span>
                    )}
                    {m.localServerDir && (
                      <span
                        className="rounded bg-success/12 px-1.5 py-0.5 text-[10px] font-medium text-success"
                        title={m.localServerDir}
                      >
                        本地统一
                      </span>
                    )}
                    {m.consolidatableLocalDir && (
                      <span
                        className="inline-flex items-center gap-0.5 rounded bg-info/14 px-1.5 py-0.5 text-[10px] font-medium text-info"
                        title={`源码当前在 ${m.consolidatableLocalDir}，可一键收纳到 ~/.duet/mcp/servers/${m.id}`}
                      >
                        <FolderSync className="size-2.5" />
                        可收纳
                      </span>
                    )}
                    {m.hasConflict && (
                      <span className="inline-flex items-center gap-1 text-[11px] font-medium text-warning">
                        <AlertTriangle className="size-3" />
                        待核对
                      </span>
                    )}
                  </div>
                  {m.description && (
                    <p className="mt-0.5 truncate text-[11px] text-secondary" title={m.description}>
                      {m.description}
                    </p>
                  )}
                  <p className="mt-0.5 truncate font-mono text-[11px] text-muted" title={summary}>
                    {summary}
                  </p>
                </div>

                <div className="flex justify-center">
                  <SkillSwitch
                    label={`${m.id} · 两端共享`}
                    on={shared}
                    mixed={!shared && anyConfigured}
                    disabled={m.hasConflict || action.isPending}
                    onClick={() => share([m.id], !shared)}
                  />
                </div>

                {clients.map((t) => {
                  const status = statusOf(m, t);
                  const configured = t === "codex" ? m.codexConfigured : m.agyConfigured;
                  const enabled = t === "codex" ? m.codexEnabled : m.agyEnabled;
                  const isActiveSynced = status === "syncedToSsot" && configured && enabled;

                  return (
                    <div className="flex justify-center" key={t}>
                      {status === "differs" ? (
                        <button
                          type="button"
                          onClick={() => setPreview(m)}
                          className="rounded-full border border-warning/30 bg-warning/10 px-2 py-0.5 text-[11px] text-warning hover:bg-warning/20"
                          title="配置与统一库或对端不一致，点击查看并选择主版本"
                        >
                          参数不同
                        </button>
                      ) : status === "localOnly" ? (
                        <button
                          type="button"
                          disabled={m.hasConflict || action.isPending}
                          onClick={() =>
                            ask({
                              label: `将 ${m.id} 收录到统一配置库`,
                              details: `从 ${names[t]} 备份并读取「${m.id}」到 ~/.duet/mcp/registry.json，原客户端配置保持不变。`,
                              run: async () => {
                                await importMcpToSsot(m.id, t);
                                return `已将 ${m.id} 收录到 ~/.duet/mcp/registry.json。`;
                              },
                            })
                          }
                          className="rounded-full border border-divider bg-tint px-2 py-0.5 text-[11px] text-secondary hover:bg-tint-hover"
                          title={enabled ? "仅本地配置，点击收录到统一库" : "当前已禁用，点击收录/启用"}
                        >
                          {enabled ? "本地版" : "已禁用"}
                        </button>
                      ) : (
                        <SkillSwitch
                          label={`${m.id} · ${names[t]} · ${isActiveSynced ? "移出此端" : "启用并同步"}`}
                          on={isActiveSynced}
                          disabled={m.hasConflict || action.isPending}
                          onClick={() =>
                            run({
                              label: `${names[t]} 切换 ${m.id}`,
                              details: "",
                              run: async () => {
                                await toggleMcpClient(m.id, t, !isActiveSynced);
                                return isActiveSynced
                                  ? `已从 ${names[t]} 移出「${m.id}」，统一库配置仍保留。`
                                  : `已在 ${names[t]} 同步启用「${m.id}」，请在新会话中确认可用。`;
                              },
                            })
                          }
                        />
                      )}
                    </div>
                  );
                })}

                <div className="flex justify-center">
                  <button
                    type="button"
                    className={button}
                    aria-label={`管理 ${m.id}`}
                    aria-expanded={open}
                    onClick={() => setExpanded(open ? "" : m.id)}
                  >
                    {open ? "收起" : "管理"}
                  </button>
                </div>
              </div>

              {open && (
                <div className="space-y-2.5 bg-tint px-4 py-3 text-xs">
                  {m.consolidatableLocalDir && (
                    <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-info/25 bg-info/8 px-3 py-2">
                      <div className="min-w-0 flex-1 text-[11px] text-secondary">
                        检测到分散本地源码目录：
                        <code className="mx-1 font-mono text-ink">{m.consolidatableLocalDir}</code>
                        。收纳后将仅在{" "}
                        <code className="font-mono text-ink">~/.duet/mcp/servers/{m.id}</code>{" "}
                        保留单一副本，并自动重写两端路径。
                      </div>
                      <button
                        type="button"
                        disabled={action.isPending}
                        onClick={() =>
                          ask({
                            label: `收纳「${m.id}」到统一目录`,
                            details: `先备份原目录、registry.json 与双端配置文件，再把 ${m.consolidatableLocalDir} 迁入 ~/.duet/mcp/servers/${m.id}，自动重写命令与工作目录路径并清理旧目录，保证硬盘上只留一份代码。`,
                            run: async () => {
                              const dest = await consolidateLocalMcp(m.id);
                              return `已收纳「${m.id}」到单一位置：${dest}（旧目录已备份并清理）。`;
                            },
                          })
                        }
                        className="glass-primary inline-flex items-center gap-1 rounded-lg px-2.5 py-1.5 text-xs font-medium"
                      >
                        <FolderSync className="size-3.5" />
                        收纳到统一目录
                      </button>
                    </div>
                  )}

                  <div className="flex flex-wrap items-center gap-2">
                    <button type="button" className={button} onClick={() => setPreview(m)}>
                      <Eye className="size-3.5" />
                      查看 / 对比配置
                    </button>
                    <button type="button" className={button} onClick={() => openEditModal(m)}>
                      <Edit3 className="size-3.5" />
                      编辑配置
                    </button>
                    <button
                      type="button"
                      className={cn(button, "ml-auto text-danger")}
                      onClick={() =>
                        setDeleteTarget({
                          entry: m,
                          removeLocal: Boolean(m.localServerDir),
                        })
                      }
                    >
                      <Trash2 className="size-3.5" />
                      彻底删除
                    </button>
                  </div>

                  <p className="text-muted">
                    {m.inSsot
                      ? `统一配置：${inventory?.registryPath ?? "~/.duet/mcp/registry.json"}`
                      : "尚未录入统一配置库"}
                    {m.localServerDir ? ` · 源码目录：${m.localServerDir}` : ""}
                  </p>

                  {clients.map((t) => {
                    const st = statusOf(m, t);
                    const configured = t === "codex" ? m.codexConfigured : m.agyConfigured;
                    const enabled = t === "codex" ? m.codexEnabled : m.agyEnabled;
                    return (
                      <div className="flex flex-wrap items-center gap-2" key={t}>
                        <span className="w-24 font-medium">{names[t]}</span>
                        {!configured ? (
                          <button
                            type="button"
                            className={button}
                            disabled={m.hasConflict || action.isPending}
                            onClick={() =>
                              run({
                                label: `同步到 ${names[t]}`,
                                details: "",
                                run: async () => {
                                  await toggleMcpClient(m.id, t, true);
                                  return `已同步启用到 ${names[t]}。`;
                                },
                              })
                            }
                          >
                            安装到此端
                          </button>
                        ) : (
                          <>
                            {st !== "syncedToSsot" && (
                              <button
                                type="button"
                                className={button}
                                onClick={() =>
                                  ask({
                                    label: `以 ${names[t]} 为准覆盖统一库`,
                                    details: `将 ${names[t]} 中「${m.id}」的当前配置写入 ~/.duet/mcp/registry.json，并更新已配置的另一端（自动备份）。`,
                                    run: async () => {
                                      await importMcpToSsot(m.id, t);
                                      return `已以 ${names[t]} 版本为准更新统一库与对端。`;
                                    },
                                  })
                                }
                              >
                                以此端版本为准
                              </button>
                            )}
                            <button
                              type="button"
                              className={button}
                              onClick={() =>
                                run({
                                  label: `${enabled ? "禁用" : "启用"} ${names[t]} MCP`,
                                  details: "",
                                  run: async () => {
                                    await setMcpEnabled(m.id, t, !enabled);
                                    return `已在 ${names[t]} ${!enabled ? "启用" : "禁用"}「${m.id}」。`;
                                  },
                                })
                              }
                            >
                              {enabled ? "仅在当前端禁用" : "重新启用"}
                            </button>
                            {m.inSsot && (
                              <button
                                type="button"
                                className={cn(button, "text-danger")}
                                onClick={() =>
                                  ask({
                                    label: `从 ${names[t]} 移出「${m.id}」`,
                                    details: `仅从 ${names[t]} 配置文件中移除「${m.id}」，统一配置库 ~/.duet/mcp/ 仍会保留，可随时恢复。`,
                                    run: async () => {
                                      await toggleMcpClient(m.id, t, false);
                                      return `已从 ${names[t]} 移出「${m.id}」。`;
                                    },
                                  })
                                }
                              >
                                移出此端
                              </button>
                            )}
                          </>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </section>
          );
        })}
      </div>

      {/* 宿主内置与单向桥接 MCP（不参与双端自动共享） */}
      <div className="glass-card">
        <button
          type="button"
          aria-expanded={showSystem}
          onClick={() => setShowSystem((v) => !v)}
          className="flex w-full items-center justify-between px-4 py-3 text-left text-sm font-medium text-ink"
        >
          <span>
            宿主内置与单向桥接 MCP{" "}
            <span className="ml-1 text-xs font-normal text-muted">
              仅支持本端启停 · {systemMatches.length} 条
            </span>
          </span>
          {showSystem ? <ChevronDown className="size-4 text-muted" /> : <ChevronRight className="size-4 text-muted" />}
        </button>
        {showSystem && (
          <div className="divide-y divide-divider border-t border-divider">
            <p className="bg-tint px-4 py-2 text-[11px] text-muted">
              此类 MCP 为官方客户端运行环境或跨端单向桥接（如 node_repl、computer-use、agy-bridge），不自动共享到对端或迁入 ~/.duet/mcp/servers/。
            </p>
            {!systemMatches.length && (
              <p className="p-4 text-center text-xs text-muted">没有匹配的宿主内置或桥接 MCP</p>
            )}
            {systemMatches.map((m) => (
              <div key={m.id} className="flex flex-wrap items-center gap-3 px-4 py-2.5 text-xs">
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span className="font-mono font-semibold text-ink">{m.id}</span>
                    <span className="rounded bg-tint-selected px-1.5 py-0.5 text-[10px] text-secondary">
                      {m.category === "singleSideBridge" ? "单向桥接" : "宿主内置"}
                    </span>
                  </div>
                  <p className="mt-0.5 truncate font-mono text-[11px] text-muted" title={summarizeSpec(m)}>
                    {summarizeSpec(m)}
                  </p>
                </div>
                {clients.map((t) => {
                  const configured = t === "codex" ? m.codexConfigured : m.agyConfigured;
                  const enabled = t === "codex" ? m.codexEnabled : m.agyEnabled;
                  if (!configured) return null;
                  return (
                    <div key={t} className="flex items-center gap-1.5">
                      <span className="text-[11px] text-muted">{names[t]}</span>
                      <SkillSwitch
                        label={`${m.id} · ${names[t]} 开关`}
                        on={enabled}
                        disabled={action.isPending}
                        onClick={() =>
                          run({
                            label: `切换 ${m.id}`,
                            details: "",
                            run: async () => {
                              await setMcpEnabled(m.id, t, !enabled);
                              return `已在 ${names[t]} ${!enabled ? "启用" : "禁用"}「${m.id}」。`;
                            },
                          })
                        }
                      />
                    </div>
                  );
                })}
              </div>
            ))}
          </div>
        )}
      </div>

      {/* 插件内置 MCP（只读） */}
      <div className="glass-card">
        <button
          type="button"
          aria-expanded={showPlugins}
          onClick={() => setShowPlugins((v) => !v)}
          className="flex w-full items-center justify-between px-4 py-3 text-left text-sm font-medium text-ink"
        >
          <span>
            插件内置 MCP{" "}
            <span className="ml-1 text-xs font-normal text-muted">
              只读 ·{" "}
              {query.trim()
                ? `匹配 ${pluginMatches.length} / ${pluginServers.length}`
                : `${pluginServers.length} 条`}
            </span>
          </span>
          {showPlugins ? <ChevronDown className="size-4 text-muted" /> : <ChevronRight className="size-4 text-muted" />}
        </button>
        {showPlugins && (
          <div className="border-t border-divider p-4">
            {!pluginMatches.length && <p className="text-center text-xs text-muted">没有匹配的插件 MCP</p>}
            <div className="grid grid-cols-1 gap-2 md:grid-cols-2">
              {pluginMatches.map((p) => (
                <div key={`${p.tool}-${p.pluginName}-${p.id}`} className="min-w-0 rounded-xl border border-divider bg-tint p-3">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span className="font-mono text-xs font-semibold text-ink">{p.id}</span>
                    <span className="rounded bg-tint-selected px-1.5 py-0.5 text-[10px] uppercase text-secondary">
                      {p.transport}
                    </span>
                    <span
                      className={cn(
                        "ml-auto max-w-full break-words rounded px-1.5 py-0.5 text-[10px] font-medium",
                        p.tool === "codex" ? "bg-success/10 text-success" : "bg-info/10 text-info",
                      )}
                      title={p.path}
                    >
                      {names[p.tool]} · {p.pluginName}
                    </span>
                  </div>
                  <p className="mt-1.5 truncate font-mono text-[11px] text-muted" title={p.summary}>
                    {p.summary}
                  </p>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>

      {/* 通用确认弹窗 */}
      {confirm && (
        <dialog
          style={{ background: "var(--glass-tooltip)" }}
          ref={(el) => {
            if (el && !el.open) el.showModal();
          }}
          aria-label={confirm.label}
          className="glass-card fixed inset-0 m-auto max-w-sm p-5 text-ink backdrop:bg-black/30"
          onCancel={(e) => {
            if (action.isPending) e.preventDefault();
            else setConfirm(null);
          }}
        >
          <h3 className="text-sm font-semibold">{confirm.label}</h3>
          <p className="my-4 break-words text-xs leading-relaxed text-secondary">{confirm.details}</p>
          <div className="flex justify-end gap-2">
            <button type="button" autoFocus className={button} disabled={action.isPending} onClick={() => setConfirm(null)}>
              取消
            </button>
            <button
              type="button"
              className="glass-primary rounded-lg px-3 py-1.5 text-xs"
              disabled={action.isPending}
              onClick={() => action.mutate(confirm)}
            >
              确认
            </button>
          </div>
        </dialog>
      )}

      {/* 彻底删除弹窗 */}
      {deleteTarget && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
          <div style={{ background: "var(--glass-tooltip)" }} className="glass-card w-full max-w-sm p-5 shadow-xl">
            <h3 className="text-sm font-semibold text-ink">彻底删除 MCP「{deleteTarget.entry.id}」</h3>
            <p className="mt-2 text-xs leading-relaxed text-secondary">
              将自动备份后从 Codex、Antigravity 与 ~/.duet/mcp/registry.json 中删除该 MCP。
            </p>
            {deleteTarget.entry.localServerDir && (
              <label className="mt-3 flex items-start gap-2 rounded-lg bg-tint p-2.5 text-xs text-secondary">
                <input
                  type="checkbox"
                  checked={deleteTarget.removeLocal}
                  onChange={(e) =>
                    setDeleteTarget({ ...deleteTarget, removeLocal: e.target.checked })
                  }
                />
                <span>
                  同时删除统一源码目录{" "}
                  <code className="font-mono text-ink">{deleteTarget.entry.localServerDir}</code>
                  （会先自动备份）
                </span>
              </label>
            )}
            <div className="mt-4 flex justify-end gap-2">
              <button type="button" className={button} onClick={() => setDeleteTarget(null)}>
                取消
              </button>
              <button
                type="button"
                className="rounded-lg bg-danger px-3 py-1.5 text-xs font-medium text-white hover:opacity-90"
                disabled={action.isPending}
                onClick={() => {
                  const target = deleteTarget;
                  setDeleteTarget(null);
                  run({
                    label: `彻底删除 ${target.entry.id}`,
                    details: "",
                    run: async () => {
                      await deleteMcpFromSsot(target.entry.id, target.removeLocal);
                      return `已删除 MCP「${target.entry.id}」（原配置已自动备份）。`;
                    },
                  });
                }}
              >
                确认删除
              </button>
            </div>
          </div>
        </div>
      )}

      {/* 添加 / 编辑 MCP 弹窗（3 种方式） */}
      {modalOpen && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
          <div style={{ background: "var(--glass-tooltip)" }} className="glass-card flex max-h-[88vh] w-full max-w-xl flex-col shadow-xl">
            <div className="flex items-center justify-between border-b border-edge px-5 py-3.5">
              <h3 className="text-sm font-semibold text-ink">
                {editingExisting ? `编辑 MCP「${formId}」` : "添加 / 导入 MCP（统一写入 ~/.duet/mcp/）"}
              </h3>
              <button
                type="button"
                onClick={() => setModalOpen(false)}
                className="rounded-lg p-1 text-muted hover:bg-tint-hover"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            {!editingExisting && (
              <div className="flex gap-1 border-b border-divider px-5 py-2.5 text-xs">
                {(
                  [
                    ["json", "粘贴 JSON（推荐）"],
                    ["form", "表单填写"],
                    ["folder", "本地目录导入"],
                  ] as const
                ).map(([mode, label]) => (
                  <button
                    key={mode}
                    type="button"
                    onClick={() => setAddMode(mode)}
                    className={cn(
                      "rounded-lg px-3 py-1.5 font-medium transition-colors",
                      addMode === mode ? "glass-primary" : "text-secondary hover:bg-tint-hover",
                    )}
                  >
                    {label}
                  </button>
                ))}
              </div>
            )}

            <div className="flex-1 space-y-3 overflow-y-auto p-5 text-xs">
              {error && (
                <p className="rounded-lg border border-danger/20 bg-danger/10 px-3 py-2 text-danger" role="alert">
                  {error}
                </p>
              )}

              {addMode === "json" && (
                <>
                  <p className="text-secondary">
                    直接粘贴常见的 <code className="font-mono">mcpServers</code> JSON 片段（单条或多条均可），或粘贴单台服务器的 JSON 对象：
                  </p>
                  <textarea
                    rows={8}
                    value={jsonText}
                    onChange={(e) => setJsonText(e.target.value)}
                    placeholder={`{\n  "mcpServers": {\n    "context7": {\n      "command": "npx",\n      "args": ["-y", "@upstash/context7-mcp"]\n    }\n  }\n}`}
                    className="glass-input w-full px-3 py-2 font-mono text-xs"
                  />
                  <div>
                    <label className="block font-medium text-secondary">
                      服务器 ID（仅当粘贴的是未含名称的单条服务器对象时需填写）
                    </label>
                    <input
                      value={jsonFallbackId}
                      onChange={(e) => setJsonFallbackId(e.target.value)}
                      placeholder="例如 context7"
                      className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                    />
                  </div>
                </>
              )}

              {addMode === "form" && (
                <>
                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                    <div>
                      <label className="block font-medium text-secondary">服务器 ID</label>
                      <input
                        value={formId}
                        disabled={editingExisting}
                        onChange={(e) => setFormId(e.target.value)}
                        placeholder="例如 context7"
                        className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs disabled:opacity-60"
                      />
                    </div>
                    <div>
                      <label className="block font-medium text-secondary">传输类型</label>
                      <select
                        value={transport}
                        onChange={(e) => setTransport(e.target.value as McpTransport)}
                        className="glass-input mt-1 w-full px-3 py-1.5 text-xs"
                      >
                        <option value="stdio">stdio（本地命令）</option>
                        <option value="http">http（Streamable HTTP）</option>
                        <option value="sse">sse（仅 Codex 支持）</option>
                      </select>
                    </div>
                  </div>

                  <div>
                    <label className="block font-medium text-secondary">用途说明（可选）</label>
                    <input
                      value={formDesc}
                      onChange={(e) => setFormDesc(e.target.value)}
                      placeholder="例如：实时检索最新官方开发文档"
                      className="glass-input mt-1 w-full px-3 py-1.5 text-xs"
                    />
                  </div>

                  {transport === "stdio" ? (
                    <>
                      <div>
                        <label className="block font-medium text-secondary">Command</label>
                        <input
                          value={command}
                          onChange={(e) => setCommand(e.target.value)}
                          placeholder="例如 npx、uvx 或 /opt/homebrew/bin/node"
                          className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                        />
                      </div>
                      <div>
                        <label className="block font-medium text-secondary">Args（空格分隔，含空格参数可加引号）</label>
                        <input
                          value={argsText}
                          onChange={(e) => setArgsText(e.target.value)}
                          placeholder="-y @upstash/context7-mcp"
                          className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                        />
                      </div>
                      <div>
                        <label className="block font-medium text-secondary">工作目录 cwd（可选）</label>
                        <input
                          value={cwd}
                          onChange={(e) => setCwd(e.target.value)}
                          placeholder="~/.duet/mcp/servers/..."
                          className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                        />
                      </div>
                      <div>
                        <label className="block font-medium text-secondary">环境变量（可选，每行 KEY=VALUE）</label>
                        <textarea
                          rows={2}
                          value={envText}
                          onChange={(e) => setEnvText(e.target.value)}
                          className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                        />
                      </div>
                    </>
                  ) : (
                    <>
                      {transport === "sse" && (
                        <p className="rounded-lg bg-warning/10 px-3 py-2 text-[11px] text-warning">
                          Antigravity 仅支持 stdio 与 streamable HTTP，如要同时用于 Antigravity 请取消勾选「写入 Antigravity」。
                        </p>
                      )}
                      <div>
                        <label className="block font-medium text-secondary">URL</label>
                        <input
                          value={url}
                          onChange={(e) => setUrl(e.target.value)}
                          placeholder="https://example.com/mcp"
                          className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                        />
                      </div>
                      <div>
                        <label className="block font-medium text-secondary">HTTP Headers（可选，每行 KEY=VALUE）</label>
                        <textarea
                          rows={2}
                          value={headersText}
                          onChange={(e) => setHeadersText(e.target.value)}
                          className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                        />
                      </div>
                    </>
                  )}
                </>
              )}

              {addMode === "folder" && (
                <>
                  <div className="flex items-start gap-2 rounded-xl bg-tint p-3 text-[11px] text-secondary">
                    <FolderInput className="mt-0.5 size-4 shrink-0 text-info" />
                    <span>
                      将本地自建 MCP 文件夹复制到唯一位置 <code className="font-mono text-ink">~/.duet/mcp/servers/&lt;ID&gt;/</code>，自动解析相对入口参数，并同时配置给选中的 AI 客户端（电脑上不留重复两份）。
                    </span>
                  </div>
                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                    <div>
                      <label className="block font-medium text-secondary">服务器 ID</label>
                      <input
                        value={folderId}
                        onChange={(e) => setFolderId(e.target.value)}
                        placeholder="例如 my-mcp"
                        className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                      />
                    </div>
                    <div>
                      <label className="block font-medium text-secondary">运行命令</label>
                      <input
                        value={folderCmd}
                        onChange={(e) => setFolderCmd(e.target.value)}
                        placeholder="例如 /opt/homebrew/bin/node 或 python3"
                        className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                      />
                    </div>
                  </div>
                  <div>
                    <label className="block font-medium text-secondary">本地 MCP 文件夹路径</label>
                    <input
                      value={folderPath}
                      onChange={(e) => setFolderPath(e.target.value)}
                      placeholder="~/Downloads/my-mcp-server"
                      className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                    />
                  </div>
                  <div>
                    <label className="block font-medium text-secondary">入口脚本 / 启动参数（相对目录文件会自动解析为统一路径）</label>
                    <input
                      value={folderArgsText}
                      onChange={(e) => setFolderArgsText(e.target.value)}
                      placeholder="server.mjs"
                      className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                    />
                  </div>
                  <div>
                    <label className="block font-medium text-secondary">用途说明（可选）</label>
                    <input
                      value={folderDesc}
                      onChange={(e) => setFolderDesc(e.target.value)}
                      placeholder="例如：本地自定义工具服务"
                      className="glass-input mt-1 w-full px-3 py-1.5 text-xs"
                    />
                  </div>
                  <div>
                    <label className="block font-medium text-secondary">环境变量（可选，每行 KEY=VALUE）</label>
                    <textarea
                      rows={2}
                      value={folderEnvText}
                      onChange={(e) => setFolderEnvText(e.target.value)}
                      className="glass-input mt-1 w-full px-3 py-1.5 font-mono text-xs"
                    />
                  </div>
                </>
              )}

              <div className="flex flex-wrap items-center gap-4 pt-1">
                <span className="text-muted">立即启用到：</span>
                <label className="inline-flex items-center gap-1.5">
                  <input type="checkbox" checked={enableCodex} onChange={(e) => setEnableCodex(e.target.checked)} />
                  Codex
                </label>
                <label className="inline-flex items-center gap-1.5">
                  <input type="checkbox" checked={enableAgy} onChange={(e) => setEnableAgy(e.target.checked)} />
                  Antigravity
                </label>
              </div>
            </div>

            <div className="flex justify-end gap-2 border-t border-edge px-5 py-3.5">
              <button type="button" className={button} onClick={() => setModalOpen(false)}>
                取消
              </button>
              <button
                type="button"
                disabled={saveModalMutation.isPending}
                onClick={() => saveModalMutation.mutate()}
                className="glass-primary rounded-lg px-4 py-1.5 text-xs font-medium disabled:opacity-60"
              >
                {saveModalMutation.isPending ? "保存并同步中..." : "保存到统一库并同步"}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* 配置查看 / 冲突对比弹窗 */}
      {preview && (
        <div
          role="dialog"
          aria-label="查看 MCP 配置"
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
        >
          <div style={{ background: "var(--glass-tooltip)" }} className="glass-card flex max-h-[85vh] w-full max-w-4xl flex-col shadow-xl">
            <div className="flex flex-wrap items-center justify-between gap-2 border-b border-edge px-5 py-3.5">
              <div className="font-mono text-sm font-semibold text-ink">{preview.id} — 配置对照</div>
              {preview.hasConflict && (
                <div className="ml-auto flex flex-wrap items-center gap-2 text-xs">
                  {preview.codexConfigured && (
                    <button
                      type="button"
                      disabled={action.isPending}
                      className={button}
                      onClick={() => {
                        const target = preview;
                        setPreview(null);
                        ask({
                          label: `以 Codex 版本为准同步「${target.id}」`,
                          details: `将 Codex 中「${target.id}」的配置写入 ~/.duet/mcp/registry.json，并同步覆盖 Antigravity（原配置已自动备份）。`,
                          run: async () => {
                            await importMcpToSsot(target.id, "codex");
                            return `已以 Codex 版本为准统一「${target.id}」。`;
                          },
                        });
                      }}
                    >
                      以 Codex 为准
                    </button>
                  )}
                  {preview.agyConfigured && (
                    <button
                      type="button"
                      disabled={action.isPending}
                      className={button}
                      onClick={() => {
                        const target = preview;
                        setPreview(null);
                        ask({
                          label: `以 Antigravity 版本为准同步「${target.id}」`,
                          details: `将 Antigravity 中「${target.id}」的配置写入 ~/.duet/mcp/registry.json，并同步覆盖 Codex（原配置已自动备份）。`,
                          run: async () => {
                            await importMcpToSsot(target.id, "antigravity");
                            return `已以 Antigravity 版本为准统一「${target.id}」。`;
                          },
                        });
                      }}
                    >
                      以 Antigravity 为准
                    </button>
                  )}
                </div>
              )}
              <button
                type="button"
                aria-label="关闭预览"
                onClick={() => setPreview(null)}
                className="rounded-lg p-1 text-muted hover:bg-tint-hover"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="grid flex-1 grid-cols-1 gap-4 overflow-y-auto p-5 md:grid-cols-2">
              {preview.ssotSpec && (
                <div className="md:col-span-2">
                  <div className="mb-1 text-xs font-semibold text-info">
                    统一配置库（~/.duet/mcp/registry.json · {preview.id}）
                  </div>
                  <pre className="max-h-56 overflow-auto rounded-xl bg-tint p-3 font-mono text-xs text-secondary">
                    {JSON.stringify(preview.ssotSpec, null, 2)}
                  </pre>
                </div>
              )}
              {preview.codexSpec && (
                <div>
                  <div className="mb-1 text-xs font-semibold text-success">
                    Codex 版本（{preview.codexEnabled ? "已启用" : "已禁用"}）
                  </div>
                  <pre className="max-h-64 overflow-auto rounded-xl bg-tint p-3 font-mono text-xs text-secondary">
                    {JSON.stringify(preview.codexSpec, null, 2)}
                  </pre>
                </div>
              )}
              {preview.agySpec && (
                <div>
                  <div className="mb-1 text-xs font-semibold text-info">
                    Antigravity 版本（{preview.agyEnabled ? "已启用" : "已禁用"}）
                  </div>
                  <pre className="max-h-64 overflow-auto rounded-xl bg-tint p-3 font-mono text-xs text-secondary">
                    {JSON.stringify(preview.agySpec, null, 2)}
                  </pre>
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
