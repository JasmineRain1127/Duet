//! Import local Antigravity desktop reports. A fresh report can select its
//! already-paired account when the two local login files disagree.
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;

use crate::agy_identity::{agy_identity_dir, identity_file_stamps, AgyLocalIdentity};
use crate::db::DuetDb;
use crate::paths::duet_db_path;
use crate::recovery::pool_name;
use crate::snapshot::AGY_SWITCH_SETTLE;
use crate::{AgyAccountSnapshot, QuotaWindow, ToolKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Import {
    Disconnected,
    AccessLost,
    Waiting,
    Invalid,
    Stale,
    IdentityPending,
    Connected,
    Updated,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    provider: Option<String>,
    status: String,
    #[serde(alias = "account_scope")]
    account_scope: String,
    #[serde(alias = "updated_at")]
    updated_at: f64,
    windows: Vec<Window>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    label: String,
    #[serde(alias = "duration_minutes")]
    duration_minutes: u32,
    #[serde(alias = "used_percent")]
    used_percent: f64,
    #[serde(alias = "resets_at")]
    resets_at: Option<f64>,
}

fn timestamp(seconds: f64) -> Result<DateTime<Utc>, Import> {
    if !seconds.is_finite() || !(1.0..4_000_000_000.).contains(&seconds) {
        return Err(Import::Invalid);
    }
    DateTime::from_timestamp_millis((seconds * 1000.).round() as i64).ok_or(Import::Invalid)
}

impl Report {
    fn parse(
        &self,
        account: &AgyAccountSnapshot,
        login_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Vec<QuotaWindow>, Import> {
        if self.provider.as_deref().is_some_and(|p| p != "antigravity")
            || self.status != "available"
            || self.account_scope.len() != 64
            || !self.account_scope.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(Import::Invalid);
        }
        // updated_at is the *start* of PINland's query, not the plist mtime.
        let at = timestamp(self.updated_at)?;
        if at > now || now - at >= Duration::minutes(3) {
            return Err(Import::Stale);
        }
        if !account.is_active || at <= login_at + Duration::from_std(AGY_SWITCH_SETTLE).unwrap() {
            return Err(Import::IdentityPending);
        }
        if account.updated_at.is_some_and(|t| t >= at)
            || account.quotas.iter().any(|q| q.fetched_at >= at)
        {
            return Err(Import::Connected);
        }

        let mut rows: Vec<QuotaWindow> = Vec::new();
        for win in &self.windows {
            let group = match pool_name(&win.label) {
                "Gemini" => "Gemini Models",
                "Claude & GPT" => "Claude and GPT models",
                _ => continue,
            };
            let key = match win.duration_minutes {
                300 => "5h",
                10080 => "weekly",
                _ => continue,
            };
            let resets_at = win.resets_at.map(timestamp).transpose()?;
            if !(0.0..=100.0).contains(&win.used_percent)
                || (win.used_percent > 0. && resets_at.is_none_or(|t| t <= now))
                || rows.iter().any(|r| r.group == group && r.window == key)
            {
                return Err(Import::Invalid);
            }
            rows.push(QuotaWindow {
                tool: ToolKind::Antigravity,
                group: group.into(),
                window: key.into(),
                remaining_percent: 100. - win.used_percent,
                used_percent: win.used_percent,
                resets_at,
                source: "pinland".into(),
                fetched_at: at,
            });
        }
        // PINland intentionally omits the short window when the weekly pool is
        // exhausted. Preserve the blocker, never invent a 5h percentage.
        let complete = |pool: &str| {
            let matching = |key: &str| {
                rows.iter()
                    .find(|q| pool_name(&q.group) == pool && q.window == key)
            };
            matching("weekly")
                .is_some_and(|q| q.remaining_percent == 0. || matching("5h").is_some())
        };
        // The transaction checks for lost pools against the report's owner.
        if !complete("Gemini") || rows.iter().any(|q| !complete(pool_name(&q.group))) {
            return Err(Import::Invalid);
        }
        rows.sort_by_key(|q| (q.group != "Gemini Models", q.window != "5h"));
        Ok(rows)
    }
}

/// Read only after authorization. A native access error is distinct from an
/// empty cache. Neither permits falling back to an automatic network request.
pub fn sync_local_quota(
    account: &AgyAccountSnapshot,
    read: impl FnOnce() -> Option<Vec<u8>>,
) -> anyhow::Result<Import> {
    let dir = agy_identity_dir();
    let stamps = identity_file_stamps(&dir);
    let identity = AgyLocalIdentity::read(&dir);
    let Some(bytes) = read() else {
        return Ok(Import::AccessLost);
    };
    if bytes.is_empty() {
        return Ok(Import::Waiting);
    }
    let Ok(report) = serde_json::from_slice::<Report>(&bytes) else {
        return Ok(Import::Invalid);
    };
    // The shared scope file can disappear on Gemini logout. A fresh desktop
    // report and a matching desktop email still identify a paired account.
    // A scope alone must never speak for the desktop.
    let [Some((desktop, _)), shared] = stamps else {
        return Ok(Import::IdentityPending);
    };
    if identity.email.is_none() {
        return Ok(Import::IdentityPending);
    }
    let changed = shared.map_or(desktop, |(scope, _)| desktop.max(scope));
    let rows = match report.parse(account, changed.into(), Utc::now()) {
        Ok(rows) => rows,
        Err(status) => return Ok(status),
    };
    let mut db = DuetDb::open(&duet_db_path())?;
    if identity != AgyLocalIdentity::read(&dir) || stamps != identity_file_stamps(&dir) {
        return Ok(Import::IdentityPending);
    }
    db.save_pinland_quotas(&account.id, &identity, &rows, &report.account_scope)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn commit(
        db: &mut DuetDb,
        account: &AgyAccountSnapshot,
        identity: &AgyLocalIdentity,
        report: &Report,
        rows: &[QuotaWindow],
    ) -> anyhow::Result<Import> {
        db.save_pinland_quotas(&account.id, identity, rows, &report.account_scope)
    }

    fn at(index: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000 + index, 0).unwrap()
    }

    fn id(key: &str) -> AgyLocalIdentity {
        AgyLocalIdentity {
            email: Some(format!("{key}@example.invalid")),
            user_scope: Some(format!("user-{key}")),
        }
    }

    fn sample(key: &str, t: i64, used: f64) -> Report {
        serde_json::from_value(json!({
            "provider":"antigravity", "status":"available", "account_scope":key.repeat(64),
            "updated_at":at(t).timestamp(),
            "windows":[
                {"label":"Gemini","durationMinutes":10080,"usedPercent":65.0,"resetsAt":at(90000).timestamp()},
                {"label":"Gemini Models","duration_minutes":300,"used_percent":used,"resets_at":at(10000).timestamp()},
                {"label":"Claude + GPT","durationMinutes":300,"usedPercent":0.0},
                {"label":"Claude and GPT models","durationMinutes":10080,"usedPercent":0.0}
            ]
        })).unwrap()
    }

    fn active(db: &DuetDb) -> AgyAccountSnapshot {
        db.list_agy_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.is_active)
            .unwrap()
    }

    fn save(db: &mut DuetDb, who: &str, source: &str, t: i64, used: f64) -> Import {
        let account = active(db);
        let r = sample(source, t, used);
        let rows = r.parse(&account, at(-60), at(t + 1)).unwrap();
        commit(db, &account, &id(who), &r, &rows).unwrap()
    }

    #[test]
    fn a_b_a_across_restarts_rejects_delayed_crossed_and_unknown_scopes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("duet.db");
        let mut db = DuetDb::open(&path).unwrap();
        db.reconcile_agy_identity(&id("a"), None).unwrap();
        assert_eq!(save(&mut db, "a", "a", 0, 3.), Import::Updated);
        let a = active(&db);
        assert_eq!(a.quotas.len(), 4);
        assert_eq!(a.quotas[0].remaining_percent, 97.);
        assert!(a
            .quotas
            .iter()
            .all(|q| q.fetched_at == at(0) && q.source == "pinland"));
        assert_eq!(
            sample("a", 0, 3.).parse(&a, at(-60), at(2)),
            Err(Import::Connected)
        );
        let pending = sample("a", 5, 4.);
        let rows = pending.parse(&a, at(-60), at(6)).unwrap();
        drop(db);
        let mut db = DuetDb::open(&path).unwrap();
        db.reconcile_agy_identity(&id("b"), None).unwrap();
        let b = active(&db);
        assert_ne!(b.id, a.id);
        assert_eq!(
            pending.parse(&b, at(7), at(20)),
            Err(Import::IdentityPending)
        );
        // An in-flight A read completes after B became active.
        assert_eq!(
            commit(&mut db, &a, &id("a"), &pending, &rows).unwrap(),
            Import::IdentityPending
        );
        // A new time alone does not make an A report a B report.
        assert_eq!(save(&mut db, "b", "a", 20, 66.), Import::IdentityPending);
        assert!(active(&db).quotas.is_empty());
        assert_eq!(save(&mut db, "b", "b", 30, 15.), Import::Updated);
        let b = active(&db);
        assert_eq!(b.quotas[0].remaining_percent, 85.);
        assert_eq!(save(&mut db, "b", "c", 38, 88.), Import::IdentityPending);
        drop(db);
        let mut db = DuetDb::open(&path).unwrap();
        db.reconcile_agy_identity(&id("a"), None).unwrap();
        assert_eq!(active(&db).quotas, a.quotas);
        assert_eq!(save(&mut db, "a", "b", 48, 72.), Import::IdentityPending);
        assert_eq!(
            db.load_quota_cache(ToolKind::Antigravity).unwrap(),
            a.quotas
        );
        assert_eq!(save(&mut db, "a", "a", 60, 9.), Import::Updated);
        assert_eq!(active(&db).quotas[0].remaining_percent, 91.);
        assert_eq!(db.list_agy_accounts().unwrap()[1].quotas, b.quotas);
    }

    #[test]
    fn mixed_identity_and_manual_check_win_races() {
        let mut db = DuetDb::open_in_memory().unwrap();
        db.reconcile_agy_identity(&id("a"), None).unwrap();
        db.reconcile_agy_identity(&id("b"), None).unwrap();
        let mixed = AgyLocalIdentity {
            email: id("b").email,
            user_scope: id("a").user_scope,
        };
        let b = active(&db);
        let r = sample("b", 10, 2.);
        let rows = r.parse(&b, at(-60), at(12)).unwrap();
        assert_eq!(
            commit(&mut db, &b, &mixed, &r, &rows).unwrap(),
            Import::IdentityPending
        );
        let mut manual = sample("b", 12, 3.).parse(&b, at(-60), at(13)).unwrap();
        for q in &mut manual {
            q.source = "agy-sidecar".into();
        }
        db.save_active_agy_account_quotas(&manual, at(9)).unwrap();
        assert_eq!(
            commit(&mut db, &b, &id("b"), &r, &rows).unwrap(),
            Import::IdentityPending
        );
        assert_eq!(active(&db).quotas, manual);
    }

    #[test]
    fn desktop_report_repairs_gemini_scope_mismatch_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("duet.db");
        let mut db = DuetDb::open(&path).unwrap();
        db.reconcile_agy_identity(&id("a"), None).unwrap();
        assert_eq!(save(&mut db, "a", "a", 0, 3.), Import::Updated);
        let a = active(&db);
        db.reconcile_agy_identity(&id("b"), None).unwrap();
        assert_eq!(save(&mut db, "b", "b", 10, 85.), Import::Updated);
        let b = active(&db);
        // Older Duet versions persisted B as active when the desktop stayed on A.
        let mixed = AgyLocalIdentity {
            email: id("a").email,
            user_scope: id("b").user_scope,
        };
        let report = sample("a", 20, 8.);
        let rows = report.parse(&b, at(11), at(21)).unwrap();
        assert_eq!(
            commit(&mut db, &b, &mixed, &report, &rows).unwrap(),
            Import::Updated
        );
        assert_eq!(active(&db).id, a.id);
        assert_eq!(active(&db).quotas, rows);
        assert_eq!(db.load_quota_cache(ToolKind::Antigravity).unwrap(), rows);
        assert_eq!(db.list_agy_accounts().unwrap()[1].quotas, b.quotas);
        drop(db);

        let mut db = DuetDb::open(&path).unwrap();
        let choice = db.reconcile_agy_identity(&mixed, None).unwrap();
        assert!(!choice.switched && !choice.can_fetch_quota);
        assert_eq!(choice.active_account_id, a.id);
        let current = active(&db);
        let unpaired = sample("c", 30, 22.);
        let rows = unpaired.parse(&current, at(11), at(31)).unwrap();
        assert_eq!(
            commit(&mut db, &current, &mixed, &unpaired, &rows).unwrap(),
            Import::IdentityPending
        );
        assert_eq!(active(&db), current);
        assert_eq!(db.list_agy_accounts().unwrap()[1].quotas, b.quotas);
    }

    #[test]
    fn switching_checks_the_owners_time_and_pools_before_changing_the_selection() {
        let mut db = DuetDb::open_in_memory().unwrap();
        db.reconcile_agy_identity(&id("a"), None).unwrap();
        assert_eq!(save(&mut db, "a", "a", 20, 1.), Import::Updated);
        let a = active(&db);
        db.reconcile_agy_identity(&id("b"), None).unwrap();
        let empty = active(&db);
        let mut b_only = sample("b", 10, 80.);
        b_only.windows.truncate(2);
        let b_rows = b_only.parse(&empty, at(-60), at(11)).unwrap();
        assert_eq!(
            commit(&mut db, &empty, &id("b"), &b_only, &b_rows).unwrap(),
            Import::Updated
        );
        let b = active(&db);
        let mixed = AgyLocalIdentity {
            email: id("a").email,
            user_scope: id("b").user_scope,
        };
        let mut earlier = sample("a", 15, 50.);
        let rows = earlier.parse(&b, at(-60), at(16)).unwrap();
        assert_eq!(
            commit(&mut db, &b, &mixed, &earlier, &rows).unwrap(),
            Import::IdentityPending
        );
        earlier.updated_at = at(25).timestamp() as f64;
        earlier.windows.truncate(2);
        let rows = earlier.parse(&b, at(-60), at(26)).unwrap();
        assert_eq!(
            commit(&mut db, &b, &mixed, &earlier, &rows).unwrap(),
            Import::Invalid
        );
        assert_eq!(active(&db), b);
        assert_eq!(db.list_agy_accounts().unwrap()[0].quotas, a.quotas);
        assert_eq!(
            db.load_quota_cache(ToolKind::Antigravity).unwrap(),
            b.quotas
        );
    }

    #[test]
    fn exhausted_week_without_short_window_still_drives_recovery() {
        let mut db = DuetDb::open_in_memory().unwrap();
        db.reconcile_agy_identity(&id("a"), None).unwrap();
        assert_eq!(save(&mut db, "a", "a", 0, 2.), Import::Updated);
        let a = active(&db);
        let mut r = sample("a", 20, 3.);
        r.windows.remove(1);
        assert_eq!(r.parse(&a, at(0), at(22)), Err(Import::Invalid));
        r.windows[0].used_percent = 100.;
        let rows = r.parse(&a, at(0), at(22)).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(
            commit(&mut db, &a, &id("a"), &r, &rows).unwrap(),
            Import::Updated
        );
        let f = active(&db)
            .forecasts
            .into_iter()
            .find(|f| f.pool == "Gemini")
            .unwrap();
        assert!(f.blocked);
        assert_eq!(f.at, Some(at(90000)));
    }

    #[test]
    fn malformed_partial_expired_and_wrong_provider_cannot_erase_balances() {
        let mut db = DuetDb::open_in_memory().unwrap();
        db.reconcile_agy_identity(&id("a"), None).unwrap();
        assert_eq!(save(&mut db, "a", "a", 0, 2.), Import::Updated);
        let a = active(&db);
        let check = |r: &Report| r.parse(&a, at(0), at(300));
        for t in [5, 120, 301] {
            assert_eq!(check(&sample("a", t, 20.)), Err(Import::Stale));
        }
        for used in [-1., 101.] {
            assert_eq!(check(&sample("a", 290, used)), Err(Import::Invalid));
        }
        let mut r = sample("a", 290, 30.);
        r.windows[1].resets_at = Some(at(280).timestamp() as f64);
        assert_eq!(check(&r), Err(Import::Invalid));
        let mut r = sample("a", 290, 20.);
        r.windows.truncate(2);
        let missing_pool = check(&r).unwrap();
        assert_eq!(
            commit(&mut db, &a, &id("a"), &r, &missing_pool).unwrap(),
            Import::Invalid
        );
        let mut r = sample("a", 290, 10.);
        r.account_scope.clear();
        assert_eq!(check(&r), Err(Import::Invalid));
        let mut r = sample("a", 290, 10.);
        r.provider = Some("codex".into());
        assert_eq!(check(&r), Err(Import::Invalid));
        assert_eq!(active(&db).quotas, a.quotas);
    }
}
