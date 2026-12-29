import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, ChevronDown, ChevronRight, Eye, Plus, RefreshCw, Search, X } from "lucide-react";
import {
  detachSkill,
  importAllSkillsToSsot,
  importSkillToSsot,
  installLocalSkill,
  setSkillsShared,
  readSkillMarkdown,
  toggleSkill,
} from "../lib/api";
import { cn } from "../lib/format";
import { SkillDiscoveryPanel, SkillSwitch, type SkillAction as Action } from "./SkillDiscoveryPanel";
import { matchesSkill, skillGuide } from "../lib/skillGuide";
import { inventoryQuery, useSkillTranslations } from "../lib/skillTranslations";
import { discoveryKey } from "../lib/skillDiscovery";
import type { SkillEntry, ToolKind } from "../types";

const names = { codex: "Codex", antigravity: "反重力" };
const clients = ["codex", "antigravity"] as const;
const statusOf = (s: SkillEntry, t: ToolKind) => (t === "codex" ? s.codexStatus : s.agyStatus);
const filters = ["全部", "仅单端", "已共享", "待核对"] as const;
const button =
  "glass-button inline-flex items-center justify-center gap-1 px-2.5 py-1.5 text-xs disabled:opacity-40";

const bothLinked = (s: SkillEntry) => clients.every((t) => statusOf(s, t) === "linkedToSsot");
const columns =
  "grid grid-cols-[1.1rem_minmax(0,1fr)_4rem_5rem_5.5rem_3.6rem] items-center gap-2 px-4 text-xs";

