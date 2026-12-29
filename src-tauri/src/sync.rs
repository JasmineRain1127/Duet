//! Desktop scheduling. File changes drive local reads. Only independent,
//! rate-limited provider deadlines can trigger an automatic network request.
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Utc};
use duet_core::agy_identity::{AgyLocalIdentity, agy_identity_dir, identity_file_stamps};
use duet_core::agy_usage::{agy_brain_roots, transcript_paths};
use duet_core::codex_usage::collect_rollout_files;
use duet_core::paths::{agy_bridge_sock_path, codex_root_dir};
use duet_core::quota_sync::{CLI_CHECK_SECS, MIN_CHECK_SECS, check_quota};
use duet_core::settings::IDLE_REFRESH_INTERVAL_SECS;
use duet_core::snapshot::{AGY_SWITCH_SETTLE, LocalChanges};
use duet_core::{DashboardSnapshot, DuetSettings, QuotaWindow, ToolKind};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Mutex, Notify, OwnedMutexGuard, watch};

use crate::state::{AppState, check_recovery, next_forecast_wait, publish};

const TOOLS: [ToolKind; 2] = [ToolKind::Codex, ToolKind::Antigravity];
const RESCAN: Duration = Duration::from_secs(60);
const CHANGE_INTERVAL: Duration = Duration::from_secs(2);
const FALLBACK_POLL: Duration = Duration::from_secs(5);
const LOCAL_SETTLE: i64 = 3;

fn allow_auto_network(settings: &DuetSettings, tool: ToolKind, pinland: bool) -> bool {
    !settings.local_only_auto_refresh
        && (tool == ToolKind::Codex || (!pinland && settings.agy_auto_network))
}

#[derive(Default)]
struct Channel {
    lock: Arc<Mutex<()>>,
    next: StdMutex<Option<DateTime<Utc>>>,
}

#[derive(Clone, Copy)]
enum Power {
    Awake,
    Asleep,
    Waking(Instant),
}

impl Power {
    // Don't give a maintenance wake a new query deadline. After a full wake,
    // allow the network to settle, then re-evaluate the existing deadlines.
    fn pause(self, now: Instant) -> Option<Duration> {
        match self {
            Self::Awake => None,
            Self::Asleep => Some(Duration::MAX),
            Self::Waking(ready) => ready.checked_duration_since(now).filter(|d| !d.is_zero()),
        }
    }
}

pub struct RemoteChecks {
    providers: [Channel; 2],
    power: watch::Sender<Power>,
}

impl Default for RemoteChecks {
    fn default() -> Self {
        Self {
            providers: Default::default(),
            power: watch::Sender::new(Power::Awake),
        }
    }
}

impl RemoteChecks {
    pub fn busy(&self) -> bool {
        self.providers.iter().any(|p| p.lock.try_lock().is_err())
    }

    #[cfg(any(target_os = "macos", test))]
    fn set_sleeping(&self, sleeping: bool, now: Instant) {
        self.power.send_if_modified(|power| {
            if sleeping == matches!(power, Power::Asleep) {
                return false;
            }
            *power = if sleeping {
                Power::Asleep
            } else {
                Power::Waking(now + Duration::from_secs(10))
            };
            true
        });
    }

