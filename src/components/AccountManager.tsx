import { useRef, useState, type FormEvent } from "react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ChevronRight, Ellipsis, Info, Pencil, Plus, Trash2, Users, X } from "lucide-react";
import { deleteAgyAccount, setActiveAgyAccount, upsertAgyAccount } from "../lib/api";
import { cn, formatDateTimeZh } from "../lib/format";
import type { AgyAccountSnapshot } from "../types";
import { GeminiAccountIcon } from "./BrandIcons";

export function AccountIcon({ id, index }: { id: string; index?: number }) {
  return <GeminiAccountIcon id={id} index={index} />;
}

export function AccountBadge({ active }: { active: boolean }) {
  return (
    <span
      className={cn(
        "inline-flex shrink-0 items-center gap-1.5 rounded-full px-1.5 py-0.5 text-[10px] font-medium",
        active ? "bg-emerald-500/12 text-success" : "bg-tint text-secondary",
      )}
    >
      {active && <span className="size-1.5 rounded-full bg-emerald-500" />}
      {active ? "使用中" : "快照"}
    </span>
  );
}

function AccountForm({
  label,
  initialName,
  busy,
  onSave,
  onCancel,
}: {
  label: string;
  initialName: string;
  busy: boolean;
  onSave: (name: string) => void;
  onCancel: () => void;
}) {
  const [name, setName] = useState(initialName);
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (name.trim()) onSave(name.trim());
  };
  return (
    <form
      onSubmit={submit}
      className="flex flex-wrap items-center gap-1.5"
      onKeyDown={(event) => {
        if (event.key === "Escape" && !busy) onCancel();
      }}
    >
      <input
        autoFocus
        aria-label={label}
        placeholder={label}
        value={name}
        onChange={(event) => setName(event.target.value)}
        className="glass-input min-w-18 flex-1 px-2 py-1.5 text-xs"
      />
      <button
        type="submit"
        disabled={busy || !name.trim()}
        className="glass-primary rounded-lg px-2 py-1.5 text-xs font-semibold disabled:opacity-45"
      >
        保存
      </button>
      <button
        type="button"
        onClick={onCancel}
        disabled={busy}
        className="glass-button px-2 py-1.5 text-xs disabled:opacity-45"
      >
        取消
      </button>
    </form>
  );
}

