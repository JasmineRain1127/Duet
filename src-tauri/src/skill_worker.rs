use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::{fs, time::Duration};

use duet_core::paths::duet_dir;
use duet_core::skills::{
    SkillsDirs,
    discovery::{self, Discovery},
};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::Notify;

const CHECKING_WAIT: Duration = Duration::from_secs(5);
const FALLBACK_POLL_WAIT: Duration = Duration::from_secs(15);

static SKILL_WAKE: OnceLock<Arc<Notify>> = OnceLock::new();
static WORKER_CHECKING_WAIT: AtomicBool = AtomicBool::new(false);

fn skill_wake() -> &'static Arc<Notify> {
    SKILL_WAKE.get_or_init(|| Arc::new(Notify::new()))
}

fn has_checking(view: &Discovery) -> bool {
    view.pending.values().any(|item| item.checking)
}

fn wake_worker_if_checking_unarmed(
    view: &Discovery,
    manual_wake: &Notify,
    checking_wait_flag: &AtomicBool,
) -> bool {
    if has_checking(view) && !checking_wait_flag.load(Ordering::SeqCst) {
        manual_wake.notify_one();
        true
    } else {
        false
    }
}

// Serialize scans and edits, including a second running copy of Duet. Never
// wait on the webview thread or take the quota refresh lock for filesystem I/O.
pub async fn run<T: Send + 'static>(
    work: impl FnOnce(&SkillsDirs) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(move || {
        let root = duet_dir();
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let lock = fs::File::options()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(root.join("skills.lock"))
            .map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        work(&SkillsDirs::default())
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn run_skill_discovery(
    app: AppHandle,
    auto_share: Option<bool>,
    dismiss: Option<String>,
    muted: Option<bool>,
) -> Result<Discovery, String> {
    run(move |dirs| {
        let result = discovery::update(
            dirs,
            &duet_dir().join("skill-discovery.json"),
            auto_share,
            dismiss.as_deref(),
            muted,
        )
        .map_err(|e| format!("{e:#}"))?;
        if result.changed {
            let _ = app.emit("duet://skills-changed", &result.view);
        }
        if !result.view.muted {
            for (ids, title) in [
                (&result.found, "发现新技能，打开工具库核对"),
                (&result.shared, "新技能已共享给两个 AI"),
            ] {
                if ids.is_empty() {
                    continue;
                }
                let body = if ids.len() == 1 {
                    ids[0].clone()
                } else {
                    format!("{} 等 {} 个技能", ids[0], ids.len())
                };
                if let Err(e) = app.notification().builder().title(title).body(body).show() {
                    tracing::warn!("技能提醒发送失败 {e}");
                }
            }
        }
        Ok(result.view)
    })
    .await
}

#[tauri::command]
pub async fn skill_discovery(
    app: AppHandle,
    auto_share: Option<bool>,
    dismiss: Option<String>,
    muted: Option<bool>,
) -> Result<Discovery, String> {
    let view = run_skill_discovery(app, auto_share, dismiss, muted).await?;
    // Only wake the background worker from UI-triggered calls when a checking
    // item exists and the worker is not already armed on its 5s stability timer.
    wake_worker_if_checking_unarmed(&view, skill_wake(), &WORKER_CHECKING_WAIT);
    Ok(view)
}

async fn run_discovery_loop<F, Fut>(
    mut scan: F,
    fs_notify: Option<Arc<Notify>>,
    manual_wake: Arc<Notify>,
    checking_wait_flag: &AtomicBool,
    check_interval: Duration,
    fallback_interval: Duration,
    mut on_error_change: impl FnMut(Option<String>),
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<Discovery, String>>,
{
    let mut last_error = None;
    loop {
        let res = scan().await;
        let checking = res.as_ref().is_ok_and(has_checking);
        let error = res.err();
        if error != last_error {
            on_error_change(error.clone());
            last_error = error;
        }
        if let Some(ref fs_notify) = fs_notify {
            if checking {
                checking_wait_flag.store(true, Ordering::SeqCst);
                tokio::select! {
                    _ = fs_notify.notified() => {}
                    _ = manual_wake.notified() => {}
                    _ = tokio::time::sleep(check_interval) => {}
                }
                checking_wait_flag.store(false, Ordering::SeqCst);
            } else {
                tokio::select! {
                    _ = fs_notify.notified() => {}
                    _ = manual_wake.notified() => {}
                }
            }
        } else {
            let wait = if checking {
                check_interval
            } else {
                fallback_interval
            };
            checking_wait_flag.store(checking, Ordering::SeqCst);
            tokio::select! {
                _ = manual_wake.notified() => {}
                _ = tokio::time::sleep(wait) => {}
            }
            checking_wait_flag.store(false, Ordering::SeqCst);
        }
    }
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let dirs = SkillsDirs::default();
        let watch_dirs = crate::fs_watch::dedup_paths([
            dirs.codex,
            dirs.legacy_codex,
            dirs.agy,
            dirs.ssot,
        ]);
        let watcher = crate::fs_watch::watch_paths(
            "app.duetdesk.duet.skill_watch",
            &watch_dirs,
            1.5,
            |path| !path.ends_with("/.DS_Store"),
        );
        let (_fs_guard, fs_notify) = match watcher {
            Some((guard, notify)) => (Some(guard), Some(notify)),
            None => (None, None),
        };
        let manual_wake = skill_wake().clone();
        let app_for_scan = app.clone();
        run_discovery_loop(
            move || run_skill_discovery(app_for_scan.clone(), None, None, None),
            fs_notify,
            manual_wake,
            &WORKER_CHECKING_WAIT,
            CHECKING_WAIT,
            FALLBACK_POLL_WAIT,
            move |error| {
                if let Some(e) = &error {
                    tracing::warn!("技能发现暂停 {e}");
                }
                let _ = app.emit("duet://skill-discovery-error", &error);
            },
        )
        .await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicUsize;

    use duet_core::ToolKind;
    use duet_core::skills::discovery::DiscoveryItem;

    fn checking_discovery(checking: bool) -> Discovery {
        let mut pending = BTreeMap::new();
        if checking {
            pending.insert(
                "demo-skill".to_string(),
                DiscoveryItem {
                    source: ToolKind::Codex,
                    error: None,
                    checking: true,
                },
            );
        }
        Discovery {
            auto_share: true,
            muted: false,
            pending,
        }
    }

    #[tokio::test]
    async fn checking_scan_does_not_self_wake_and_sleeps_until_stability_or_events() {
        let scans = Arc::new(AtomicUsize::new(0));
        let scans_in_loop = Arc::clone(&scans);
        let fs_notify = Arc::new(Notify::new());
        let manual_wake = Arc::new(Notify::new());
        let checking_wait = Arc::new(AtomicBool::new(false));
        let checking_wait_in_loop = Arc::clone(&checking_wait);

        let handle = tokio::spawn({
            let fs_notify = Arc::clone(&fs_notify);
            let manual_wake = Arc::clone(&manual_wake);
            async move {
                run_discovery_loop(
                    move || {
                        let count = scans_in_loop.fetch_add(1, Ordering::SeqCst) + 1;
                        async move {
                            // First scan detects a newly installed skill in `checking` state.
                            // Second scan (after stability wait) finishes sharing so `checking` clears.
                            Ok(checking_discovery(count == 1))
                        }
                    },
                    Some(fs_notify),
                    manual_wake,
                    &checking_wait_in_loop,
                    Duration::from_millis(300),
                    Duration::from_secs(15),
                    |_| {},
                )
                .await;
            }
        });

        // During the stability window (250ms < 300ms), there must be NO self-wake spin.
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(
            scans.load(Ordering::SeqCst),
            1,
            "background worker must not self-wake while waiting for stability"
        );
        // UI calls while worker is already in its stability wait must not wake it early.
        assert!(!wake_worker_if_checking_unarmed(
            &checking_discovery(true),
            &manual_wake,
            &checking_wait
        ));

        // After the 300ms stability window elapses, worker runs the second scan and settles idle.
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(scans.load(Ordering::SeqCst), 2);
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(scans.load(Ordering::SeqCst), 2);

        // File event still wakes the idle worker immediately.
        fs_notify.notify_one();
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert_eq!(scans.load(Ordering::SeqCst), 3);

        // UI-triggered discovery turning `checking` on while idle wakes the worker once.
        assert!(wake_worker_if_checking_unarmed(
            &checking_discovery(true),
            &manual_wake,
            &checking_wait
        ));
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert_eq!(scans.load(Ordering::SeqCst), 4);

        handle.abort();
    }

    #[tokio::test]
    async fn temp_dir_auto_share_waits_for_stability_without_busy_looping() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = SkillsDirs {
            codex: tmp.path().join("codex"),
            legacy_codex: tmp.path().join("legacy"),
            codex_plugins: tmp.path().join("codex-plugins"),
            agy: tmp.path().join("agy"),
            agy_plugins: tmp.path().join("agy-plugins"),
            ssot: tmp.path().join("ssot"),
            backups: tmp.path().join("backups"),
        };
        let journal = tmp.path().join("skill-discovery.json");
        fs::create_dir_all(&dirs.codex).unwrap();
        fs::create_dir_all(&dirs.agy).unwrap();

        // Seed baseline with auto_share enabled.
        let seeded = discovery::update(&dirs, &journal, Some(true), None, None).unwrap();
        assert!(seeded.view.auto_share);
        assert!(seeded.view.pending.is_empty());

        // Drop a newly installed personal skill into codex.
        let new_skill = dirs.codex.join("fresh-skill");
        fs::create_dir_all(&new_skill).unwrap();
        fs::write(new_skill.join("SKILL.md"), "# fresh skill\n").unwrap();

        let scans = Arc::new(AtomicUsize::new(0));
        let scans_in_loop = Arc::clone(&scans);
        let fs_notify = Arc::new(Notify::new());
        let manual_wake = Arc::new(Notify::new());
        let checking_wait = Arc::new(AtomicBool::new(false));
        let checking_wait_in_loop = Arc::clone(&checking_wait);
        let dirs_in_loop = dirs.clone();
        let journal_in_loop = journal.clone();

        let handle = tokio::spawn({
            let fs_notify = Arc::clone(&fs_notify);
            let manual_wake = Arc::clone(&manual_wake);
            async move {
                run_discovery_loop(
                    move || {
                        scans_in_loop.fetch_add(1, Ordering::SeqCst);
                        let d = dirs_in_loop.clone();
                        let j = journal_in_loop.clone();
                        async move {
                            discovery::update(&d, &j, None, None, None)
                                .map(|u| u.view)
                                .map_err(|e| format!("{e:#}"))
                        }
                    },
                    Some(fs_notify),
                    manual_wake,
                    &checking_wait_in_loop,
                    CHECKING_WAIT,
                    FALLBACK_POLL_WAIT,
                    |_| {},
                )
                .await;
            }
        });

        // Exact 250ms isolation check: worker detects `fresh-skill` as checking on scan #1
        // and sleeps cleanly on the 5s stability timer with zero self-wake spins.
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(scans.load(Ordering::SeqCst), 1);
        assert!(checking_wait.load(Ordering::SeqCst));

        // After the real 5s stability window, worker performs scan #2 and auto-shares to both AIs.
        tokio::time::sleep(Duration::from_secs(5) + Duration::from_millis(200)).await;
        assert_eq!(scans.load(Ordering::SeqCst), 2);
        assert!(dirs.ssot.join("fresh-skill/SKILL.md").is_file());
        assert!(dirs.codex.join("fresh-skill").is_symlink());
        assert!(dirs.agy.join("fresh-skill").is_symlink());
        assert!(!checking_wait.load(Ordering::SeqCst));

        handle.abort();
    }
}
