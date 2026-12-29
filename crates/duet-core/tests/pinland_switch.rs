//! Exercise the actual identity-file reader and SQLite transaction across
//! launches. The child uses a temporary HOME; no desktop process is required.
#![cfg(unix)]
use std::{
    fs,
    process::Command,
    time::{Duration, SystemTime},
};

use chrono::Utc;
use duet_core::{
    agy_identity::{agy_identity_dir, AgyLocalIdentity},
    agy_passive::{sync_local_quota, Import},
    db::DuetDb,
    paths::duet_db_path,
    ToolKind,
};
use serde_json::json;

fn login(email: &str, scope: &str) {
    let root = agy_identity_dir();
    fs::create_dir_all(&root).unwrap();
    let storage = json!({"agy.onboarding.lastLoginUsername":format!("{email}@example.invalid")});
    for (path, value) in [
        ("app_storage.json", storage.to_string()),
        ("credential-user-scope", format!("local-{scope}")),
    ] {
        let path = root.join(path);
        fs::write(&path, value).unwrap();
        fs::File::open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(30))
            .unwrap();
    }
}

fn report(key: &str, age: i64) -> Option<Vec<u8>> {
    let now = Utc::now().timestamp();
    Some(serde_json::to_vec(&json!({
        "provider":"antigravity","status":"available","accountScope":key.repeat(64),
        "updatedAt":now-age, "windows":[
          {"label":"Gemini","durationMinutes":300,"usedPercent":if key=="a"{5.}else{85.},"resetsAt":now+600},
          {"label":"Gemini","durationMinutes":10080,"usedPercent":0.}
        ]
    })).unwrap())
}

#[test]
fn switch_with_login_files() {
    let Some(stage) = std::env::var_os("DUET_TEST_PINLAND_STAGE") else {
        let home = tempfile::tempdir().unwrap();
        for stage in [
            "a", "b", "back", "gemini", "reverse", "repair", "restart", "logout",
        ] {
            let result = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "switch_with_login_files"])
                .env("HOME", home.path())
                .env("DUET_TEST_PINLAND_HOME", home.path())
                .env("DUET_TEST_PINLAND_STAGE", stage)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{stage}: {}",
                String::from_utf8_lossy(&result.stdout)
            );
        }
        return;
    };
    let home = std::path::PathBuf::from(std::env::var_os("DUET_TEST_PINLAND_HOME").unwrap());
    assert_eq!(duet_db_path(), home.join(".duet/duet.db"));
    assert!(agy_identity_dir().starts_with(&home));
    // Each child starts with the real SQLite state left by its predecessor.
    // Both lagging email and a separate Gemini login can produce the same
    // crossed files. Only the fresh desktop report resolves which is current.
    let (email, scope, desktop, age) = match stage.to_str().unwrap() {
        "a" => ("a", "a", "a", 24),
        "b" => ("b", "b", "b", 20),
        "back" => ("b", "a", "a", 16),
        "gemini" => ("a", "b", "a", 12),
        "reverse" => ("b", "a", "b", 8),
        "repair" => ("a", "b", "a", 4),
        "restart" => ("a", "b", "a", 3),
        "logout" => ("a", "b", "a", 1),
        _ => unreachable!(),
    };
    if stage != "restart" {
        login(email, scope);
    }
    if stage == "repair" {
        // A shared transcript cannot establish consumption by the account
        // incorrectly selected by an older Duet version.
        let logs = home.join(".gemini/antigravity/brain/shared/.system_generated/logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("transcript_full.jsonl"), "{}\n").unwrap();
    }
    let mut db = DuetDb::open(&duet_db_path()).unwrap();
    let before = db.active_agy_account_id().unwrap();
    if stage == "logout" {
        // A shared scope without the desktop file must not select B.
        fs::remove_file(agy_identity_dir().join("app_storage.json")).unwrap();
        let partial = AgyLocalIdentity::read(&agy_identity_dir());
        assert!(!db.reconcile_agy_identity(&partial, None).unwrap().switched);
        let accounts = db.list_agy_accounts().unwrap();
        let active = accounts.iter().find(|a| a.is_active).unwrap();
        assert_eq!(
            sync_local_quota(active, || report("b", 1)).unwrap(),
            Import::IdentityPending
        );
        login(email, scope);
        // The desktop stays on A after Gemini clears the shared scope.
        fs::remove_file(agy_identity_dir().join("credential-user-scope")).unwrap();
    }
    let identity = AgyLocalIdentity::read(&agy_identity_dir());
    let choice = db.reconcile_agy_identity(&identity, None).unwrap();
    if email != scope {
        assert!(
            !choice.can_fetch_quota,
            "manual queries require coherent login"
        );
        assert_eq!(
            choice.active_account_id, before,
            "wait for the desktop report"
        );
    }

    let accounts = db.list_agy_accounts().unwrap();
    let active = accounts.iter().find(|a| a.is_active).unwrap();
    assert_eq!(
        sync_local_quota(active, || None).unwrap(),
        Import::AccessLost
    );
    let other = if desktop == "a" { "b" } else { "a" };
    for stale in [desktop, other] {
        assert_eq!(
            sync_local_quota(active, || report(stale, 40)).unwrap(),
            Import::IdentityPending
        );
    }
    if stage == "a" {
        // The second login updates both files while the first fetch is in flight.
        assert_eq!(
            sync_local_quota(active, || {
                login("b", "b");
                report("a", 11)
            })
            .unwrap(),
            Import::IdentityPending
        );
        login("a", "a");
    } else {
        // Reject the other account when both files agree, and any unpaired
        // report when the local files disagree.
        let rejected = if email == scope { other } else { "c" };
        assert_eq!(
            sync_local_quota(active, || report(rejected, 1)).unwrap(),
            Import::IdentityPending
        );
    }
    assert_eq!(db.list_agy_accounts().unwrap(), accounts);
    assert_eq!(
        sync_local_quota(active, || report(desktop, age)).unwrap(),
        Import::Updated
    );
    let after = db.list_agy_accounts().unwrap();
    let current = after.iter().find(|a| a.is_active).unwrap();
    assert_eq!(
        current.id,
        if desktop == "a" {
            "primary"
        } else {
            "secondary"
        }
    );
    assert_eq!(
        current.quotas[0].remaining_percent,
        if desktop == "a" { 95. } else { 15. }
    );
    let frozen = after.iter().find(|a| !a.is_active).unwrap();
    let mut previous = accounts.iter().find(|a| a.id == frozen.id).unwrap().clone();
    previous.is_active = false;
    assert_eq!(frozen, &previous);
    let recheck = db.reconcile_agy_identity(&identity, None).unwrap();
    assert!(!recheck.switched);
    assert_eq!(recheck.active_account_id, current.id);
    assert_eq!(
        db.load_quota_cache(ToolKind::Antigravity).unwrap(),
        current.quotas
    );
}
