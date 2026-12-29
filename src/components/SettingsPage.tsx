import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Archive,
  Bell,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  FolderOpen,
  Link2,
  Monitor,
  Moon,
  Save,
  Sun,
  Trash2,
  Unlink,
} from "lucide-react";
import {
  clearBackups,
  configurePinland,
  getPinlandStatus,
  type PinlandStatus,
  getBridgeStatus,
  installCodexAgyBridge,
  listBackups,
  openBackupsDir,
  uninstallCodexAgyBridge,
} from "../lib/api";
import { formatBytes, formatDateTimeZh } from "../lib/format";
import { THEME_LABELS, type ThemeMode } from "../lib/theme";
import type { DuetSettings } from "../types";

interface SettingsPageProps {
  settings: DuetSettings;
  onSave: (next: DuetSettings) => Promise<void>;
  themeMode: ThemeMode;
  onSelectTheme: (mode: ThemeMode) => void;
}

const PINLAND_LABELS: Record<PinlandStatus, string> = {
  disconnected: "未连接",
  waiting: "等待额度记录",
  connected: "已连接",
  identityPending: "等待当前账号的新记录",
  accessLost: "无法读取，请重新授权",
  stale: "超过 3 分钟未更新",
  invalid: "记录不完整，已保留上次额度",
};

const THEME_OPTIONS = [
  { mode: "system", Icon: Monitor },
  { mode: "light", Icon: Sun },
  { mode: "dark", Icon: Moon },
] as const;

