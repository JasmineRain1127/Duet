use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use duet_core::db::DuetDb;
use duet_core::paths::duet_db_path;
use duet_core::settings::load_settings;
use duet_core::snapshot::{LocalChanges, local_snapshot};
use duet_core::{DashboardSnapshot, DuetSettings, QuotaWindow, ToolKind};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::{Mutex, Notify};

use crate::tray::update_tray;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RulesDraft {
    pub selected_agy_file: Option<String>,
    pub codex_content: Option<String>,
    #[serde(default)]
    pub agy_contents: HashMap<String, String>,
}

impl RulesDraft {
    pub fn is_empty(&self) -> bool {
        self.codex_content.is_none() && self.agy_contents.is_empty()
    }

    pub fn normalized(mut self) -> Self {
        if self.is_empty() {
            self.selected_agy_file = None;
        }
        self
    }

    pub fn clear_saved(&mut self, tool: ToolKind, filename: Option<&str>) {
        match tool {
            ToolKind::Codex => {
                self.codex_content = None;
            }
            ToolKind::Antigravity => {
                let key = filename.unwrap_or("GEMINI.md");
                self.agy_contents.remove(key);
            }
        }
        if self.is_empty() {
            self.selected_agy_file = None;
        }
    }
}

pub struct AppState {
    pub snapshot: RwLock<DashboardSnapshot>,
    pub settings: RwLock<DuetSettings>,
    pub refresh_lock: Arc<Mutex<()>>,
    pub remote: crate::sync::RemoteChecks,
    pub pinland: crate::pinland::Pinland,
    pub watcher_notify: Arc<Notify>,
    /// In-memory only: keeps unsaved rule editor drafts across main window destroy/reopen
    /// without writing back to user rule files or persisting plaintext to disk.
    pub rules_draft: StdMutex<RulesDraft>,
}

impl AppState {
    pub fn new(initial_snapshot: DashboardSnapshot) -> Self {
        Self {
            snapshot: RwLock::new(initial_snapshot),
            settings: RwLock::new(load_settings()),
            refresh_lock: Arc::new(Mutex::new(())),
            remote: Default::default(),
            pinland: Default::default(),
            watcher_notify: Arc::new(Notify::new()),
            rules_draft: StdMutex::new(RulesDraft::default()),
        }
    }
}

/// Only serialize cache publication, never hold this lock over a provider call.
pub(crate) async fn publish(
    app: &AppHandle,
    changes: LocalChanges,
    check: Option<(ToolKind, Option<String>)>,
) -> Result<DashboardSnapshot, String> {
    let state = app.state::<AppState>();
    let _guard = state.refresh_lock.lock().await;
    let previous = state.snapshot.read().map_err(|e| e.to_string())?.clone();
    let (mut next, _) = local_snapshot(previous.clone(), changes).await;
    if let Some((tool, warning)) = check {
        let prefix = format!("{} 额度", tool.display_name());
        next.warnings.retain(|w| !w.starts_with(&prefix));
        next.warnings.extend(warning);
    }
    if next == previous {
        return Ok(next);
    }
    // The native icon and alerts do not depend on the timestamp of identical readings.
    let quota_changed = previous.quotas.len() != next.quotas.len()
        || previous.quotas.iter().zip(&next.quotas).any(|(a, b)| {
            a.tool != b.tool
                || a.group != b.group
                || a.window != b.window
                || a.remaining_percent != b.remaining_percent
                || a.resets_at != b.resets_at
        })
        || previous.agy_accounts != next.agy_accounts
        || previous.codex_account != next.codex_account;
    *state.snapshot.write().map_err(|e| e.to_string())? = next.clone();
    let _ = app.emit("duet://snapshot-updated", &next);
    if quota_changed {
        update_tray(app, &next);
        let settings = state.settings.read().map(|s| s.clone()).unwrap_or_default();
        if settings.notifications_enabled {
            check_and_send_notifications(
                app,
                &next.quotas,
                &next.active_agy_account_id,
                &settings.alert_thresholds,
            );
        }
    }
    state.watcher_notify.notify_one();
    Ok(next)
}

pub async fn reload_cached_and_notify(app: &AppHandle) -> Result<DashboardSnapshot, String> {
    publish(
        app,
        LocalChanges {
            identity: true,
            ..Default::default()
        },
        None,
    )
    .await
}

pub async fn refresh_and_notify(app: &AppHandle) -> Result<DashboardSnapshot, String> {
    crate::sync::manual_refresh(app).await
}

pub(crate) fn next_forecast_wait(
    snapshot: &DashboardSnapshot,
    settings: &DuetSettings,
    now: DateTime<Utc>,
) -> Option<Duration> {
    let early_enabled = settings.early_reminder && !settings.recovery_since.is_empty();
    let mut earliest: Option<DateTime<Utc>> = None;
    for a in &snapshot.agy_accounts {
        for f in &a.forecasts {
            for at in [f.at, f.later_at].into_iter().flatten() {
                if at > now {
                    earliest = Some(earliest.map_or(at, |cur| cur.min(at)));
                }
                if early_enabled {
                    let early = at - chrono::Duration::minutes(10);
                    if early > now {
                        earliest = Some(earliest.map_or(early, |cur| cur.min(early)));
                    }
                }
            }
        }
    }
    earliest.and_then(|target| {
        (target - now)
            .to_std()
            .ok()
            .map(|d| d + Duration::from_millis(250))
    })
}

