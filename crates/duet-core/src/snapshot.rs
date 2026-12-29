use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::agy_identity::{agy_identity_dir, identity_file_stamps, AgyLocalIdentity};
use crate::agy_quota::fetch_agy_quota_with_options;
use crate::agy_usage::{agy_brain_roots, latest_agy_transcript_mtime, load_agy_usage};
use crate::codex_quota::{latest_local_quota, merge_codex_accounts, read_codex_local_account};
use crate::codex_usage::load_codex_usage;
use crate::db::{DuetDb, IdentityReconcileResult, DEFAULT_PRIMARY_ACCOUNT_ID};
use crate::models::{CodexAccountInfo, DashboardSnapshot, ToolKind, UsageRecord};
use crate::paths::{codex_root_dir, duet_db_path};
use crate::quota_sync::check_quota;
use crate::usage_agg::reprice_snapshot;

pub const AGY_SWITCH_SETTLE: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone, Default)]
pub struct SnapshotOptions {
    pub skip_agy_quota: bool,
}

pub(crate) fn codex_account_changed(
    local: Option<&CodexAccountInfo>,
    cached: Option<&CodexAccountInfo>,
) -> bool {
    let (Some(a), Some(b)) = (local, cached) else {
        return false;
    };
    let different = |a: &Option<String>, b: &Option<String>| matches!((a,b), (Some(x), Some(y)) if !x.eq_ignore_ascii_case(y));
    different(&a.plan_type, &b.plan_type) || different(&a.email, &b.email)
}

/// Rehydrate quota cards without scanning usage histories or making any requests.
fn quota_view(
    snapshot: &mut DashboardSnapshot,
    read_session: bool,
    reconcile: bool,
) -> anyhow::Result<bool> {
    let mut db = DuetDb::open(&duet_db_path())?;
    let switched = reconcile && {
        snapshot
            .warnings
            .retain(|w| !w.starts_with("反重力登录身份"));
        match reconcile_local_agy_identity(&mut db) {
            Ok(result) => result.switched,
            Err(_) => {
                snapshot
                    .warnings
                    .push("反重力登录身份待确认，已保留上次数据".into());
                false
            }
        }
    };
    let root = codex_root_dir();
    let (local, scope) = crate::codex_quota::read_codex_identity(&root)
        .map(|(account, scope)| (Some(account), scope))
        .unwrap_or_default();
    snapshot.combined_usage.codex_profile = scope
        .and_then(|key| db.load_codex_profile(&key).ok())
        .map(std::sync::Arc::new);
    let cached = db.load_codex_account()?;
    let changed = codex_account_changed(local.as_ref(), cached.as_ref());
    let mut account = if changed {
        local.clone()
    } else {
        merge_codex_accounts(local.clone(), cached)
    };
    let mut quotas = if changed {
        Vec::new()
    } else {
        db.load_quota_cache(ToolKind::Codex)?
    };
    if read_session {
        let since = quotas.iter().map(|q| q.fetched_at).max();
        if let Some(usage) = latest_local_quota(&root, since, Utc::now(), local.as_ref()) {
            let at = usage.windows[0].fetched_at;
            if local == read_codex_local_account(&root) && db.save_codex_if_newer(&usage, at)? {
                account = merge_codex_accounts(usage.account, account);
                quotas = usage.windows;
            } else {
                quotas = db.load_quota_cache(ToolKind::Codex)?;
            }
        }
    }

    // A local session can refresh the balance while the online check remains
    // paused. Restore that distinction after a restart as well.
    for tool in [ToolKind::Codex, ToolKind::Antigravity] {
        if let Ok(gate) = db.load_quota_gate(tool) {
            let prefix = format!("{} 额度联网", tool.display_name());
            snapshot.warnings.retain(|w| !w.starts_with(&prefix));
            snapshot.warnings.extend(gate.warning(tool, Utc::now()));
        }
    }
    snapshot
        .warnings
        .retain(|w| !w.starts_with("Codex 个人资料"));
    if let Some(cache) = snapshot.combined_usage.codex_profile.as_deref() {
        if cache.last_read_failed
            && !snapshot
                .warnings
                .iter()
                .any(|w| w.starts_with("Codex 额度联网"))
        {
            let source = if cache.profile.is_some() {
                "沿用上次记录"
            } else {
                "暂用本机记录"
            };
            snapshot
                .warnings
                .push(format!("Codex 个人资料更新失败，{source}"));
        }
    }
    let accounts = db.list_agy_accounts()?;
    let active = accounts.iter().find(|a| a.is_active);
    if let Some(a) = active {
        quotas.extend_from_slice(&a.quotas);
    }
    snapshot.active_agy_account_id = active
        .map(|a| a.id.clone())
        .unwrap_or_else(|| DEFAULT_PRIMARY_ACCOUNT_ID.to_string());
    snapshot.agy_accounts = accounts;
    snapshot.codex_account = account;
    snapshot.quota_updated_at = quotas.iter().map(|q| q.fetched_at).max();
    snapshot.quotas = quotas;
    Ok(switched)
}