export function SkillsTab() {
  const qc = useQueryClient();
  const [selection, setSelection] = useState<string[]>([]);
  const [showPlugins, setShowPlugins] = useState(false);
  const [original, setOriginal] = useState(false);
  const [filter, setFilter] = useState<(typeof filters)[number]>("全部");
  const [query, setQuery] = useState("");
  const [folder, setFolder] = useState("");
  const [adding, setAdding] = useState(false);
  const [targets, setTargets] = useState<ToolKind[]>([...clients]);
  const [expanded, setExpanded] = useState("");
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const [confirm, setConfirm] = useState<Action | null>(null);
  const [preview, setPreview] = useState<{
    id: string;
    codexText: string | null;
    agyText: string | null;
    ssotText: string | null;
  } | null>(null);
  const {
    data: inventory,
    isFetching,
    error: loadError,
    refetch,
  } = useQuery(inventoryQuery);
  const { translations, message: translationMessage, retry } = useSkillTranslations(inventory);
  const action = useMutation({
    mutationFn: (a: Action) => a.run(),
    onSuccess: (message) => {
      setNotice(message);
      setSelection([]);
      setExpanded("");
      setAdding(false);
      setFolder("");
      setTargets([...clients]);
    },
    onError: (err) => setError(String(err)),
    onSettled: () => {
      setConfirm(null);
      qc.invalidateQueries({ queryKey: ["skills"] });
      qc.invalidateQueries({ queryKey: discoveryKey });
    },
  });
  function run(a: Action) {
    setError("");
    setNotice("");
    action.mutate(a);
  }
  function share(ids: string[], enabled: boolean) {
    const change = {
      label: enabled ? "两端共享" : "关闭两端共享",
      details: enabled
        ? "备份现有本地版本，让所选技能在两端使用同一份文件。冲突项目会跳过。"
        : "仅移除两端的共享链接，保留工具库文件和本地独立副本。",
      run: async () => {
        const report = await setSkillsShared(ids, enabled);
        const failures = Object.entries(report.failed);
        const message = enabled
          ? `已为 ${report.completed.length} 个技能设置两端共享。`
          : `已关闭 ${report.completed.length} 个技能的两端共享。`;
        if (failures.length) throw new Error(message + failures.map(([id, e]) => id + " · " + e).join("；"));
        return message + (enabled ? "请在新会话中确认可用。" : "共享文件仍保留。");
      },
    };
    if (ids.length > 1) ask(change);
    else run(change);
  }
  function ask(a: Action) {
    setError("");
    setNotice("");
    setConfirm(a);
  }
  const entries = inventory?.userSkills ?? [];
  const pluginSkills = inventory?.pluginSkills ?? [];
  const pluginMatches = pluginSkills.filter((p) => matchesSkill(p, query, translations));
  const matches = entries.filter((s) => {
    if (!matchesSkill(s, query, translations)) return false;
    if (filter === "仅单端") return (s.codexStatus === "missing") !== (s.agyStatus === "missing");
    if (filter === "待核对") return s.hasConflict;
    if (filter === "已共享") return clients.every((t) => statusOf(s, t) === "linkedToSsot");
    return true;
  });
  const selectable = matches.filter((s) => !s.hasConflict);
  const selected = selectable.filter((s) => selection.includes(s.id));
  async function openPreview(s: SkillEntry) {
    try {
      const [codexText, agyText, ssotText] = await Promise.all([
        ...clients.map((t) => (statusOf(s, t) === "missing" ? null : readSkillMarkdown(s.id, t))),
        s.inSsot ? readSkillMarkdown(s.id) : null,
      ]);
      setPreview({ id: s.id, codexText, agyText, ssotText });
    } catch (err) {
      setError(String(err));
    }
  }
  function install(s: SkillEntry, t: ToolKind) {
    ask({
      label: "安装到 " + names[t],
      details:
        s.id +
        " 将使用工具库里的共享版本。" +
        (s.inSsot ? "其他端保持不变。" : "现有文件夹会先备份，再改为引用同一份文件。"),
      run: async () => {
        await toggleSkill(s.id, t, true);
        return s.id + " 已安装到 " + names[t] + "。请在新会话中确认可用。";
      },
    });
  }

  return (
    <div className="space-y-3">
      <SkillDiscoveryPanel
        entries={entries}
        translations={translations}
        original={original}
        ask={ask}
        run={run}
        share={share}
        busy={action.isPending}
        review={(s) => {
          setFilter("全部");
          setQuery(s.id);
          setExpanded(s.id);
          setError("");
          void openPreview(s);
        }}
      />
      <div className="flex flex-wrap items-center gap-2">
        <label className="glass-input flex min-w-40 flex-1 items-center gap-2 px-3 py-2">
          <Search className="size-4 text-muted" />
          <input
            className="min-w-0 flex-1 bg-transparent text-xs outline-none"
            type="search"
            aria-label="搜索技能"
            placeholder="搜索中英文名称、用途或插件"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setShowPlugins(Boolean(e.target.value.trim()));
            }}
          />
        </label>
        <div role="group" aria-label="技能说明语言" className="glass-inset flex items-center gap-0.5 p-0.5">
          {["中文", "原文"].map((label, i) => (
            <button
              key={label}
              type="button"
              aria-pressed={original === (i === 1)}
              onClick={() => setOriginal(i === 1)}
              className={cn(
                "rounded-lg px-2.5 py-1.5 text-xs font-medium",
                original === (i === 1) ? "glass-primary" : "text-secondary hover:bg-tint-hover",
              )}
            >
              {label}
            </button>
          ))}
        </div>
        <button
          className={button}
          aria-label="刷新技能"
          onClick={() => {
            void refetch();
            retry?.();
            void qc.invalidateQueries({ queryKey: discoveryKey });
          }}
        >
          <RefreshCw className={cn("size-4", isFetching && "animate-spin")} />
        </button>
        <button
          className={button}
          disabled={!entries.length}
          onClick={() =>
            ask({
              label: "整理已有技能",
              details:
                "备份后，将内容一致或仅在一端安装的技能移入共享库，保留当前安装范围。跳过内容冲突和同名重复项。",
              run: async () => {
                const r = await importAllSkillsToSsot();
                return (
                  "整理完成，新增 " +
                  r.imported.length +
                  " 个共享版本，跳过 " +
                  r.conflicts.length +
                  " 个待核对项目。"
                );
              },
            })
          }
        >
          整理已有技能
        </button>
        <button
          className="glass-primary flex items-center gap-1 rounded-lg px-3 py-2 text-xs font-medium"
          aria-expanded={adding}
          onClick={() => setAdding(!adding)}
        >
          <Plus className="size-4" />
          添加技能
        </button>
      </div>
      {!original && translationMessage && (
        <div role="status" className="px-1 text-[11px] text-secondary">
          {translationMessage}
          {retry && <button className="ml-2 font-medium text-info" onClick={retry}>重试翻译</button>}
        </div>
      )}
      {adding && (
        <form
          className="glass-card space-y-3 p-4 text-xs"
          onSubmit={(e) => {
            e.preventDefault();
            ask({
              label: "导入并安装",
              details:
                "从 " +
                folder +
                " 复制到共享库，并安装到 " +
                targets.map((t) => names[t]).join(" 和 ") +
                "。原文件保留。",
              run: async () => (await installLocalSkill(folder, targets)) + " 已安装。请在新会话中确认可用。",
            });
          }}
        >
          <label className="block font-medium">
            本地技能文件夹 · 需包含 SKILL.md
            <input
              className="glass-input mt-2 block w-full px-3 py-2 font-normal"
              placeholder="~/Downloads/paper-review"
              value={folder}
              onChange={(e) => setFolder(e.target.value)}
              required
            />
          </label>
          <div className="flex flex-wrap items-center gap-4">
            安装到
            {clients.map((t) => (
              <label className="flex items-center gap-1.5" key={t}>
                <input
                  type="checkbox"
                  checked={targets.includes(t)}
                  onChange={(e) =>
                    setTargets(e.target.checked ? [...targets, t] : targets.filter((x) => x !== t))
                  }
                />
                {names[t]}
              </label>
            ))}
            <button disabled={!targets.length || !folder.trim()} className={cn(button, "ml-auto")}>
              预览安装
            </button>
          </div>
        </form>
      )}
      <div className="glass-card overflow-hidden" aria-busy={action.isPending}>
        <div className="flex flex-wrap items-center gap-1 border-b border-divider p-3 text-xs">
          {filters.map((f) => (
            <button
              className="glass-pill px-3 py-1.5"
              aria-pressed={filter === f}
              key={f}
              onClick={() => setFilter(f)}
            >
              {f}
            </button>
          ))}
          <span className="ml-auto pr-1 text-muted">{matches.length} 个个人技能</span>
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
            <span className="mr-auto">已选 {selected.length} 个技能</span>
            <button
              className={button}
              disabled={action.isPending}
              onClick={() =>
                share(
                  selected.map((s) => s.id),
                  true,
                )
              }
            >
              两端共享
            </button>
            <button
              className={button}
              disabled={
                action.isPending ||
                !selected.every((s) =>
                  clients.every((t) => ["missing", "linkedToSsot"].includes(statusOf(s, t))),
                )
              }
              onClick={() =>
                share(
                  selected.map((s) => s.id),
                  false,
                )
              }
            >
              关闭两端共享
            </button>
            <button className={button} onClick={() => setSelection([])}>
              取消选择
            </button>
          </div>
        )}
        <div className={cn(columns, "bg-tint py-2.5 text-muted")}>
          <input
            type="checkbox"
            aria-label="全选可共享技能"
            disabled={!selectable.length}
            checked={!!selectable.length && selected.length === selectable.length}
            ref={(el) => {
              if (el) el.indeterminate = selected.length > 0 && selected.length < selectable.length;
            }}
            onChange={(e) => setSelection(e.target.checked ? selectable.map((s) => s.id) : [])}
          />
          <span>技能</span>
          <span className="text-center">两端共享</span>
          <span className="text-center">Codex</span>
          <span className="text-center">反重力</span>
          <span className="text-center">操作</span>
        </div>
        {!matches.length && (
          <p className="p-8 text-center text-sm text-muted">
            {isFetching
              ? "正在读取…"
              : entries.length
                ? query.trim() && pluginMatches.length
                  ? "个人技能无匹配，下方有相关插件技能"
                  : "没有符合条件的个人技能"
                : "未找到用户技能，可从本地文件夹添加"}
          </p>
        )}
        {matches.map((s) => {
          const guide = original ? undefined : skillGuide(s, translations);
          const linked = bothLinked(s);
          const anyInstalled = clients.some((t) => statusOf(s, t) !== "missing");
          const open = expanded === s.id;
          return (
            <section key={s.id} aria-label={s.name} className="border-b border-divider last:border-0">
              <div className={cn(columns, "py-3", selection.includes(s.id) && "bg-tint")}>
                <input
                  type="checkbox"
                  aria-label={`选择 ${s.name}`}
                  checked={selection.includes(s.id)}
                  disabled={s.hasConflict}
                  onChange={(e) =>
                    setSelection(
                      e.target.checked ? [...selection, s.id] : selection.filter((id) => id !== s.id),
                    )
                  }
                />
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5 font-semibold">
                    <span className="shrink-0 max-w-full truncate" title={s.name}>
                      {guide?.title ?? s.name}
                    </span>
                    {guide?.title && guide.title !== s.id && (
                      <span className="truncate font-mono text-[10.5px] font-normal text-muted" title={s.id}>
                        {s.id}
                      </span>
                    )}
                    {s.hasConflict && (
                      <span className="flex shrink-0 items-center gap-1 text-[11px] text-warning">
                        <AlertTriangle className="size-3" />
                        待核对
                      </span>
                    )}
                  </div>
                  <p
                    className={cn(
                      "mt-1 break-words text-[11px] leading-relaxed text-secondary",
                      guide && !open && "line-clamp-2",
                    )}
                    title={guide?.summary ?? s.description}
                  >
                    {guide?.automatic && (
                      <span className="mr-1 text-muted">{guide.summary ? "系统翻译 ·" : "系统翻译"}</span>
                    )}
                    {guide?.summary || s.description || (!guide && s.id)}
                  </p>
                </div>
                <div className="flex justify-center">
                  <SkillSwitch
                    label={`${s.name} · 两端共享`}
                    on={linked}
                    mixed={!linked && anyInstalled}
                    disabled={s.hasConflict || action.isPending}
                    onClick={() => share([s.id], !linked)}
                  />
                </div>
                {clients.map((t) => {
                  const state = statusOf(s, t);
                  const isLinked = state === "linkedToSsot";
                  const local = !isLinked && state !== "missing";
                  return (
                    <div className="flex justify-center" key={t}>
                      {local ? (
                        <button
                          type="button"
                          className="rounded-full border border-divider bg-tint px-2 py-0.5 text-[11px] text-secondary hover:bg-tint-hover"
                          disabled={s.hasConflict || action.isPending}
                          title={s.hasConflict ? "请先核对版本" : "已安装，点击改用共享版"}
                          aria-label={`${s.name} · ${names[t]} · 本地版`}
                          onClick={() => install(s, t)}
                        >
                          {state === "localCopyDiffers" ? "内容不同" : "本地版"}
                        </button>
                      ) : (
                        <SkillSwitch
                          label={`${s.name} · ${names[t]} · ${isLinked ? "移除共享链接" : "安装共享版"}`}
                          disabled={s.hasConflict || action.isPending}
                          on={isLinked}
                          onClick={() =>
                            run({
                              label: "切换共享",
                              details: "",
                              run: async () => {
                                await toggleSkill(s.id, t, !isLinked);
                                return isLinked
                                  ? `已移除 ${names[t]} 的链接，共享文件仍保留。`
                                  : `已链接到 ${names[t]}，请在新会话中确认可用。`;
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
                    className={button}
                    aria-label={"管理 " + s.name}
                    aria-expanded={open}
                    onClick={() => setExpanded(open ? "" : s.id)}
                  >
                    {open ? "收起" : "管理"}
                  </button>
                </div>
              </div>
              {open && (
                <div className="space-y-2 bg-tint px-4 py-3 text-xs">
                  {guide?.example && (
                    <p className="break-words leading-relaxed text-secondary">
                      <span className="mr-2 font-medium text-info">可以这样问</span>「{guide.example}」
                    </p>
                  )}
                  {guide && s.description && (
                    <details className="break-words text-secondary">
                      <summary className="cursor-pointer text-muted">查看原文 · {s.id}</summary>
                      <p className="mt-1 whitespace-pre-wrap leading-relaxed">{s.description}</p>
                    </details>
                  )}
                  <button className={button} onClick={() => openPreview(s)}>
                    <Eye className="size-3.5" />
                    查看 SKILL.md
                  </button>
                  {s.duplicateCodex ? (
                    <p>
                      两个 Codex 目录存在同名项目，已暂停修改。请核对 ~/.agents/skills 和 ~/.codex/skills。
                    </p>
                  ) : (
                    <>
                      <p className="text-muted">
                        {s.inSsot ? "共享文件位于 " + inventory?.ssotDir + "/" + s.id : "尚未加入共享库"}
                        {s.hasConflict ? " · 请先核对版本和附带文件，再选择来源。" : ""}
                      </p>
                      {clients.map((t) => {
                        const v = statusOf(s, t);
                        return (
                          <div className="flex flex-wrap items-center gap-2" key={t}>
                            <span className="w-24 font-medium">{names[t]}</span>
                            {v === "missing" ? (
                              <button
                                className={button}
                                disabled={s.hasConflict}
                                onClick={() => install(s, t)}
                              >
                                安装到此端
                              </button>
                            ) : v === "linkedToSsot" ? (
                              <>
                                <button
                                  className={button}
                                  onClick={() =>
                                    ask({
                                      label: "保留独立副本",
                                      details:
                                        s.id + " 将复制到 " + names[t] + "，此后该端不再跟随共享版本更新。",
                                      run: async () => {
                                        await detachSkill(s.id, t);
                                        return "已恢复为本地独立副本。";
                                      },
                                    })
                                  }
                                >
                                  保留独立副本
                                </button>
                                <button
                                  className={cn(button, "text-danger")}
                                  onClick={() =>
                                    ask({
                                      label: "移出此端",
                                      details:
                                        "仅移除 " +
                                        names[t] +
                                        " 对 " +
                                        s.id +
                                        " 的引用。共享文件和另一端保留，之后可以重新安装。",
                                      run: async () => {
                                        await toggleSkill(s.id, t, false);
                                        return "已移出 " + names[t] + "，共享文件仍保留。";
                                      },
                                    })
                                  }
                                >
                                  移出此端
                                </button>
                              </>
                            ) : (
                              <button
                                className={button}
                                onClick={() =>
                                  ask({
                                    label: "使用 " + names[t] + " 版本",
                                    details:
                                      "将 " +
                                      s.id +
                                      " 备份后设为共享版本。所有已连接的端都会使用这份内容，其他独立副本保持不变。",
                                    run: async () => {
                                      await importSkillToSsot(s.id, t);
                                      return "已保存共享版本。";
                                    },
                                  })
                                }
                              >
                                以此端版本共享
                              </button>
                            )}
                          </div>
                        );
                      })}
                    </>
                  )}
                </div>
              )}
            </section>
          );
        })}
      </div>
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
            <button autoFocus className={button} disabled={action.isPending} onClick={() => setConfirm(null)}>
              取消
            </button>
            <button
              className="glass-primary rounded-lg px-3 py-1.5 text-xs"
              disabled={action.isPending}
              onClick={() => action.mutate(confirm)}
            >
              确认
            </button>
          </div>
        </dialog>
      )}
      {/* 插件自带 Skills（只读） */}
      <div className="glass-card">
        <button
          type="button"
          aria-expanded={showPlugins}
          onClick={() => setShowPlugins((v) => !v)}
          className="flex w-full items-center justify-between px-4 py-3 text-left text-sm font-medium text-ink"
        >
          <span>
            插件内置技能{" "}
            <span className="ml-1 text-xs font-normal text-muted">
              只读 ·{" "}
              {query.trim()
                ? `匹配 ${pluginMatches.length} / ${pluginSkills.length}`
                : `${pluginSkills.length} 条`}
            </span>
          </span>
          {showPlugins ? (
            <ChevronDown className="size-4 text-muted" />
          ) : (
            <ChevronRight className="size-4 text-muted" />
          )}
        </button>
        {showPlugins && (
          <div className="border-t border-divider p-4">
            {!pluginMatches.length && <p className="text-center text-xs text-muted">没有匹配的插件技能</p>}
            <div className="grid grid-cols-1 gap-2 md:grid-cols-2">
              {pluginMatches.map((p) => {
                const guide = original ? undefined : skillGuide(p, translations);
                return (
                  <div key={p.path} className="min-w-0 rounded-xl border border-divider bg-tint p-3">
                    <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                      <span className="min-w-0 break-words text-xs font-semibold text-ink">
                        {guide?.title ?? p.name}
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
                    {(guide?.title ?? p.name) !== p.id && (
                      <p className="mt-1 break-all font-mono text-[10.5px] text-muted">{p.id}</p>
                    )}
                    <p className="mt-1 break-words text-[11px] leading-relaxed text-secondary">
                      {guide?.automatic && (
                        <span className="mr-1 text-muted">{guide.summary ? "系统翻译 ·" : "系统翻译"}</span>
                      )}
                      {guide?.summary ?? p.description}
                    </p>
                    {guide && p.description && (
                      <details className="mt-1.5 text-[11px] text-muted">
                        <summary className="cursor-pointer">查看原文</summary>
                        <p className="mt-1 whitespace-pre-wrap break-words leading-relaxed">
                          {p.description}
                        </p>
                      </details>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </div>

      {/* SKILL.md 预览弹窗 */}
      {preview && (
        <div
          role="dialog"
          aria-label="查看技能"
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
        >
          <div
            style={{ background: "var(--glass-tooltip)" }}
            className="glass-card flex max-h-[85vh] w-full max-w-4xl flex-col shadow-xl"
          >
            <div className="flex items-center justify-between border-b border-edge px-5 py-3.5">
              <div className="font-mono text-sm font-semibold text-ink">{preview.id} — SKILL.md 预览</div>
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
              {preview.ssotText !== null && (
                <div className="md:col-span-2">
                  <div className="mb-1 text-xs font-semibold text-info">
                    共享版本（~/.duet/skills/{preview.id}）
                  </div>
                  <pre className="max-h-60 overflow-auto rounded-xl bg-tint p-3 font-mono text-xs text-secondary">
                    {preview.ssotText}
                  </pre>
                </div>
              )}
              {preview.codexText !== null && (
                <div>
                  <div className="mb-1 text-xs font-semibold text-success">Codex 版本</div>
                  <pre className="max-h-72 overflow-auto rounded-xl bg-tint p-3 font-mono text-xs text-secondary">
                    {preview.codexText}
                  </pre>
                </div>
              )}
              {preview.agyText !== null && (
                <div>
                  <div className="mb-1 text-xs font-semibold text-info">Antigravity 版本</div>
                  <pre className="max-h-72 overflow-auto rounded-xl bg-tint p-3 font-mono text-xs text-secondary">
                    {preview.agyText}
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