pub(crate) fn check_recovery(
    app: &AppHandle,
    state: &AppState,
    active: &str,
    now: DateTime<Utc>,
    checked: &mut std::collections::HashSet<String>,
) {
    let Ok(settings) = state.settings.read().map(|s| s.clone()) else {
        return;
    };
    if settings.recovery_since.is_empty() {
        return;
    }
    let Ok(accounts) = state.snapshot.read().map(|s| s.agy_accounts.clone()) else {
        return;
    };
    if !accounts.iter().any(|a| a.is_active && a.id == active) {
        return;
    }
    for a in &accounts {
        for f in &a.forecasts {
            for (idx, at) in [f.at, f.later_at].into_iter().flatten().enumerate() {
                let Some(level) = duet_core::recovery::due_level(a, f, at, &settings, now) else {
                    continue;
                };
                let key = format!("recovery:{}:{}:{idx}", a.id, f.pool);
                let stamp = at.to_rfc3339();
                let event = format!("{key}:{stamp}:{level}");
                if checked.contains(&event) {
                    continue;
                }
                let Ok(db) = DuetDb::open(&duet_db_path()) else {
                    continue;
                };
                let Ok(new) = db.mark_alert_if_new(&key, &stamp, level) else {
                    continue;
                };
                checked.insert(event);
                if !new {
                    continue;
                }
                let status = if level == "early" {
                    "将在 10 分钟内到达预计时间"
                } else {
                    "已到预计时间，请切回后确认余额"
                };
                let title = format!(
                    "{} · {} 额度{}",
                    a.label,
                    f.pool,
                    if f.blocked {
                        "恢复提醒"
                    } else {
                        "重置提醒"
                    }
                );
                let body = format!(
                    "{}，{status}。",
                    at.with_timezone(&chrono::Local).format("%m-%d %H:%M")
                );
                if let Err(err) = app.notification().builder().title(title).body(body).show() {
                    tracing::warn!("恢复提醒发送失败 {err}");
                }
            }
        }
    }
}

fn collect_pending_threshold_alerts(
    db: &DuetDb,
    quotas: &[QuotaWindow],
    active_agy_account_id: &str,
    thresholds: &[f64],
    now: DateTime<Utc>,
) -> Vec<(String, String)> {
    if thresholds.is_empty() {
        return Vec::new();
    }

    let mut sorted = thresholds.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    let mut pending = Vec::new();
    for q in quotas {
        if q.resets_at.is_some_and(|dt| dt <= now) {
            continue;
        }
        // Pick the lowest (most urgent) threshold currently crossed.
        let Some(&hit_threshold) = sorted.iter().find(|&&t| q.remaining_percent <= t) else {
            continue;
        };
        let resets_key = q
            .resets_at
            .map(|dt| dt.to_rfc3339())
            .unwrap_or_else(|| "unknown".to_string());
        let level_key = format!("{hit_threshold:.0}");
        let alert_window_key = match q.tool {
            ToolKind::Codex => q.window_key(),
            ToolKind::Antigravity => {
                format!(
                    "antigravity:{active_agy_account_id}:{}:{}",
                    q.group, q.window
                )
            }
        };
        let Ok(should_notify) = db.mark_alert_if_new(&alert_window_key, &resets_key, &level_key)
        else {
            continue;
        };
        // Mark higher crossed thresholds too so slight quota bounces never fire less-urgent alerts.
        for &higher in sorted
            .iter()
            .filter(|&&t| t > hit_threshold && q.remaining_percent <= t)
        {
            let _ = db.mark_alert_if_new(&alert_window_key, &resets_key, &format!("{higher:.0}"));
        }
        if !should_notify {
            continue;
        }

        let tool_label = match q.tool {
            ToolKind::Codex => "Codex".to_string(),
            ToolKind::Antigravity => format!("Antigravity · {}", q.group),
        };
        let win_label = if q.window == "weekly" {
            "周"
        } else {
            &q.window
        };
        let title = format!("Duet 额度预警：{tool_label}");
        let body = format!(
            "{win_label}额度仅剩 {:.1}%（已低于 {:.0}% 阈值），可考虑切换至另一工具或账号继续工作。",
            q.remaining_percent, hit_threshold
        );
        pending.push((title, body));
    }
    pending
}

