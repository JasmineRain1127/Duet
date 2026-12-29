import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft, ArrowRight, GitCompare, Pencil, Save } from "lucide-react";
import {
  diffRules,
  getRulesDraft,
  loadRules,
  saveRule,
  setRulesDraft,
} from "../lib/api";
import { cn } from "../lib/format";
import {
  EMPTY_RULES_DRAFT,
  clearSavedRuleDraft,
  initialSelectedAgyFile,
  resolveVisibleRules,
  selectAgyDraftFile,
  updateAgyDraft,
  updateCodexDraft,
} from "../lib/rulesDraft";
import type { DiffLine, RulesDraft, ToolKind } from "../types";

export const RULES_DRAFT_QUERY_KEY = ["rulesDraft"] as const;

export function RulesTab() {
  const qc = useQueryClient();
  const initialCached = qc.getQueryData<RulesDraft>(RULES_DRAFT_QUERY_KEY);
  const { data: cachedDraft } = useQuery({
    queryKey: RULES_DRAFT_QUERY_KEY,
    queryFn: getRulesDraft,
    staleTime: Infinity,
  });

  // Keep draft in synchronous React state so controlled <textarea> updates
  // immediately on every keystroke without async query-cache caret resets.
  const [draft, setDraft] = useState<RulesDraft>(() => initialCached ?? EMPTY_RULES_DRAFT);
  const draftRef = useRef<RulesDraft>(draft);
  draftRef.current = draft;
  const hydratedDraftRef = useRef<boolean>(initialCached !== undefined);
  const userEditedRef = useRef<boolean>(false);

  const [selectedAgyFile, setSelectedAgyFile] = useState<string>(() =>
    initialSelectedAgyFile(initialCached),
  );
  const [mode, setMode] = useState<"edit" | "diff">("edit");
  const [diffLines, setDiffLines] = useState<DiffLine[]>([]);
  const [notice, setNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (cachedDraft === undefined || hydratedDraftRef.current) return;
    hydratedDraftRef.current = true;
    if (userEditedRef.current) return;
    draftRef.current = cachedDraft;
    setDraft(cachedDraft);
    const restoredFile = initialSelectedAgyFile(cachedDraft);
    if (cachedDraft.selectedAgyFile || Object.keys(cachedDraft.agyContents).length > 0) {
      setSelectedAgyFile(restoredFile);
    }
  }, [cachedDraft]);

  const { data: rulesPair, refetch } = useQuery({
    queryKey: ["rules", selectedAgyFile],
    queryFn: () => loadRules(selectedAgyFile),
  });

  useEffect(() => {
    if (rulesPair && rulesPair.selectedAgyFile !== selectedAgyFile) {
      setSelectedAgyFile(rulesPair.selectedAgyFile);
    }
  }, [rulesPair, selectedAgyFile]);

  const { activeAgyFile, codexText, agyText, codexDirty, agyDirty } =
    resolveVisibleRules(draft, rulesPair, selectedAgyFile);

  const commitDraft = (updater: (prev: RulesDraft) => RulesDraft) => {
    userEditedRef.current = true;
    const next = updater(draftRef.current);
    draftRef.current = next;
    setDraft(next);
    qc.setQueryData(RULES_DRAFT_QUERY_KEY, next);
    void setRulesDraft(next);
  };

  const handleCodexChange = (nextContent: string) => {
    commitDraft((prev) =>
      updateCodexDraft(prev, nextContent, rulesPair?.codexContent, activeAgyFile),
    );
  };

  const handleAgyChange = (nextContent: string) => {
    commitDraft((prev) =>
      updateAgyDraft(prev, activeAgyFile, nextContent, rulesPair?.agyContent),
    );
  };

  const handleSelectAgyFile = (filename: string) => {
    setSelectedAgyFile(filename);
    const next = selectAgyDraftFile(draftRef.current, filename);
    if (next.selectedAgyFile !== draftRef.current.selectedAgyFile) {
      commitDraft(() => next);
    }
  };

  const saveMutation = useMutation({
    mutationFn: ({
      tool,
      filename,
      content,
    }: {
      tool: ToolKind;
      filename: string | null;
      content: string;
    }) => saveRule(tool, filename, content),
    onSuccess: (_, vars) => {
      setErrorMsg(null);
      const cleared = clearSavedRuleDraft(draftRef.current, vars.tool, vars.filename);
      draftRef.current = cleared;
      setDraft(cleared);
      qc.setQueryData(RULES_DRAFT_QUERY_KEY, cleared);
      setNotice(
        `已自动备份并保存 ${vars.tool === "codex" ? "Codex AGENTS.md" : `Antigravity ${vars.filename ?? "GEMINI.md"}`}`,
      );
      refetch();
    },
    onError: (e) => setErrorMsg(String(e)),
  });

  const handleToggleDiff = async () => {
    if (mode === "edit") {
      const lines = await diffRules(codexText, agyText);
      setDiffLines(lines);
      setMode("diff");
    } else {
      setMode("edit");
    }
  };

  return (
    <div className="space-y-4">
      <div className="glass-card flex flex-wrap items-center justify-between gap-3 p-4">
        <div>
          <div className="text-sm font-semibold text-ink">
            全局规则对照与同步
          </div>
          <div className="mt-0.5 text-xs text-muted">
            左：~/.codex/AGENTS.md ｜ 右：~/.gemini/config/rules/{activeAgyFile}（保存前自动备份）
          </div>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => {
              handleAgyChange(codexText);
              setNotice("已将 Codex 内容填入右侧编辑器（点击右侧「保存」后写入磁盘）");
            }}
            className="inline-flex items-center gap-1 rounded-xl border border-edge px-3 py-1.5 text-xs font-medium text-secondary hover:bg-tint-hover"
          >
            Codex <ArrowRight className="h-3 w-3" /> Agy
          </button>
          <button
            type="button"
            onClick={() => {
              handleCodexChange(agyText);
              setNotice("已将 Antigravity 内容填入左侧编辑器（点击左侧「保存」后写入磁盘）");
            }}
            className="inline-flex items-center gap-1 rounded-xl border border-edge px-3 py-1.5 text-xs font-medium text-secondary hover:bg-tint-hover"
          >
            <ArrowLeft className="h-3 w-3" /> Agy → Codex
          </button>
          <button
            type="button"
            onClick={handleToggleDiff}
            className="glass-primary inline-flex items-center gap-1.5 rounded-xl px-3.5 py-1.5 text-xs font-medium"
          >
            {mode === "edit" ? (
              <>
                <GitCompare className="h-3.5 w-3.5" />
                差异对比
              </>
            ) : (
              <>
                <Pencil className="h-3.5 w-3.5" />
                返回编辑
              </>
            )}
          </button>
        </div>
      </div>

      {notice && (
        <div className="rounded-xl border border-success/20 bg-success/10 px-4 py-2.5 text-xs text-success">
          {notice}
        </div>
      )}
      {errorMsg && (
        <div className="rounded-xl border border-danger/20 bg-danger/10 px-4 py-2.5 text-xs text-danger">
          {errorMsg}
        </div>
      )}

      {mode === "edit" ? (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          {/* Codex AGENTS.md */}
          <div className="glass-card flex flex-col p-4">
            <div className="mb-2.5 flex items-center justify-between">
              <div className="flex items-center gap-2">
                <span className="text-xs font-semibold text-success">
                  Codex · AGENTS.md
                </span>
                {codexDirty && (
                  <span className="rounded-full bg-warning/15 px-2 py-0.5 text-[10px] font-medium text-warning">
                    未保存草稿
                  </span>
                )}
              </div>
              <button
                type="button"
                disabled={saveMutation.isPending}
                onClick={() =>
                  saveMutation.mutate({
                    tool: "codex",
                    filename: null,
                    content: codexText,
                  })
                }
                className="inline-flex items-center gap-1 rounded-lg bg-success-solid px-3 py-1 text-xs font-medium text-on-solid hover:bg-success-solid/85 disabled:opacity-60"
              >
                <Save className="h-3 w-3" />
                保存 Codex
              </button>
            </div>
            <textarea
              rows={18}
              value={codexText}
              onChange={(e) => handleCodexChange(e.target.value)}
              placeholder="~/.codex/AGENTS.md 当前为空"
              className="glass-input w-full flex-1 rounded-xl p-3 font-mono text-xs leading-relaxed focus:border-success"
            />
          </div>

          {/* Antigravity rules/*.md */}
          <div className="glass-card flex flex-col p-4">
            <div className="mb-2.5 flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span className="text-xs font-semibold text-info">
                  Antigravity
                </span>
                <select
                  value={activeAgyFile}
                  onChange={(e) => handleSelectAgyFile(e.target.value)}
                  className="rounded-lg border border-edge bg-tint px-2 py-0.5 text-xs"
                >
                  {(rulesPair?.agyFiles ?? [{ filename: "GEMINI.md", path: "" }]).map(
                    (f) => (
                      <option key={f.filename} value={f.filename}>
                        {f.filename}
                      </option>
                    ),
                  )}
                </select>
                {agyDirty && (
                  <span className="rounded-full bg-warning/15 px-2 py-0.5 text-[10px] font-medium text-warning">
                    未保存草稿
                  </span>
                )}
              </div>
              <button
                type="button"
                disabled={saveMutation.isPending}
                onClick={() =>
                  saveMutation.mutate({
                    tool: "antigravity",
                    filename: activeAgyFile,
                    content: agyText,
                  })
                }
                className="inline-flex items-center gap-1 rounded-lg bg-info-solid px-3 py-1 text-xs font-medium text-on-solid hover:bg-info-solid/85 disabled:opacity-60"
              >
                <Save className="h-3 w-3" />
                保存 Agy
              </button>
            </div>
            <textarea
              rows={18}
              value={agyText}
              onChange={(e) => handleAgyChange(e.target.value)}
              placeholder="~/.gemini/config/rules/GEMINI.md 当前为空"
              className="glass-input w-full flex-1 rounded-xl p-3 font-mono text-xs leading-relaxed focus:border-info"
            />
          </div>
        </div>
      ) : (
        <div className="glass-card overflow-hidden">
          <div className="border-b border-edge bg-tint px-4 py-2 text-xs text-muted">
            行级差异（红：仅 Codex 有 ｜ 绿：仅 Antigravity 有）
          </div>
          <div className="max-h-[540px] overflow-auto font-mono text-xs">
            {diffLines.length === 0 ? (
              <div className="p-6 text-center text-muted">两侧内容均为空</div>
            ) : (
              diffLines.map((line, i) => (
                <div
                  key={i}
                  className={cn(
                    "flex gap-3 px-4 py-0.5 whitespace-pre-wrap",
                    line.kind === "removed" &&
                      "bg-danger/10 text-danger",
                    line.kind === "added" &&
                      "bg-success/10 text-success",
                    line.kind === "equal" && "text-secondary",
                  )}
                >
                  <span className="w-6 shrink-0 select-none text-right text-muted">
                    {line.leftLine ?? ""}
                  </span>
                  <span className="w-6 shrink-0 select-none text-right text-muted">
                    {line.rightLine ?? ""}
                  </span>
                  <span className="w-3 shrink-0 select-none font-bold">
                    {line.kind === "removed"
                      ? "-"
                      : line.kind === "added"
                        ? "+"
                        : " "}
                  </span>
                  <span className="flex-1 break-all">{line.text}</span>
                </div>
              ))
            )}
          </div>
        </div>
      )}
    </div>
  );
}
