//! Network checks share one reservation per provider across the desktop, tray,
//! CLI and restarts. Local file updates never acquire or extend this reservation.
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::codex_quota::{fetch_via_app_server, read_codex_identity};
use crate::db::DuetDb;
use crate::paths::{agy_bridge_sock_path, codex_root_dir, duet_db_path};
use crate::ToolKind;

pub const MIN_CHECK_SECS: i64 = 60;
pub const CLI_CHECK_SECS: i64 = 300;

// Keep a reason across restarts without storing app-server messages, IDs or URLs.
#[derive(Clone, Copy, Serialize, Deserialize)]
enum Failure {
    Limited,
    Identity,
    Timeout,
    Unavailable,
}

impl Failure {
    fn classify(message: &str) -> Self {
        let lower = message.to_ascii_lowercase();
        if is_throttled(message) {
            Self::Limited
        } else if ["账号", "身份", "登录", "401", "403"]
            .iter()
            .any(|s| message.contains(s))
        {
            Self::Identity
        } else if lower.contains("timed out")
            || lower.contains("timeout")
            || message.contains("超时")
        {
            Self::Timeout
        } else {
            Self::Unavailable
        }
    }
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct Gate {
    start: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    failures: u32,
    #[serde(default)]
    cooldown: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_failure: Option<Failure>,
}

#[derive(Debug)]
pub struct CheckResult {
    pub next_allowed: DateTime<Utc>,
    pub warning: Option<String>,
    pub attempted: bool,
}

pub(crate) fn is_throttled(text: &str) -> bool {
    let s = text.to_ascii_lowercase();
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == "429")
        || [
            "too many requests",
            "rate limit exceeded",
            "rate_limit_exceeded",
            "resource_exhausted",
            "retry-after",
            "retry_after_seconds",
        ]
        .iter()
        .any(|needle| s.contains(needle))
}

// Forward numeric server wait hints without ever exposing raw error payloads in the UI.
pub(crate) fn retry_after_seconds(text: &str) -> i64 {
    let lower = text.to_ascii_lowercase();
    ["retry-after", "retry_after_seconds"]
        .into_iter()
        .filter_map(|key| lower.split_once(key))
        .filter_map(|(_, value)| {
            value
                .trim_start_matches(|c: char| {
                    c.is_ascii_whitespace() || matches!(c, ':' | '=' | '"')
                })
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse::<i64>()
                .ok()
        })
        .max()
        .unwrap_or(0)
        .min(31_536_000)
}

pub(crate) fn limited_error(text: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "Quota request limited (429) Retry-After: {}",
        retry_after_seconds(text)
    )
}

impl Gate {
    pub(crate) fn warning(&self, tool: ToolKind, now: DateTime<Utc>) -> Option<String> {
        let until = self.until.filter(|&at| at > now && self.failures > 0)?;
        let reason = match self.last_failure? {
            Failure::Limited => "查询受限",
            Failure::Identity => "查询需要确认登录身份",
            Failure::Timeout => "查询超时",
            Failure::Unavailable => "查询失败",
        };
        let count = if self.failures > 1 {
            format!("（连续 {} 次）", self.failures)
        } else {
            String::new()
        };
        Some(format!(
            "{} 额度联网{reason}{count}，{} 前暂停联网查询",
            tool.display_name(),
            until.with_timezone(&chrono::Local).format("%m/%d %H:%M:%S")
        ))
    }

    fn reserve(&mut self, now: DateTime<Utc>, interval: i64) -> Option<DateTime<Utc>> {
        if let Some(until) = self.until.filter(|until| *until > now) {
            return Some(until);
        }
        self.start = Some(now);
        self.last_failure = None;
        self.until = Some(now + Duration::seconds(interval));
        None
    }

