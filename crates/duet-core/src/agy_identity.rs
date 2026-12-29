use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

use crate::paths::home_dir;

const STORAGE_FILE: &str = "app_storage.json";
const SCOPE_FILE: &str = "credential-user-scope";

#[derive(Deserialize)]
struct AppStorage {
    #[serde(rename = "agy.onboarding.lastLoginUsername")]
    last_login_username: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgyLocalIdentity {
    pub email: Option<String>,
    pub user_scope: Option<String>,
}

pub fn agy_identity_dir() -> PathBuf {
    home_dir().join("Library/Application Support/Antigravity")
}

pub fn identity_file_stamps(dir: &Path) -> [Option<(SystemTime, u64)>; 2] {
    [STORAGE_FILE, SCOPE_FILE].map(|name| {
        let meta = fs::symlink_metadata(dir.join(name)).ok()?;
        meta.is_file()
            .then_some((meta.modified().ok()?, meta.len()))
    })
}

impl AgyLocalIdentity {
    pub fn read(dir: &Path) -> Self {
        let email = read_identity_file(&dir.join(STORAGE_FILE))
            .and_then(|text| serde_json::from_str::<AppStorage>(&text).ok())
            .and_then(|storage| storage.last_login_username);
        let user_scope = read_identity_file(&dir.join(SCOPE_FILE));
        Self { email, user_scope }.normalized()
    }

    pub fn normalized(&self) -> Self {
        Self {
            email: nonempty(self.email.as_deref()).map(str::to_lowercase),
            user_scope: nonempty(self.user_scope.as_deref()).map(str::to_owned),
        }
    }

    pub fn is_valid(&self) -> bool {
        nonempty(self.email.as_deref()).is_some() || nonempty(self.user_scope.as_deref()).is_some()
    }

    pub fn matches_email(&self, other: &Self) -> bool {
        nonempty(self.email.as_deref())
            .zip(nonempty(other.email.as_deref()))
            .is_some_and(|(a, b)| a.to_lowercase() == b.to_lowercase())
    }

    pub fn matches_scope(&self, other: &Self) -> bool {
        nonempty(self.user_scope.as_deref())
            .zip(nonempty(other.user_scope.as_deref()))
            .is_some_and(|(a, b)| a == b)
    }

    pub(crate) fn agrees_with(&self, binding: &Self) -> bool {
        let matches = self.matches_email(binding) || self.matches_scope(binding);
        let email_conflicts =
            self.email.is_some() && binding.email.is_some() && !self.matches_email(binding);
        let scope_conflicts = self.user_scope.is_some()
            && binding.user_scope.is_some()
            && !self.matches_scope(binding);
        (matches && !email_conflicts && !scope_conflicts)
            || (!self.is_valid() && !binding.is_valid())
    }
}

fn nonempty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn read_identity_file(path: &Path) -> Option<String> {
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    fs::read_to_string(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_exact_top_level_key_and_trims_both_fields() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(STORAGE_FILE),
            r#"{"agy.onboarding.lastLoginUsername":" Alice@Example.COM  ","unrelated":"ignored"}"#,
        )
        .unwrap();
        fs::write(dir.path().join(SCOPE_FILE), " 12345678901234567\n").unwrap();

        let identity = AgyLocalIdentity::read(dir.path());
        assert_eq!(identity.email.as_deref(), Some("alice@example.com"));
        assert_eq!(identity.user_scope.as_deref(), Some("12345678901234567"));
        assert!(identity.is_valid());
    }

    #[test]
    fn accepts_one_field_and_ignores_missing_malformed_or_blank_fields() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!AgyLocalIdentity::read(dir.path()).is_valid());

        fs::write(dir.path().join(STORAGE_FILE), "{ malformed").unwrap();
        fs::write(dir.path().join(SCOPE_FILE), "scope-only\n").unwrap();
        let identity = AgyLocalIdentity::read(dir.path());
        assert_eq!(identity.email, None);
        assert_eq!(identity.user_scope.as_deref(), Some("scope-only"));
        assert!(identity.is_valid());

        fs::write(
            dir.path().join(STORAGE_FILE),
            r#"{"agy.onboarding.lastLoginUsername":" a@example.com "}"#,
        )
        .unwrap();
        fs::write(dir.path().join(SCOPE_FILE), " \n").unwrap();
        let identity = AgyLocalIdentity::read(dir.path());
        assert_eq!(identity.email.as_deref(), Some("a@example.com"));
        assert_eq!(identity.user_scope, None);

        fs::write(
            dir.path().join(STORAGE_FILE),
            r#"{"agy":{"onboarding":{"lastLoginUsername":"wrong@example.com"}}}"#,
        )
        .unwrap();
        assert!(!AgyLocalIdentity::read(dir.path()).is_valid());
    }

    #[test]
    fn matches_email_case_insensitively_and_scope_exactly() {
        let binding = AgyLocalIdentity {
            email: Some(" A@EXAMPLE.COM ".into()),
            user_scope: Some("Scope".into()),
        };
        let identity = AgyLocalIdentity {
            email: Some("a@example.com".into()),
            user_scope: Some("scope".into()),
        };
        assert!(identity.matches_email(&binding));
        assert!(!identity.matches_scope(&binding));
        assert!(!identity.agrees_with(&binding));
        assert!(!AgyLocalIdentity::default().matches_email(&AgyLocalIdentity::default()));
    }
}