    // Dropping the Codex future also stops its kill_on_drop app-server process.
    // Keep any existing reservation but don't turn sleep into another failure.
    async fn while_awake<F: std::future::Future>(&self, request: F) -> Option<F::Output> {
        let mut power = self.power.subscribe();
        if power.borrow_and_update().pause(Instant::now()).is_some() {
            return None;
        }
        tokio::select! {
            biased;
            _ = power.changed() => None,
            result = request => Some(result),
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn system_sleep_changed(app: &AppHandle, sleeping: bool) {
    let state = app.state::<AppState>();
    state.remote.set_sleeping(sleeping, Instant::now());
    state.watcher_notify.notify_one();
}

async fn check(
    app: &AppHandle,
    index: usize,
    guard: OwnedMutexGuard<()>,
    manual: bool,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let settings = state.settings.read().map_err(|e| e.to_string())?.clone();
    let tool = TOOLS[index];
    if !manual && !allow_auto_network(&settings, tool, state.pinland.configured()) {
        return Ok(());
    }
    let channel = &state.remote.providers[index];
    let _ = app.emit("duet://refresh-state", true);
    let request = check_quota(tool, settings.agy_sidecar_fast_quota);
    let result = if !manual && tool == ToolKind::Codex {
        state.remote.while_awake(request).await
    } else {
        Some(request.await)
    };
    let update = if let Some(result) = result {
        *channel.next.lock().unwrap() = Some(result.next_allowed);
        if result.attempted || result.warning.is_some() {
            publish(app, LocalChanges::default(), Some((tool, result.warning)))
                .await
                .map(|_| ())
        } else {
            Ok(())
        }
    } else {
        Ok(())
    };
    drop(guard);
    let _ = app.emit("duet://refresh-state", state.remote.busy());
    state.watcher_notify.notify_one();
    update
}

pub async fn manual_refresh(app: &AppHandle) -> Result<DashboardSnapshot, String> {
    let state = app.state::<AppState>();
    publish(app, LocalChanges::ALL, None).await?;
    let run = |index: usize| {
        let channel = &state.remote.providers[index];
        async move {
            // Join an in-flight check without queuing another one behind it.
            let Ok(guard) = channel.lock.clone().try_lock_owned() else {
                drop(channel.lock.lock().await);
                return Ok(());
            };
            if channel
                .next
                .lock()
                .unwrap()
                .is_some_and(|at| at > Utc::now())
            {
                return Ok(());
            }
            check(app, index, guard, true).await
        }
    };
    let (codex, agy) = tokio::join!(run(0), run(1));
    codex?;
    agy?;
    state
        .snapshot
        .read()
        .map(|s| s.clone())
        .map_err(|e| e.to_string())
}

#[derive(Default)]
struct Activity {
    first: Option<DateTime<Utc>>,
    latest: Option<DateTime<Utc>>,
}

impl Activity {
    fn mark(&mut self, at: DateTime<Utc>) {
        // Sustained output must not postpone a refresh forever.
        self.first.get_or_insert(at);
        self.latest = Some(at);
    }

    fn deadline(
        &mut self,
        windows: &[QuotaWindow],
        tool: ToolKind,
        now: DateTime<Utc>,
        allowed: Option<DateTime<Utc>>,
        sidecar: bool,
    ) -> DateTime<Utc> {
        let rows = windows.iter().filter(|q| q.tool == tool);
        let last = rows.clone().map(|q| q.fetched_at).max();
        let idle = chrono::Duration::seconds(IDLE_REFRESH_INTERVAL_SECS as i64);
        let mut due = last.map_or(now, |at| at + idle);
        // An expired value newer than its own reset must not start a polling loop.
        for window in rows {
            if let Some(reset) = window.resets_at.filter(|&r| r > window.fetched_at) {
                due = due.min(reset + chrono::Duration::seconds(2));
            }
        }
        if let Some(at) = self.first {
            let period = if tool == ToolKind::Antigravity && sidecar {
                MIN_CHECK_SECS
            } else {
                CLI_CHECK_SECS
            };
            if last >= self.latest
                || (tool == ToolKind::Codex
                    && last.is_some_and(|t| t + chrono::Duration::seconds(period) > at))
            {
                *self = Self::default();
            } else {
                let activity = at + chrono::Duration::seconds(LOCAL_SETTLE);
                due = due.min(last.map_or(activity, |t| {
                    activity.max(t + chrono::Duration::seconds(period))
                }));
            }
        }
        allowed.map_or(due, |t| t.max(due))
    }
}

// macOS can defer file events until a long-lived writer closes the log.
// Check only the metadata of recent files between discovery scans.
#[derive(Clone, Default, PartialEq)]
struct RecentLogs(Vec<(SystemTime, u64, PathBuf)>);

impl RecentLogs {
    fn read(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut stamps: Vec<_> = paths
            .into_iter()
            .filter_map(|path| {
                let meta = std::fs::symlink_metadata(&path).ok()?;
                if !meta.is_file() {
                    return None;
                }
                Some((meta.modified().ok()?, meta.len(), path))
            })
            .collect();
        stamps.sort_unstable_by(|a, b| b.cmp(a));
        stamps.truncate(8);
        Self(stamps)
    }

    fn recheck(self) -> Self {
        Self::read(self.0.into_iter().map(|(_, _, path)| path))
    }

    fn latest(&self) -> Option<DateTime<Utc>> {
        self.0.first().map(|(at, _, _)| (*at).into())
    }
}

#[derive(Default, Clone)]
struct Files {
    codex: RecentLogs,
    auth: Option<SystemTime>,
    agy: RecentLogs,
    identity: [Option<(SystemTime, u64)>; 2],
    signed_in: bool,
}

impl Files {
    fn read(previous: Option<Self>) -> Self {
        let codex = codex_root_dir();
        let dir = agy_identity_dir();
        let identity = identity_file_stamps(&dir);
        let signed_in = match previous.as_ref() {
            Some(last) if last.identity == identity => last.signed_in,
            _ => AgyLocalIdentity::read(&dir).is_valid() && identity == identity_file_stamps(&dir),
        };
        let (codex_logs, agy) = if let Some(last) = previous {
            (last.codex.recheck(), last.agy.recheck())
        } else {
            (
                RecentLogs::read(collect_rollout_files(&codex)),
                RecentLogs::read(transcript_paths(&agy_brain_roots())),
            )
        };
        Self {
            codex: codex_logs,
            auth: std::fs::metadata(codex.join("auth.json"))
                .and_then(|m| m.modified())
                .ok(),
            agy,
            identity,
            signed_in,
        }
    }
}

fn matches_file(path: &str) -> bool {
    path.ends_with("/app_storage.json")
        || path.ends_with("/credential-user-scope")
        || path.ends_with("/transcript_full.jsonl")
        || path.ends_with("/auth.json")
        || path.ends_with(".jsonl")
        || path.ends_with(".jsonl.zst")
}

pub fn start(app: AppHandle, switched_on_startup: bool) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let root = codex_root_dir();
        let mut dirs = vec![
            root.join("sessions"),
            root.join("archived_sessions"),
            root.join("auth.json"),
            agy_identity_dir(),
        ];
        dirs.extend(agy_brain_roots());
        let watcher =
            crate::fs_watch::watch_paths("app.duetdesk.duet.usage", &dirs, 0.5, matches_file);
        let fs_notify = watcher
            .as_ref()
            .map(|(_, notify)| notify.clone())
            .unwrap_or_else(|| Arc::new(Notify::new()));
        let safety_poll = if watcher.is_some() {
            RESCAN
        } else {
            FALLBACK_POLL
        };
        let mut files = Files::default();
        let mut activity = [Activity::default(), Activity::default()];
        let mut checked = std::collections::HashSet::new();
        let mut previous = Utc::now();
        let mut initial = true;
        let mut switch_due = None;
        let mut scan = Instant::now();
        let mut earliest_scan = scan;
        let mut recheck = scan;

        loop {
            let tick = Instant::now();
            if tick >= scan.min(recheck) {
                let discover = tick >= scan;
                let previous_files = (!discover).then(|| files.clone());
                let Ok(current) =
                    tokio::task::spawn_blocking(move || Files::read(previous_files)).await
                else {
                    tokio::time::sleep(FALLBACK_POLL).await;
                    continue;
                };
                let identity =
                    current.identity != files.identity || current.signed_in != files.signed_in;
                let changes = LocalChanges {
                    codex: current.codex != files.codex || current.auth != files.auth,
                    agy: current.agy != files.agy,
                    identity,
                };
                let old_active = state.snapshot.read().unwrap().active_agy_account_id.clone();
                if changes.codex || changes.agy || changes.identity {
                    let _ = publish(&app, changes, None).await;
                }
                if identity {
                    state.pinland.wake();
                }
                let now = Utc::now();
                let snapshot = state.snapshot.read().unwrap();
                if let Some(at) = current
                    .codex
                    .latest()
                    .filter(|&at| Some(at) > files.codex.latest())
                {
                    activity[0].mark(at.min(now));
                }
                if let Some(at) = current
                    .agy
                    .latest()
                    .filter(|&at| Some(at) > files.agy.latest())
                {
                    activity[1].mark(at.min(now));
                }
                if old_active != snapshot.active_agy_account_id
                    || (initial && switched_on_startup)
                    || (!initial && current.signed_in && !files.signed_in)
                {
                    switch_due = Some(now + chrono::Duration::from_std(AGY_SWITCH_SETTLE).unwrap());
                    activity[1] = Activity::default();
                }
                initial = false;
                files = current;
                let at = Instant::now();
                earliest_scan = at + CHANGE_INTERVAL;
                if discover {
                    scan = at + safety_poll;
                }
                let recent = files
                    .codex
                    .latest()
                    .max(files.agy.latest())
                    .is_some_and(|t| now - t < chrono::Duration::minutes(3));
                recheck = at
                    + if recent {
                        CHANGE_INTERVAL
                    } else {
                        FALLBACK_POLL
                    };
            }

            let now = Utc::now();
            let settings = state.settings.read().unwrap().clone();
            let snapshot = state.snapshot.read().unwrap().clone();
            if files.signed_in {
                check_recovery(
                    &app,
                    &state,
                    &snapshot.active_agy_account_id,
                    now,
                    &mut checked,
                );
            }
            let mut wait = scan.min(recheck).saturating_duration_since(Instant::now());
            if let Some(delta) = next_forecast_wait(&snapshot, &settings, now) {
                wait = wait.min(delta);
            }
            let mut elapsed = false;
            for at in snapshot.quotas.iter().filter_map(|q| q.resets_at).chain(
                snapshot
                    .agy_accounts
                    .iter()
                    .flat_map(|a| &a.forecasts)
                    .flat_map(|f| [f.at, f.later_at])
                    .flatten(),
            ) {
                elapsed |= previous < at && at <= now;
                if at > now {
                    wait = wait.min((at - now).to_std().unwrap_or_default());
                }
            }
            if elapsed {
                crate::tray::update_tray(&app, &snapshot);
            }
            previous = now;

            if !allow_auto_network(&settings, ToolKind::Antigravity, state.pinland.configured()) {
                switch_due = None;
            }
            if !settings.local_only_auto_refresh {
                let sidecar = settings.agy_sidecar_fast_quota && agy_bridge_sock_path().exists();
                for (index, tool) in TOOLS.into_iter().enumerate() {
                    if !allow_auto_network(&settings, tool, state.pinland.configured())
                        || (index == 1 && !files.signed_in)
                        || (index == 0 && files.auth.is_none())
                    {
                        continue;
                    }
                    if tool == ToolKind::Codex
                        && let Some(pause) = state.remote.power.borrow().pause(Instant::now())
                    {
                        wait = wait.min(pause);
                        continue;
                    }
                    let channel = &state.remote.providers[index];
                    let allowed = *channel.next.lock().unwrap();
                    let mut due =
                        activity[index].deadline(&snapshot.quotas, tool, now, allowed, sidecar);
                    // Active local sessions can keep quota windows fresh indefinitely.
                    // The account-level profile still needs its own daily buckets.
                    if index == 0
                        && let Some(cache) = &snapshot.combined_usage.codex_profile
                    {
                        let at = cache.next_attempt.unwrap_or(now);
                        due = due.min(allowed.map_or(at, |next| next.max(at)));
                    }
                    if index == 1
                        && let Some(at) = switch_due
                    {
                        due = allowed.map_or(at, |next| next.max(at));
                    }
                    if due > now {
                        wait = wait.min((due - now).to_std().unwrap_or_default());
                    } else if let Ok(guard) = channel.lock.clone().try_lock_owned() {
                        if index == 1 {
                            switch_due = None;
                        }
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = check(&app, index, guard, false).await;
                        });
                    }
                }
            }
            tokio::select! {
                _ = fs_notify.notified() => { scan = scan.min(earliest_scan); }
                _ = state.watcher_notify.notified() => {}
                _ = tokio::time::sleep(wait) => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as Delta;

    #[tokio::test]
    async fn codex_sleeps_without_starting_queries_or_bypassing_a_cooldown() {
        let remote = RemoteChecks::default();
        let allowed = Utc::now() + Delta::minutes(80);
        *remote.providers[0].next.lock().unwrap() = Some(allowed);
        assert_eq!(remote.while_awake(async { 1 }).await, Some(1));
        let start = Instant::now();
        remote.set_sleeping(true, start);
        assert_eq!(remote.power.borrow().pause(start), Some(Duration::MAX));
        assert_eq!(
            remote.while_awake(async { panic!("ran in sleep") }).await,
            None::<()>
        );
        remote.set_sleeping(false, start);
        assert_eq!(
            remote.power.borrow().pause(start),
            Some(Duration::from_secs(10))
        );
        assert_eq!(
            remote.power.borrow().pause(start + Duration::from_secs(10)),
            None
        );
        assert_eq!(*remote.providers[0].next.lock().unwrap(), Some(allowed));
        assert!(remote.while_awake(async { 2 }).await.is_none());
    }

    #[tokio::test]
    async fn sleep_interrupts_an_inflight_check_without_reporting_failure() {
        let remote = RemoteChecks::default();
        let request = async {
            remote.set_sleeping(true, Instant::now());
            std::future::pending::<()>().await
        };
        let done = tokio::time::timeout(Duration::from_secs(1), remote.while_awake(request)).await;
        assert_eq!(done.unwrap(), None);
        assert!(!remote.busy());
    }

    #[test]
    fn local_updates_are_independent_of_provider_opt_in() {
        let mut settings = DuetSettings::default();
        assert!(allow_auto_network(&settings, ToolKind::Codex, true));
        assert!(!allow_auto_network(&settings, ToolKind::Antigravity, false));
        settings.agy_auto_network = true;
        assert!(allow_auto_network(&settings, ToolKind::Antigravity, false));
        assert!(!allow_auto_network(&settings, ToolKind::Antigravity, true));
        settings.local_only_auto_refresh = true;
        assert!(
            TOOLS
                .into_iter()
                .all(|t| !allow_auto_network(&settings, t, false))
        );
    }

    fn row(tool: ToolKind, at: DateTime<Utc>) -> QuotaWindow {
        QuotaWindow {
            tool,
            fetched_at: at,
            group: "Test".into(),
            window: "weekly".into(),
            remaining_percent: 60.0,
            used_percent: 40.0,
            resets_at: None,
            source: "test".into(),
        }
    }

    #[test]
    fn ongoing_writes_do_not_postpone_first_check_or_bypass_cooldowns() {
        let tool = ToolKind::Antigravity;
        let now = Utc::now();
        let windows = [
            row(tool, now - Delta::minutes(10)),
            row(ToolKind::Codex, now),
        ];
        let mut activity = Activity::default();
        for i in 0..9 {
            activity.mark(now + Delta::seconds(i));
        }
        assert_eq!(
            activity.deadline(&windows, tool, now, None, true),
            now + Delta::seconds(3)
        );
        let allowed = now + Delta::minutes(30);
        assert_eq!(
            activity.deadline(&windows, tool, now, Some(allowed), true),
            allowed
        );
        let last = now - Delta::seconds(10);
        assert_eq!(
            activity.deadline(&[row(tool, last)], tool, now, None, true),
            last + Delta::seconds(60)
        );
        assert_eq!(
            activity.deadline(&[row(tool, last)], tool, now, None, false),
            last + Delta::seconds(300)
        );
    }

    #[test]
    fn local_codex_limits_reset_only_codex_idle_timer() {
        let now = Utc::now();
        let tool = ToolKind::Codex;
        let mut activity = Activity::default();
        activity.mark(now);
        let last = now - Delta::seconds(1);
        let windows = [
            row(tool, last),
            row(ToolKind::Antigravity, now - Delta::minutes(20)),
        ];
        assert_eq!(
            activity.deadline(&windows, tool, now, None, true),
            last + Delta::minutes(30)
        );
        assert!(activity.first.is_none());
        assert_eq!(
            Activity::default().deadline(&windows, ToolKind::Antigravity, now, None, true),
            now + Delta::minutes(10)
        );
        let later = now + Delta::minutes(6);
        activity.mark(later);
        assert_eq!(
            activity.deadline(&windows, tool, later, None, true),
            later + Delta::seconds(3)
        );
    }

    #[test]
    fn reset_is_confirmed_once_without_looping_on_expired_data() {
        let now = Utc::now();
        let mut q = row(ToolKind::Codex, now);
        q.resets_at = Some(now + Delta::seconds(20));
        let due = |q: &QuotaWindow| {
            Activity::default().deadline(std::slice::from_ref(q), q.tool, now, None, false)
        };
        assert_eq!(due(&q), now + Delta::seconds(22));
        q.fetched_at = now + Delta::seconds(22);
        assert_eq!(due(&q), q.fetched_at + Delta::minutes(30));
    }

    #[test]
    fn open_log_is_observed_without_a_close_event() {
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("log.jsonl");
        let mut stream = std::fs::File::create(&path).unwrap();
        let recent = RecentLogs::read([path.clone()]);
        writeln!(&mut stream, "test").unwrap();
        let next = recent.clone().recheck();
        assert!(next != recent);
        assert_eq!(next.0[0].1, 5);
        assert!(next.clone().recheck() == next);
        drop(stream);
        std::fs::remove_file(path).unwrap();
        assert!(next.recheck().latest().is_none());
    }
}