export function AccountManager({
  accounts,
  isRefreshing,
}: {
  accounts: AgyAccountSnapshot[];
  isRefreshing: boolean;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const qc = useQueryClient();
  const [editedId, setEditedId] = useState<string | null | undefined>(undefined);
  const [actionsId, setActionsId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const save = useMutation({
    mutationFn: ({ id, label }: { id: string | null; label: string }) => upsertAgyAccount(id, label),
    onSuccess: (snapshot) => {
      qc.setQueryData(["snapshot"], snapshot);
      setEditedId(undefined);
    },
    onError: (reason) => setError(String(reason)),
  });
  const activate = useMutation({
    mutationFn: ({ id, refresh }: { id: string; refresh: boolean }) => setActiveAgyAccount(id, refresh),
    onSuccess: (snapshot) => qc.setQueryData(["snapshot"], snapshot),
    onError: (reason) => setError(String(reason)),
  });
  const remove = useMutation({
    mutationFn: deleteAgyAccount,
    onSuccess: (snapshot) => qc.setQueryData(["snapshot"], snapshot),
    onError: (reason) => setError(String(reason)),
  });
  const busy = isRefreshing || save.isPending || activate.isPending || remove.isPending;
  const canDeleteStandby = accounts.filter((account) => !account.isActive).length > 1;
  const edit = (id: string | null) => {
    setError(null);
    setActionsId(null);
    setEditedId(id);
  };
  const submit = (id: string | null, label: string) => {
    setError(null);
    save.mutate({ id, label });
  };

  return (
    <>
      <button
        type="button"
        aria-haspopup="dialog"
        className="glass-button flex w-full items-center gap-2 px-3 py-2 text-xs font-medium"
        onClick={(event) => {
          const panel = dialog.current;
          if (!panel) return;
          const rect = event.currentTarget.getBoundingClientRect();
          panel.showModal();
          const left = rect.left - panel.offsetWidth - 28;
          panel.style.left = `clamp(12px, ${left}px, 100vw - ${panel.offsetWidth + 12}px)`;
          panel.style.top = `clamp(12px, ${rect.bottom - panel.offsetHeight}px, 100vh - ${panel.offsetHeight + 12}px)`;
        }}
      >
        <Users className="size-4" />
        管理账号
        <ChevronRight className="ml-auto size-4" />
      </button>
      <dialog
        ref={dialog}
        aria-labelledby="account-management-title"
        className="glass-scroll fixed m-0 max-h-[min(80vh,calc(100vh_-_8rem))] w-[400px] max-w-[calc(100vw_-_24px)] overflow-y-auto rounded-2xl border border-edge bg-[var(--glass-tooltip)] text-ink shadow-xl backdrop:bg-slate-950/10"
        onClose={() => {
          setEditedId(undefined);
          setActionsId(null);
          setError(null);
        }}
        onClick={(event) => {
          if (event.target === event.currentTarget) dialog.current?.close();
        }}
      >
        <div className="px-5 pt-4">
          <header className="mb-2 flex items-center gap-3">
            <h2 id="account-management-title" className="mr-auto text-base font-semibold">
              账号管理
            </h2>
            <button
              type="button"
              onClick={() => edit(null)}
              disabled={busy || editedId === null}
              className="flex items-center gap-1 text-xs font-medium text-info disabled:opacity-45"
            >
              <Plus className="size-4" />
              添加账号
            </button>
            <button
              className="rounded-full bg-tint p-1 text-secondary"
              aria-label="关闭"
              onClick={() => dialog.current?.close()}
            >
              <X className="size-4" />
            </button>
          </header>
          {editedId === null && (
            <AccountForm
              label="新账号名称"
              initialName=""
              busy={busy}
              onSave={(label) => submit(null, label)}
              onCancel={() => setEditedId(undefined)}
            />
          )}
          {error && (
            <p role="alert" className="py-2 text-xs text-danger">
              {error}
            </p>
          )}
          <ul className="divide-y divide-divider">
            {accounts.map((account, index) => (
              <li
                key={account.id}
                className="space-y-2 py-3"
                title={account.updatedAt ? `额度同步于 ${formatDateTimeZh(account.updatedAt)}` : undefined}
              >
                <div className="flex items-center gap-2.5">
                  <AccountIcon id={account.id} index={index} />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="truncate text-sm font-semibold" title={account.label}>
                        {account.label}
                      </span>
                      {account.isActive && <AccountBadge active />}
                    </div>
                    <p className="truncate text-xs text-muted" title={account.boundEmail ?? undefined}>
                      {account.boundEmail ?? "尚未绑定"}
                    </p>
                  </div>
                  <button
                    type="button"
                    aria-label={`重命名${account.label}`}
                    onClick={() => edit(account.id)}
                    disabled={busy}
                    className="flex items-center gap-1 text-xs text-secondary hover:text-ink disabled:opacity-45"
                  >
                    <Pencil className="size-3" />
                    改名
                  </button>
                  {!account.isActive && (
                    <button
                      type="button"
                      aria-label={`${account.label}档位操作`}
                      title="档位操作"
                      aria-expanded={actionsId === account.id}
                      className="rounded-md p-1 hover:bg-tint-hover"
                      onClick={() => setActionsId(actionsId === account.id ? null : account.id)}
                    >
                      <Ellipsis className="size-4" />
                    </button>
                  )}
                </div>
                {!account.isActive && actionsId === account.id && (
                  <div className="mt-1.5 flex flex-wrap gap-1 text-[11px]">
                    {(
                      [
                        ["设为当前并刷新", true],
                        ["仅设为当前", false],
                      ] as const
                    ).map(([label, refresh]) => (
                      <button
                        key={label}
                        type="button"
                        disabled={busy}
                        className="glass-button whitespace-nowrap px-1.5 py-1 disabled:opacity-45"
                        onClick={() => {
                          setActionsId(null);
                          setError(null);
                          activate.mutate({ id: account.id, refresh });
                        }}
                      >
                        {label}
                      </button>
                    ))}
                    {canDeleteStandby && (
                      <button
                        type="button"
                        disabled={busy}
                        className="glass-button flex items-center gap-1 whitespace-nowrap px-1.5 py-1 text-danger disabled:opacity-45"
                        onClick={() => {
                          if (!window.confirm(`删除「${account.label}」的本地额度档位？`)) return;
                          setActionsId(null);
                          if (editedId === account.id) setEditedId(undefined);
                          setError(null);
                          remove.mutate(account.id);
                        }}
                      >
                        <Trash2 className="size-3" aria-hidden="true" />
                        删除档位
                      </button>
                    )}
                  </div>
                )}
                {editedId === account.id && (
                  <div className="mt-1.5">
                    <AccountForm
                      key={account.id}
                      label="账号显示名称"
                      initialName={account.label}
                      busy={busy}
                      onSave={(label) => submit(account.id, label)}
                      onCancel={() => setEditedId(undefined)}
                    />
                  </div>
                )}
              </li>
            ))}
          </ul>
        </div>
        <footer className="flex items-center gap-2 bg-tint px-5 py-3 text-xs text-secondary">
          <Info className="size-4 shrink-0" />
          在反重力中切换账号后，Duet 会自动同步。
        </footer>
      </dialog>
    </>
  );
}