    fn finish(
        &mut self,
        start: DateTime<Utc>,
        now: DateTime<Utc>,
        interval: i64,
        error: Option<&str>,
    ) -> DateTime<Utc> {
        if self.start != Some(start) {
            return self.until.unwrap_or(now);
        }
        self.last_failure = error.map(Failure::classify);
        let wait = if let Some(message) = error {
            self.failures = self.failures.saturating_add(1);
            let base =
                if is_throttled(message) || message.contains("403") || message.contains("401") {
                    1800
                } else {
                    300
                };
            self.cooldown = (base * (1 << (self.failures - 1).min(4)))
                .min(7200)
                .max(self.cooldown);
            self.cooldown.max(retry_after_seconds(message))
        } else {
            self.failures = 0;
            self.cooldown = 0;
            interval
        };
        let deadline = now + Duration::seconds(wait);
        self.until = Some(deadline);
        deadline
    }
}

async fn remote_codex(start: DateTime<Utc>) -> anyhow::Result<()> {
    let root = codex_root_dir();
    let before = read_codex_identity(&root);
    let scope = before.as_ref().and_then(|(_, key)| key.as_deref());
    let mut cache = scope.and_then(|key| {
        DuetDb::open(&duet_db_path())
            .ok()?
            .load_codex_profile(key)
            .ok()
    });
    let due = cache
        .as_ref()
        .is_some_and(|c| c.next_attempt.is_none_or(|at| at <= start));
    let (result, profile) = fetch_via_app_server(&root, due).await?;
    anyhow::ensure!(before == read_codex_identity(&root), "Codex 登录账号已变化");
    let mut db = DuetDb::open(&duet_db_path())?;
    // A rate limit on any account read pauses the whole provider. Keep the
    // successful quota data even when the optional account usage read failed.
    let limited = profile
        .as_ref()
        .and_then(|r| r.as_ref().err())
        .map(|err| err.to_string())
        .filter(|s| is_throttled(s));
    if let (Some(key), Some(cache), Some(response)) = (scope, cache.as_mut(), profile) {
        cache.record(response, Utc::now());
        if db.save_codex_profile(key, cache).is_err() {
            tracing::warn!("Could not cache Codex profile");
        }
    }
    anyhow::ensure!(!result.windows.is_empty(), "Codex 未返回有效额度");
    // Compare against request start, not process exit. A session may have
    // provided a newer reading while the app-server was still running.
    db.save_codex_if_newer(&result, start)?;
    if let Some(message) = limited {
        return Err(limited_error(&message));
    }
    Ok(())
}