export function SettingsPage({ settings, onSave, themeMode, onSelectTheme }: SettingsPageProps) {
  const [notificationsEnabled, setNotificationsEnabled] = useState(settings.notificationsEnabled);
  const [earlyReminder, setEarly] = useState(settings.earlyReminder);
  const [localOnly, setLocalOnly] = useState(settings.localOnlyAutoRefresh);
  const [agyAutoNetwork, setAgyAutoNetwork] = useState(settings.agyAutoNetwork);
  const [agySidecarFastQuota, setAgySidecarFastQuota] = useState(settings.agySidecarFastQuota);
  const [recoverySince, setRecovery] = useState(settings.recoverySince);
  const [thresholdsText, setThresholdsText] = useState(settings.alertThresholds.join(", "));
  const [saving, setSaving] = useState(false);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const { data: pinland = "disconnected", refetch: reloadPinland } = useQuery({
    queryKey: ["pinland-status"],
    queryFn: getPinlandStatus,
    refetchInterval: 3000,
  });
  const changePinland = useMutation({
    mutationFn: configurePinland,
    onSuccess: () => reloadPinland(),
  });
  const linked = pinland !== "disconnected";

  const { data: bridgeStatus } = useQuery({
    queryKey: ["bridge-status"],
    queryFn: getBridgeStatus,
  });

  useEffect(() => {
    setNotificationsEnabled(settings.notificationsEnabled);
    setRecovery(settings.recoverySince);
    setEarly(settings.earlyReminder);
    setAgySidecarFastQuota(settings.agySidecarFastQuota);
    setLocalOnly(settings.localOnlyAutoRefresh);
    setAgyAutoNetwork(settings.agyAutoNetwork);
    setThresholdsText(settings.alertThresholds.join(", "));
  }, [settings]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    setStatusMsg(null);
    setErrorMsg(null);

    try {
      const parsedThresholds = thresholdsText
        .split(/[,，\s]+/)
        .map((s) => Number(s.trim()))
        .filter((n) => Number.isFinite(n) && n >= 1 && n <= 99);

      await onSave({
        notificationsEnabled,
        recoverySince,
        earlyReminder,
        agySidecarFastQuota,
        agyAutoNetwork,
        localOnlyAutoRefresh: localOnly,
        alertThresholds: parsedThresholds.length > 0 ? parsedThresholds : [20, 5],
      });
      setStatusMsg("设置已保存到 ~/.duet/settings.json");
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="max-w-4xl space-y-6">
      <div>
        <h1 className="text-xl font-bold tracking-tight text-ink">设置</h1>
        <p className="mt-0.5 text-xs text-muted">配置外观主题、系统低额度预警、双端桥接与备份管理</p>
      </div>

      <section className="glass-card flex flex-wrap items-center justify-between gap-3 p-4 sm:px-6">
        <h2 id="appearance-theme" className="text-sm font-semibold text-ink">
          外观主题
        </h2>
        <div className="flex flex-wrap gap-1.5" role="group" aria-labelledby="appearance-theme">
          {THEME_OPTIONS.map(({ mode, Icon }) => (
            <button
              key={mode}
              type="button"
              aria-pressed={themeMode === mode}
              className="glass-pill inline-flex items-center gap-1.5 px-3 py-1.5 text-xs font-medium"
              onClick={() => onSelectTheme(mode)}
            >
              <Icon className="size-3.5" aria-hidden="true" />
              {THEME_LABELS[mode]}
            </button>
          ))}
        </div>
      </section>

      <form onSubmit={handleSubmit} className="glass-card space-y-5 p-6">
        <div>
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Bell className="h-4 w-4 text-muted" />
              <div>
                <div className="text-sm font-medium text-ink">启用系统低额度通知</div>
                <div className="text-xs text-muted">同一重置周期内每个阈值仅提醒一次，不重复打扰</div>
              </div>
            </div>
            <input
              aria-label="启用系统低额度通知"
              type="checkbox"
              checked={notificationsEnabled}
              onChange={(e) => setNotificationsEnabled(e.target.checked)}
              className="h-4 w-4 accent-info"
            />
          </div>

          <div className="mt-4">
            <label htmlFor="quota-thresholds" className="block text-sm font-medium text-ink">
              预警阈值（剩余百分比，逗号分隔）
            </label>
            <input
              type="text"
              id="quota-thresholds"
              value={thresholdsText}
              onChange={(e) => setThresholdsText(e.target.value)}
              placeholder="20, 5"
              className="glass-input mt-2 w-full rounded-lg px-3 py-1.5 text-sm focus:border-info"
            />
          </div>
          <div className="mt-4 border-t border-divider pt-4">
            <h3 className="text-sm font-medium">另一个账号的额度提醒</h3>
            <p className="mt-1 text-xs text-muted">
              跟随 Antigravity 切号，按未使用账号的快照推算。请保持 Duet 在菜单栏运行。
            </p>
            <div className="mt-2 flex flex-wrap gap-4 text-xs">
              {Array.from(new Set(["Gemini", "Claude & GPT", ...Object.keys(recoverySince)])).map((pool) => (
                <label key={pool} className="flex items-center gap-2">
                  <input
                    type="checkbox"
                    checked={!!recoverySince[pool]}
                    onChange={(e) => {
                      const next = { ...recoverySince };
                      if (e.target.checked) next[pool] = new Date().toISOString();
                      else delete next[pool];
                      setRecovery(next);
                    }}
                  />
                  {pool}
                </label>
              ))}
              <label className="flex items-center gap-2">
                <input type="checkbox" checked={earlyReminder} onChange={(e) => setEarly(e.target.checked)} />
                提前 10 分钟再提醒一次
              </label>
            </div>
          </div>

          <label className="mt-4 flex items-center justify-between gap-3 border-t border-divider pt-4">
            <span>
              <span className="block text-sm font-medium text-ink">额度仅在本机自动更新</span>
              <span className="mt-1 block text-xs leading-relaxed text-muted">
                {localOnly
                  ? "只自动读取 Codex 会话和反重力本机缓存。两端都暂停自动联网查额，点击刷新仍可联网核对。"
                  : "Codex 优先读取会话额度，定期联网同步个人资料。反重力的联网方式可单独设置。"}
              </span>
            </span>
            <input type="checkbox" aria-label="额度仅在本机自动更新" checked={localOnly}
              onChange={(event) => setLocalOnly(event.target.checked)} className="h-4 w-4 shrink-0 accent-info" />
          </label>

          <div className="mt-4 space-y-1 border-t border-divider pt-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-2">
                <h3 className="text-sm font-medium text-ink">反重力 · PINland 本地同步</h3>
                <span aria-live="polite" className={pinland === "connected"
                  ? "rounded bg-success/10 px-2 py-0.5 text-[11px] text-success"
                  : "rounded bg-tint-selected px-2 py-0.5 text-[11px] text-secondary"}>
                  {PINLAND_LABELS[pinland]}
                </span>
              </div>
              <div className="flex gap-2 text-xs">
                {(!linked || pinland === "accessLost") && (
                  <button type="button" className="glass-pill px-3 py-1.5 disabled:opacity-50"
                    disabled={changePinland.isPending} onClick={() => changePinland.mutate(true)}>
                    {linked ? "重新授权" : "连接 PINland"}
                  </button>
                )}
                {linked && (
                  <button type="button" className="glass-pill px-3 py-1.5 text-secondary disabled:opacity-50"
                    disabled={changePinland.isPending} onClick={() => changePinland.mutate(false)}>
                    断开连接
                  </button>
                )}
              </div>
            </div>
            <p className="text-xs leading-relaxed text-muted">
              {linked
                ? "只读取 PINland 已查到的当前账号额度，备用账号保留上次记录和倒计时。授权在本机保存，断开即移除。"
                : "选择 com.zeenzhao.pinland.plist 后立即生效。Duet 只读额度，连接期间暂停反重力自动联网查额。"}
            </p>
            {changePinland.error && <p role="alert" className="text-xs text-danger">{String(changePinland.error)}</p>}
          </div>

          <label className="mt-4 flex items-center justify-between gap-3 border-t border-divider pt-4">
            <span>
              <span className="block text-sm font-medium text-ink">反重力自动联网查额</span>
              <span className="mt-1 block text-xs leading-relaxed text-muted">
                {linked
                  ? "已由 PINland 同步。记录过期时保留原值，点击刷新仍可联网核对。"
                  : localOnly || !agyAutoNetwork
                  ? "保留上次读数和倒计时，点击刷新可联网核对。"
                  : "同时允许反重力在有新活动、切号或额度重置后联网核对，闲置 30 分钟后复查。"}
              </span>
            </span>
            <input type="checkbox" aria-label="反重力自动联网查额" disabled={localOnly || linked}
              checked={!localOnly && !linked && agyAutoNetwork} onChange={(event) => setAgyAutoNetwork(event.target.checked)}
              className="h-4 w-4 shrink-0 accent-info disabled:opacity-40" />
          </label>

          <div className="mt-4 flex items-center justify-between gap-3 border-t border-divider pt-4">
            <div>
              <div className="flex items-center gap-2 text-sm font-medium text-ink">
                <span>Antigravity Sidecar 快速额度通道</span>
                <span
                  className={
                    bridgeStatus?.agySidecarSocketReady
                      ? "rounded bg-success/10 px-2 py-0.5 text-[11px] font-medium text-success"
                      : "rounded bg-tint-selected px-2 py-0.5 text-[11px] text-secondary"
                  }
                >
                  {bridgeStatus?.agySidecarSocketReady ? "Sidecar 就绪" : "未检测到，将自动走 agy CLI"}
                </span>
              </div>
              <div className="mt-0.5 text-xs text-muted">
                仅用于联网核对。Sidecar 查询至少间隔 1 分钟，关闭或不可用时改用 agy CLI，至少间隔 5 分钟。失败后延长间隔。
              </div>
            </div>
            <input
              aria-label="Antigravity Sidecar 快速额度通道"
              type="checkbox"
              checked={agySidecarFastQuota}
              onChange={(e) => setAgySidecarFastQuota(e.target.checked)}
              className="h-4 w-4 shrink-0 accent-info"
            />
          </div>
        </div>

        {statusMsg && (
          <div className="flex items-center gap-2 rounded-lg bg-success/10 px-3 py-2 text-xs text-success">
            <CheckCircle2 className="h-4 w-4 shrink-0" />
            <span>{statusMsg}</span>
          </div>
        )}
        {errorMsg && <div className="rounded-lg bg-danger/10 px-3 py-2 text-xs text-danger">{errorMsg}</div>}

        <div className="flex justify-end">
          <button
            type="submit"
            disabled={saving}
            className="glass-primary inline-flex items-center gap-2 rounded-xl px-4 py-2 text-sm font-medium disabled:opacity-60"
          >
            <Save className="h-4 w-4" />
            {saving ? "保存中..." : "保存设置"}
          </button>
        </div>
      </form>

      <BridgeSettingsCard />

      <BackupSettingsCard />
    </div>
  );
}

function BridgeSettingsCard() {
  const qc = useQueryClient();
  const [bridgeMsg, setBridgeMsg] = useState<string | null>(null);
  const [bridgeErr, setBridgeErr] = useState<string | null>(null);

  const { data: status } = useQuery({
    queryKey: ["bridge-status"],
    queryFn: getBridgeStatus,
  });

  const installMut = useMutation({
    mutationFn: installCodexAgyBridge,
    onSuccess: (next) => {
      qc.setQueryData(["bridge-status"], next);
      setBridgeErr(null);
      setBridgeMsg("已备份 ~/.codex/config.toml 并配置 codex-agy-bridge MCP（重启 Codex 后生效）");
    },
    onError: (e) => setBridgeErr(String(e)),
  });

  const uninstallMut = useMutation({
    mutationFn: uninstallCodexAgyBridge,
    onSuccess: (next) => {
      qc.setQueryData(["bridge-status"], next);
      setBridgeErr(null);
      setBridgeMsg("已备份 ~/.codex/config.toml 并移除 codex-agy-bridge");
    },
    onError: (e) => setBridgeErr(String(e)),
  });

  return (
    <div className="glass-card space-y-4 p-6">
      <div>
        <h2 className="text-base font-semibold text-ink">原生界面双端通信桥接</h2>
        <p className="mt-0.5 text-xs text-muted">
          管理 Codex 与 Antigravity 原生客户端之间的独立双端桥接配置，协作进度可在协作空间只读查看
        </p>
      </div>

      <div className="space-y-2.5 text-xs">
        <div className="flex items-center justify-between rounded-xl border border-divider bg-tint px-3.5 py-2.5">
          <div>
            <div className="font-medium text-ink">Antigravity → Codex（codex-bridge Skill）</div>
            <div className="mt-0.5 text-muted">~/.gemini/config/skills/codex-bridge/SKILL.md</div>
          </div>
          <span
            className={
              status?.agyCodexBridgeSkillEnabled
                ? "rounded bg-success/10 px-2 py-0.5 font-medium text-success"
                : "rounded bg-tint-selected px-2 py-0.5 text-secondary"
            }
          >
            {status?.agyCodexBridgeSkillEnabled ? "已就绪" : "未检测到"}
          </span>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-divider bg-tint px-3.5 py-2.5">
          <div>
            <div className="font-medium text-ink">Codex → Antigravity（codex-agy-bridge MCP · MIT）</div>
            <div className="mt-0.5 text-muted">
              uvx: {status?.uvxPath ? "已安装" : "未找到"} ｜ agy: {status?.agyPath ? "已安装" : "未找到"} ｜
              tmux: {status?.tmuxInstalled ? "已安装" : "未安装（可选）"}
            </div>
          </div>

          {status?.codexAgyBridgeInstalled ? (
            <button
              type="button"
              disabled={uninstallMut.isPending}
              onClick={() => uninstallMut.mutate()}
              className="inline-flex items-center gap-1.5 rounded-xl border border-danger/20 bg-danger/10 px-3 py-1.5 font-medium text-danger hover:bg-danger/16"
            >
              <Unlink className="h-3.5 w-3.5" />
              卸载 MCP
            </button>
          ) : (
            <button
              type="button"
              disabled={installMut.isPending || !status?.uvxPath || !status?.agyPath}
              onClick={() => installMut.mutate()}
              className="glass-primary inline-flex items-center gap-1.5 rounded-xl px-3 py-1.5 font-medium disabled:opacity-50"
            >
              <Link2 className="h-3.5 w-3.5" />
              一键安装到 Codex
            </button>
          )}
        </div>
      </div>

      {bridgeMsg && (
        <div className="rounded-lg bg-success/10 px-3 py-2 text-xs text-success">{bridgeMsg}</div>
      )}
      {bridgeErr && <div className="rounded-lg bg-danger/10 px-3 py-2 text-xs text-danger">{bridgeErr}</div>}
    </div>
  );
}

const BACKUP_MAX_BYTES = 100 * 1024 * 1024;

function BackupSettingsCard() {
  const qc = useQueryClient();
  const [confirmClear, setConfirmClear] = useState(false);
  const [showDetails, setShowDetails] = useState(false);
  const [backupMsg, setBackupMsg] = useState<string | null>(null);
  const [backupErr, setBackupErr] = useState<string | null>(null);

  const { data: backups = [] } = useQuery({
    queryKey: ["backups"],
    queryFn: listBackups,
  });

  const totalBytes = backups.reduce((sum, item) => sum + item.sizeBytes, 0);
  const usagePercent = Math.min(100, (totalBytes / BACKUP_MAX_BYTES) * 100);

  const clearMut = useMutation({
    mutationFn: clearBackups,
    onSuccess: (report) => {
      qc.invalidateQueries({ queryKey: ["backups"] });
      setConfirmClear(false);
      setBackupErr(null);
      setBackupMsg(`已清空 ${report.removedCount} 份备份，释放 ${formatBytes(report.freedBytes)}`);
    },
    onError: (e) => {
      setConfirmClear(false);
      setBackupErr(String(e));
    },
  });

  const handleOpenDir = async () => {
    setBackupErr(null);
    try {
      await openBackupsDir();
    } catch (e) {
      setBackupErr(String(e));
    }
  };

  return (
    <div className="glass-card space-y-4 p-6">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <div className="flex items-center gap-2">
            <Archive className="h-4 w-4 text-muted" />
            <h2 className="text-base font-semibold text-ink">自动备份管理</h2>
            <span className="rounded bg-tint-selected px-2 py-0.5 text-[11px] font-medium text-secondary">
              保留 7 天 · 上限 100 MB
            </span>
          </div>
          <p className="mt-1 text-xs text-muted">
            整理、同步或删除技能 / MCP / 规则前的安全备份（~/.duet/backups），超过 7 天或超出 100 MB 会自动清理最旧备份。
          </p>
        </div>
      </div>

      <div className="space-y-3 rounded-xl border border-divider bg-tint px-3.5 py-3 text-xs">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-1">
            <div className="font-medium text-ink">
              当前共 {backups.length} 份备份 · {formatBytes(totalBytes)} / 100 MB
            </div>
            <div className="h-1.5 w-48 overflow-hidden rounded-full bg-tint-selected">
              <div
                className="h-full rounded-full bg-info-solid transition-all"
                style={{ width: `${backups.length === 0 ? 0 : Math.max(2, usagePercent)}%` }}
              />
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={handleOpenDir}
              className="glass-pill inline-flex items-center gap-1.5 px-3 py-1.5 font-medium"
            >
              <FolderOpen className="h-3.5 w-3.5" />
              打开目录
            </button>

            {confirmClear ? (
              <>
                <button
                  type="button"
                  disabled={clearMut.isPending}
                  onClick={() => clearMut.mutate()}
                  className="inline-flex items-center gap-1.5 rounded-xl border border-danger/30 bg-danger/15 px-3 py-1.5 font-medium text-danger hover:bg-danger/25 disabled:opacity-50"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  {clearMut.isPending ? "清空中..." : "确认清空"}
                </button>
                <button
                  type="button"
                  disabled={clearMut.isPending}
                  onClick={() => setConfirmClear(false)}
                  className="glass-pill px-2.5 py-1.5 font-medium"
                >
                  取消
                </button>
              </>
            ) : (
              <button
                type="button"
                disabled={backups.length === 0 || clearMut.isPending}
                onClick={() => setConfirmClear(true)}
                className="inline-flex items-center gap-1.5 rounded-xl border border-danger/20 bg-danger/10 px-3 py-1.5 font-medium text-danger hover:bg-danger/16 disabled:opacity-45"
              >
                <Trash2 className="h-3.5 w-3.5" />
                清空备份
              </button>
            )}
          </div>
        </div>

        {backups.length > 0 && (
          <div className="border-t border-divider pt-2.5">
            <button
              type="button"
              onClick={() => setShowDetails((v) => !v)}
              className="inline-flex items-center gap-1 text-[11px] font-medium text-secondary hover:text-ink"
            >
              {showDetails ? <ChevronUp className="h-3.5 w-3.5" /> : <ChevronDown className="h-3.5 w-3.5" />}
              {showDetails ? "收起明细" : `查看明细 (${backups.length})`}
            </button>

            {showDetails && (
              <div className="glass-scroll mt-2 max-h-48 space-y-1.5 overflow-y-auto pr-1">
                {backups.map((item) => (
                  <div
                    key={item.path}
                    className="flex items-center justify-between gap-3 rounded-lg bg-surface/50 px-2.5 py-1.5 text-[11px]"
                  >
                    <span className="truncate font-mono text-ink" title={item.path}>
                      {item.name}
                    </span>
                    <span className="shrink-0 whitespace-nowrap text-muted">
                      {formatDateTimeZh(item.createdAt)} · {formatBytes(item.sizeBytes)}
                    </span>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}
      </div>

      {backupMsg && (
        <div className="flex items-center gap-2 rounded-lg bg-success/10 px-3 py-2 text-xs text-success">
          <CheckCircle2 className="h-4 w-4 shrink-0" />
          <span>{backupMsg}</span>
        </div>
      )}
      {backupErr && <div className="rounded-lg bg-danger/10 px-3 py-2 text-xs text-danger">{backupErr}</div>}
    </div>
  );
}
