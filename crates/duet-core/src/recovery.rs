//! A forecast belongs to one account and one model pool. Never infer a new
//! balance from an elapsed reset time, especially for signed-out accounts.
use crate::{AgyAccountSnapshot, DuetSettings, QuotaWindow};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forecast {
    pub pool: String,
    pub at: Option<DateTime<Utc>>,
    pub blocked: bool,
    pub later_at: Option<DateTime<Utc>>,
}

pub fn pool_name(group: &str) -> &str {
    let name = group.to_ascii_lowercase();
    if name.contains("gemini") {
        "Gemini"
    } else if name.contains("claude") || name.contains("gpt") {
        "Claude & GPT"
    } else {
        group
    }
}

pub fn forecasts(windows: &[QuotaWindow]) -> Vec<Forecast> {
    let mut pools = BTreeMap::<_, Vec<_>>::new();
    for w in windows
        .iter()
        .filter(|w| matches!(w.window.as_str(), "weekly" | "5h"))
    {
        pools.entry(pool_name(&w.group)).or_default().push(w);
    }
    pools
        .into_iter()
        .map(|(pool, rows)| {
            let blocked = rows.iter().any(|w| w.remaining_percent <= 0.);
            let complete = rows.iter().any(|w| {
                w.source == "pinland" && w.window == "weekly" && w.remaining_percent == 0.
            }) || ["5h", "weekly"]
                .iter()
                .all(|k| rows.iter().any(|w| w.window == *k));
            let times = rows
                .iter()
                .filter(|w| {
                    if blocked {
                        w.remaining_percent <= 0.
                    } else {
                        w.remaining_percent < 100.
                    }
                })
                .map(|w| w.resets_at.filter(|t| t.timestamp() > 0));
            let later = if complete && !blocked {
                times.clone().flatten().max()
            } else {
                None
            };
            let at = if !complete {
                None
            } else if blocked {
                times
                    .collect::<Option<Vec<_>>>()
                    .and_then(|v| v.into_iter().max())
            } else {
                times.flatten().min()
            };
            Forecast {
                pool: pool.into(),
                at,
                blocked,
                later_at: later.filter(|v| Some(*v) != at),
            }
        })
        .collect()
}

impl Forecast {
    pub fn display_time(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self.at {
            Some(first) if first <= now && self.later_at.is_some() => self.later_at,
            at => at,
        }
    }
}

pub fn due_level(
    account: &AgyAccountSnapshot,
    f: &Forecast,
    at: DateTime<Utc>,
    settings: &DuetSettings,
    now: DateTime<Utc>,
) -> Option<&'static str> {
    let since = *settings.recovery_since.get(&f.pool)?;
    if account.is_active || at <= since || now - at > Duration::hours(5) {
        return None;
    }
    if now >= at {
        return Some("due");
    }
    let early = at - Duration::minutes(10);
    (settings.early_reminder && since < early && early <= now).then_some("early")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolKind;
    fn window(key: &str, p: f64, mins: i64) -> QuotaWindow {
        let now = DateTime::from_timestamp(1797070000, 0).unwrap();
        QuotaWindow {
            tool: ToolKind::Antigravity,
            group: "Gemini Models".into(),
            window: key.into(),
            remaining_percent: p,
            used_percent: 100. - p,
            resets_at: Some(now + Duration::minutes(mins)),
            source: "test".into(),
            fetched_at: now,
        }
    }
    #[test]
    fn waits_for_last_blocker_and_separates_pools() {
        let short = window("5h", 0., 20);
        let week = window("weekly", 0., 120);
        let mut third = window("5h", 20., 15);
        third.group = "Claude and GPT models".into();
        let f = forecasts(&[short.clone(), week.clone(), third]);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].at, None);
        assert_eq!(f[1].at, week.resets_at);
        assert!(f[1].blocked);
        assert_eq!(
            forecasts(&[short.clone(), window("weekly", 5., 130)])[0].at,
            short.resets_at
        );
        assert_eq!(
            forecasts(&[
                short.clone(),
                QuotaWindow {
                    resets_at: None,
                    ..week
                }
            ])[0]
                .at,
            None
        );
        let available = forecasts(&[window("5h", 10., 20), window("weekly", 7., 130)]);
        assert!(!available[0].blocked);
        assert_eq!(
            available[0].display_time(short.resets_at.unwrap()),
            window("weekly", 7., 130).resets_at
        );
        assert_eq!(available[0].at, short.resets_at);
    }
    #[test]
    fn alert_levels_are_remembered_across_restarts() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("test.db");
        let mark = |cycle, level| {
            crate::db::DuetDb::open(&path)
                .unwrap()
                .mark_alert_if_new("recovery:secondary:Gemini:0", cycle, level)
                .unwrap()
        };
        assert!(mark("first", "early"));
        assert!(mark("first", "due"));
        assert!(!mark("first", "due"));
        assert!(mark("next", "due"));
    }

    #[test]
    fn reminders_follow_inactive_account_and_ignore_past_resets() {
        let q = window("5h", 0., 20);
        let now = q.fetched_at;
        let f = forecasts(&[q, window("weekly", 80., 120)]).remove(0);
        let mut a = AgyAccountSnapshot {
            id: "primary".into(),
            label: "A".into(),
            is_active: false,
            quotas: vec![],
            updated_at: Some(now),
            forecasts: vec![f.clone()],
            bound_email: None,
            has_unrecorded_activity: false,
        };
        let mut s = DuetSettings::default();
        let at = f.at.unwrap();
        assert_eq!(due_level(&a, &f, at, &s, at), None);
        s.recovery_since.insert(f.pool.clone(), now);
        s.early_reminder = true;
        assert_eq!(due_level(&a, &f, at, &s, now), None);
        assert_eq!(
            due_level(&a, &f, at, &s, at - Duration::minutes(9)),
            Some("early")
        );
        assert_eq!(
            due_level(&a, &f, at, &s, at + Duration::minutes(1)),
            Some("due")
        );
        a.is_active = true;
        assert_eq!(due_level(&a, &f, at, &s, at), None);
        a.id = "secondary".into();
        a.is_active = false;
        assert_eq!(due_level(&a, &f, at, &s, at), Some("due"));
        s.recovery_since
            .insert(f.pool.clone(), at + Duration::seconds(1));
        assert_eq!(due_level(&a, &f, at, &s, at + Duration::seconds(5)), None);
    }
}