pub async fn check_quota(tool: ToolKind, use_sidecar: bool) -> CheckResult {
    let start = Utc::now();
    let sidecar = use_sidecar && cfg!(unix) && agy_bridge_sock_path().exists();
    let interval = match tool {
        ToolKind::Antigravity if !sidecar => CLI_CHECK_SECS,
        _ => MIN_CHECK_SECS,
    };
    let update =
        |f: &mut dyn FnMut(&mut Gate)| DuetDb::open(&duet_db_path())?.update_quota_gate(tool, f);
    let mut blocked = None;
    if update(&mut |gate| blocked = gate.reserve(start, interval)).is_err() {
        return CheckResult {
            next_allowed: start + Duration::minutes(5),
            attempted: false,
            warning: Some(format!(
                "{} 额度未能锁定查询间隔，已暂停联网查额",
                tool.display_name()
            )),
        };
    }
    if let Some(until) = blocked {
        return CheckResult {
            next_allowed: until,
            warning: None,
            attempted: false,
        };
    }

    let result = match tool {
        ToolKind::Codex => remote_codex(start).await,
        ToolKind::Antigravity => crate::snapshot::refresh_agy_quotas(sidecar).await,
    };
    let now = Utc::now();
    let error = result.err().map(|e| e.to_string());
    let mut next = now + Duration::minutes(30);
    let mut warning = None;
    let saved = update(&mut |gate| {
        next = gate.finish(start, now, interval, error.as_deref());
        warning = gate.warning(tool, now);
    });
    let warning = if saved.is_err() {
        Some(format!("{} 额度查询间隔保存失败", tool.display_name()))
    } else {
        warning
    };
    CheckResult {
        next_allowed: next,
        warning,
        attempted: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex_quota::CodexQuotaResult;
    use crate::QuotaWindow;

    #[test]
    fn cooldown_reason_survives_restart_without_storing_raw_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("quota.db");
        let tool = ToolKind::Codex;
        let mut db = DuetDb::open(&path).unwrap();
        let mut at = Utc::now();
        for _ in 0..6 {
            db.update_quota_gate(tool, |g| {
                assert!(g.reserve(at, 60).is_none());
                at = g.finish(
                    at,
                    at,
                    60,
                    Some("Timed out reading Codex app-server quota PRIVATE"),
                );
            })
            .unwrap();
        }
        drop(db);
        let db = DuetDb::open(&path).unwrap();
        let mut gate = db.load_quota_gate(tool).unwrap();
        assert_eq!(gate.cooldown, 4800);
        assert!(!serde_json::to_string(&gate).unwrap().contains("PRIVATE"));
        let msg = gate.warning(tool, at - Duration::seconds(1)).unwrap();
        assert!(msg.contains("Codex 额度联网查询超时（连续 6 次）"));
        assert!(gate.warning(tool, at).is_none());
        assert!(gate.reserve(at, 60).is_none());
        gate.finish(at, at, 60, None);
        assert!(gate.warning(tool, at).is_none());
        assert_eq!(gate.failures, 0);
        assert_eq!(gate.cooldown, 0);
    }

    #[test]
    fn reservations_survive_reopen_and_only_block_one_provider() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("gate.db");
        let now = Utc::now();
        let reserve = |tool, at| {
            let mut blocked = None;
            DuetDb::open(&path)
                .unwrap()
                .update_quota_gate(tool, |g| {
                    blocked = g.reserve(at, MIN_CHECK_SECS);
                })
                .unwrap();
            blocked
        };
        assert_eq!(reserve(ToolKind::Codex, now), None);
        assert_eq!(reserve(ToolKind::Antigravity, now), None);
        assert_eq!(
            reserve(ToolKind::Codex, now + Duration::seconds(1)),
            Some(now + Duration::minutes(1))
        );
        let failure = limited_error(r#"{"status":429,"retry_after_seconds":4500}"#);
        DuetDb::open(&path)
            .unwrap()
            .update_quota_gate(ToolKind::Codex, |gate| {
                gate.finish(now, now, MIN_CHECK_SECS, Some(&failure.to_string()));
            })
            .unwrap();
        let later = now + Duration::minutes(31);
        assert_eq!(
            reserve(ToolKind::Codex, later),
            Some(now + Duration::seconds(4500))
        );
        assert_eq!(reserve(ToolKind::Antigravity, later), None);
    }

    #[test]
    fn failure_cooldowns_reset_only_on_success() {
        let mut g = Gate::default();
        let now = Utc::now();
        let mut at = now;
        for (error, wait) in [
            (Some("offline"), 300),
            (Some("429"), 3600),
            (Some("offline"), 3600),
            (None, 60),
            (Some("offline"), 300),
        ] {
            assert_eq!(g.reserve(at, 60), None);
            let next = g.finish(at, at, 60, error);
            assert_eq!((next - at).num_seconds(), wait);
            at = next;
        }
        assert!(!is_throttled("time 1742921429"));
    }

    #[test]
    fn slow_remote_response_cannot_overwrite_newer_local_event() {
        let tmp = tempfile::tempdir().unwrap();
        let mut db = DuetDb::open(&tmp.path().join("quota.db")).unwrap();
        let start = Utc::now();
        let event = start + Duration::seconds(1);
        let reading = |at, pct| CodexQuotaResult {
            account: None,
            windows: vec![QuotaWindow {
                tool: ToolKind::Codex,
                group: "Codex".into(),
                window: "weekly".into(),
                remaining_percent: pct,
                used_percent: 100.0 - pct,
                fetched_at: at,
                resets_at: None,
                source: "test".into(),
            }],
        };
        assert!(db.save_codex_if_newer(&reading(event, 56.), event).unwrap());
        assert!(!db
            .save_codex_if_newer(&reading(event + Duration::seconds(1), 60.), start)
            .unwrap());
        assert_eq!(
            db.load_quota_cache(ToolKind::Codex).unwrap()[0].remaining_percent,
            56.
        );
    }
}