fn check_and_send_notifications(
    app: &AppHandle,
    quotas: &[QuotaWindow],
    active_agy_account_id: &str,
    thresholds: &[f64],
) {
    if thresholds.is_empty() {
        return;
    }
    let Ok(db) = DuetDb::open(&duet_db_path()) else {
        return;
    };

    for (title, body) in
        collect_pending_threshold_alerts(&db, quotas, active_agy_account_id, thresholds, Utc::now())
    {
        let _ = app.notification().builder().title(title).body(body).show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threshold_alerts_skip_expired_windows_and_suppress_higher_thresholds() {
        let dir = tempfile::tempdir().unwrap();
        let db = DuetDb::open(&dir.path().join("duet.db")).unwrap();
        let now = Utc::now();

        let stale = QuotaWindow {
            tool: ToolKind::Codex,
            group: "Codex".into(),
            window: "5h".into(),
            remaining_percent: 4.0,
            used_percent: 96.0,
            resets_at: Some(now - chrono::Duration::seconds(30)),
            source: "test".into(),
            fetched_at: now,
        };
        assert!(
            collect_pending_threshold_alerts(&db, &[stale], "primary", &[20.0, 5.0], now)
                .is_empty()
        );

        let reset = now + chrono::Duration::hours(24);
        let low = QuotaWindow {
            tool: ToolKind::Codex,
            group: "Codex".into(),
            window: "weekly".into(),
            remaining_percent: 4.0,
            used_percent: 96.0,
            resets_at: Some(reset),
            source: "test".into(),
            fetched_at: now,
        };
        let first = collect_pending_threshold_alerts(&db, &[low], "primary", &[20.0, 5.0], now);
        assert_eq!(first.len(), 1);
        assert!(first[0].1.contains("低于 5%"));

        // Jittered reset timestamp + slight bounce to 8% must NOT emit the 20% alert after 5% fired.
        let bounced = QuotaWindow {
            tool: ToolKind::Codex,
            group: "Codex".into(),
            window: "weekly".into(),
            remaining_percent: 8.0,
            used_percent: 92.0,
            resets_at: Some(reset + chrono::Duration::seconds(2)),
            source: "test".into(),
            fetched_at: now,
        };
        assert!(
            collect_pending_threshold_alerts(&db, &[bounced], "primary", &[20.0, 5.0], now)
                .is_empty()
        );
    }

    #[test]
    fn next_watcher_wait_sleeps_indefinitely_when_idle_and_wakes_for_forecasts() {
        let now_utc = Utc::now();
        let empty_snap = DashboardSnapshot {
            quotas: vec![],
            agy_accounts: vec![],
            active_agy_account_id: "primary".into(),
            codex_account: None,
            codex_usage: Default::default(),
            agy_usage: Default::default(),
            combined_usage: Default::default(),
            warnings: vec![],
            refreshed_at: now_utc,
            quota_updated_at: None,
        };
        let mut settings = DuetSettings::default();
        assert_eq!(next_forecast_wait(&empty_snap, &settings, now_utc), None);

        let mut snap = empty_snap;
        snap.agy_accounts.push(duet_core::AgyAccountSnapshot {
            id: "standby".into(),
            label: "备用".into(),
            is_active: false,
            quotas: vec![],
            forecasts: vec![duet_core::recovery::Forecast {
                pool: "Gemini".into(),
                at: Some(now_utc + chrono::Duration::minutes(20)),
                later_at: None,
                blocked: true,
            }],
            bound_email: None,
            updated_at: None,
            has_unrecorded_activity: false,
        });
        settings
            .recovery_since
            .insert("Gemini".into(), now_utc - chrono::Duration::minutes(1));
        settings.early_reminder = true;
        let wait = next_forecast_wait(&snap, &settings, now_utc)
            .expect("should wake at early reminder (10 min before forecast)");
        assert!(wait >= Duration::from_secs(599) && wait <= Duration::from_secs(602));
    }

    #[test]
    fn rules_draft_normalizes_empty_and_clears_only_saved_side() {
        let empty = RulesDraft {
            selected_agy_file: Some("custom.md".into()),
            codex_content: None,
            agy_contents: HashMap::new(),
        }
        .normalized();
        assert!(empty.is_empty());
        assert_eq!(empty.selected_agy_file, None);

        let mut draft = RulesDraft {
            selected_agy_file: Some("custom.md".into()),
            codex_content: Some("codex unsaved".into()),
            agy_contents: HashMap::from([
                ("custom.md".into(), "agy unsaved".into()),
                ("GEMINI.md".into(), "gemini unsaved".into()),
            ]),
        }
        .normalized();
        assert!(!draft.is_empty());

        draft.clear_saved(ToolKind::Codex, None);
        assert_eq!(draft.codex_content, None);
        assert_eq!(draft.agy_contents.len(), 2);
        assert_eq!(draft.selected_agy_file.as_deref(), Some("custom.md"));

        draft.clear_saved(ToolKind::Antigravity, Some("custom.md"));
        assert!(!draft.agy_contents.contains_key("custom.md"));
        assert!(draft.agy_contents.contains_key("GEMINI.md"));

        draft.clear_saved(ToolKind::Antigravity, None);
        assert!(draft.is_empty());
        assert_eq!(draft.selected_agy_file, None);
    }
}