#[derive(Clone, Copy, Default)]
pub struct LocalChanges {
    pub codex: bool,
    pub agy: bool,
    pub identity: bool,
}

impl LocalChanges {
    pub const ALL: Self = Self {
        codex: true,
        agy: true,
        identity: true,
    };
}

/// Keep the other provider's history, and preserve the previous good readings on I/O errors.
pub async fn local_snapshot(
    mut snapshot: DashboardSnapshot,
    changes: LocalChanges,
) -> (DashboardSnapshot, bool) {
    let previous_profile = snapshot.combined_usage.codex_profile.clone();
    let previous = snapshot.clone();
    let (mut snapshot, switched) = tokio::task::spawn_blocking(move || {
        snapshot
            .warnings
            .retain(|w| !w.starts_with("读取本机额度失败"));
        let switched = match quota_view(&mut snapshot, changes.codex, changes.identity) {
            Ok(switched) => switched,
            Err(err) => {
                snapshot.warnings.push(format!("读取本机额度失败: {err}"));
                false
            }
        };
        (snapshot, switched)
    })
    .await
    .unwrap_or_else(|_| {
        let mut snapshot = previous;
        snapshot
            .warnings
            .push("读取本机额度失败，已保留上次数据".into());
        (snapshot, false)
    });

    let now = Utc::now();
    let mut usage_changed = snapshot.combined_usage.codex_profile != previous_profile
        || now.with_timezone(&chrono::Local).date_naive()
            != snapshot
                .refreshed_at
                .with_timezone(&chrono::Local)
                .date_naive();
    if changes.codex || changes.agy {
        let mut history = (*snapshot.combined_usage.history).clone();
        let mut replace = |tool: ToolKind, result: anyhow::Result<Vec<UsageRecord>>| {
            let prefix = format!("{} 用量读取失败", tool.display_name());
            snapshot.warnings.retain(|w| !w.starts_with(&prefix));
            match result {
                Ok(rows) => {
                    history.retain(|r| r.tool != tool);
                    history.extend(rows);
                }
                Err(err) => snapshot.warnings.push(format!("{prefix}: {err}")),
            }
        };
        if changes.codex {
            replace(
                ToolKind::Codex,
                load_codex_usage(now).await.map(|(records, _)| records),
            );
        }
        if changes.agy {
            let result = tokio::task::spawn_blocking(move || load_agy_usage(now)).await;
            replace(
                ToolKind::Antigravity,
                result
                    .map_err(anyhow::Error::from)
                    .and_then(|v| v.map(|(records, _)| records)),
            );
        }
        history.sort_by_key(|r| r.tool == ToolKind::Antigravity);
        if *snapshot.combined_usage.history != history {
            snapshot.combined_usage.history = std::sync::Arc::new(history);
            usage_changed = true;
        }
    }
    if usage_changed {
        reprice_snapshot(&mut snapshot);
        snapshot.refreshed_at = now;
    }
    (snapshot, switched)
}

pub async fn load_cached_snapshot() -> DashboardSnapshot {
    load_cached_snapshot_with_identity().await.0
}

pub async fn load_cached_snapshot_with_identity() -> (DashboardSnapshot, bool) {
    let snapshot = DashboardSnapshot {
        quotas: Vec::new(),
        agy_accounts: Vec::new(),
        active_agy_account_id: DEFAULT_PRIMARY_ACCOUNT_ID.into(),
        codex_account: None,
        codex_usage: Default::default(),
        agy_usage: Default::default(),
        combined_usage: Default::default(),
        warnings: Vec::new(),
        refreshed_at: DateTime::<Utc>::UNIX_EPOCH,
        quota_updated_at: None,
    };
    local_snapshot(snapshot, LocalChanges::ALL).await
}

/// CLI refreshes use the same persistent limits as the two desktop entry points.
pub async fn collect_live_snapshot(options: SnapshotOptions) -> DashboardSnapshot {
    let sidecar = crate::settings::load_settings().agy_sidecar_fast_quota;
    let (codex, agy) = tokio::join!(check_quota(ToolKind::Codex, false), async {
        if options.skip_agy_quota {
            None
        } else {
            Some(check_quota(ToolKind::Antigravity, sidecar).await)
        }
    });
    let mut snapshot = load_cached_snapshot().await;
    for warning in [codex.warning, agy.and_then(|r| r.warning)]
        .into_iter()
        .flatten()
    {
        if !snapshot.warnings.contains(&warning) {
            snapshot.warnings.push(warning);
        }
    }
    if options.skip_agy_quota {
        snapshot.quotas.retain(|q| q.tool != ToolKind::Antigravity);
        snapshot.quota_updated_at = snapshot.quotas.iter().map(|q| q.fetched_at).max();
    }
    snapshot
}

pub fn reconcile_local_agy_identity(db: &mut DuetDb) -> anyhow::Result<IdentityReconcileResult> {
    let dir = agy_identity_dir();
    let stamps = identity_file_stamps(&dir);
    let identity = AgyLocalIdentity::read(&dir);
    let log_at = identity
        .is_valid()
        .then(|| latest_agy_transcript_mtime(&agy_brain_roots()))
        .flatten();
    anyhow::ensure!(stamps == identity_file_stamps(&dir), "本地登录身份正在更新");
    db.reconcile_agy_identity(&identity, log_at)
}

pub(crate) async fn refresh_agy_quotas(use_sidecar: bool) -> anyhow::Result<()> {
    let dir = agy_identity_dir();
    let stamps = identity_file_stamps(&dir);
    // Manual and idle refreshes can also land just after a login change.
    if let Some(wait) = stamps
        .iter()
        .flatten()
        .filter_map(|(mtime, _)| AGY_SWITCH_SETTLE.checked_sub(mtime.elapsed().ok()?))
        .max()
    {
        tokio::time::sleep(wait).await;
    }
    let identity = AgyLocalIdentity::read(&dir);
    let active_account_id = {
        let mut db = DuetDb::open(&duet_db_path())?;
        let log_at = latest_agy_transcript_mtime(&agy_brain_roots());
        anyhow::ensure!(stamps == identity_file_stamps(&dir), "本地登录身份正在更新");
        let result = db.reconcile_agy_identity(&identity, log_at)?;
        anyhow::ensure!(
            result.can_fetch_quota,
            "本地登录身份尚未确认，已保留额度快照"
        );
        result.active_account_id
    };

    let started_at = Utc::now();
    let windows = fetch_agy_quota_with_options(use_sidecar, identity.email.as_deref()).await?;
    let mut db = DuetDb::open(&duet_db_path())?;
    anyhow::ensure!(
        identity == AgyLocalIdentity::read(&dir) && stamps == identity_file_stamps(&dir),
        "查询期间本地登录身份已变化，已保留额度快照"
    );
    anyhow::ensure!(
        db.save_agy_quotas_if_current(&active_account_id, &identity, &windows, started_at)?,
        "查询期间账号档位或额度缓存已变化，已保留最新快照"
    );
    Ok(())
}
