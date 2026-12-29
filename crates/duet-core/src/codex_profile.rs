//! Account-level totals from Codex app-server. No session or pricing data lives here.
use std::collections::BTreeMap;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSummary {
    pub lifetime_tokens: Option<u64>,
    pub peak_daily_tokens: Option<u64>,
    pub current_streak_days: Option<u64>,
    pub longest_streak_days: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexProfile {
    pub fetched_at: DateTime<Utc>,
    pub days: BTreeMap<String, u64>,
    pub summary: ProfileSummary,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ProfileCache {
    pub next_attempt: Option<DateTime<Utc>>,
    pub profile: Option<CodexProfile>,
    #[serde(default)]
    pub last_read_failed: bool,
}

impl ProfileCache {
    pub(crate) fn record(&mut self, result: anyhow::Result<CodexProfile>, now: DateTime<Utc>) {
        // Unsupported CLI versions and temporary failures must not invalidate
        // quota windows, erase a good profile or cause a retry on every file event.
        let interval = crate::settings::IDLE_REFRESH_INTERVAL_SECS as i64;
        self.last_read_failed = result.is_err();
        let wait = match result {
            Ok(profile) => {
                self.profile = Some(profile);
                interval
            }
            Err(e) => interval.max(crate::quota_sync::retry_after_seconds(&e.to_string())),
        };
        self.next_attempt = Some(now + Duration::seconds(wait));
    }
}

impl CodexProfile {
    pub(crate) fn parse(
        value: serde_json::Value,
        fetched_at: DateTime<Utc>,
    ) -> anyhow::Result<Self> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Bucket {
            start_date: NaiveDate,
            tokens: u64,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Response {
            daily_usage_buckets: Vec<Bucket>,
            summary: Option<ProfileSummary>,
        }
        let response: Response = serde_json::from_value(value)?;
        let mut days = BTreeMap::new();
        for bucket in response.daily_usage_buckets {
            let old = days.insert(bucket.start_date.to_string(), bucket.tokens);
            anyhow::ensure!(
                old.is_none() || old == Some(bucket.tokens),
                "conflicting Codex usage buckets"
            );
        }
        anyhow::ensure!(!days.is_empty(), "empty Codex usage history");
        Ok(Self {
            fetched_at,
            days,
            summary: response.summary.unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::DuetDb;
    use serde_json::json;

    #[test]
    fn caches_are_scoped_and_failures_preserve_official_totals() {
        let tmp = tempfile::tempdir().unwrap();
        let db = DuetDb::open(&tmp.path().join("usage.db")).unwrap();
        let now = Utc::now();
        let mut cache = ProfileCache::default();
        cache.record(
            CodexProfile::parse(
                json!({
                    "dailyUsageBuckets": [{"startDate": "2026-12-16", "tokens": 32110880}],
                    "summary":{"lifetimeTokens": 6170000000_u64, "peakDailyTokens": 33000000}
                }),
                now,
            ),
            now,
        );
        let good = cache.profile.clone().unwrap();
        assert_eq!(good.summary.lifetime_tokens, Some(6170000000));
        for bad in [
            json!({}),
            json!({"dailyUsageBuckets":[]}),
            json!({"dailyUsageBuckets":[{"startDate":"2026-12-16","tokens":-1}]}),
            json!({"dailyUsageBuckets":[{"startDate":"2026-12-16","tokens":4},{"startDate":"2026-12-16","tokens":9}]}),
        ] {
            cache.record(CodexProfile::parse(bad, now), now);
            assert_eq!(cache.profile.as_ref(), Some(&good));
            assert!(cache.last_read_failed);
        }
        cache.record(
            Err(crate::quota_sync::limited_error("429 Retry-After: 4900")),
            now,
        );
        db.save_codex_profile("a", &cache).unwrap();
        let saved = db.load_codex_profile("a").unwrap();
        assert_eq!(saved.next_attempt, Some(now + Duration::seconds(4900)));
        assert!(saved.last_read_failed);
        cache.record(Ok(good.clone()), now + Duration::seconds(4900));
        assert!(!cache.last_read_failed);
        let old: ProfileCache =
            serde_json::from_value(json!({"next_attempt":null,"profile":null})).unwrap();
        assert_eq!(old, ProfileCache::default());
        assert_eq!(saved.profile, Some(good));
        assert_eq!(db.load_codex_profile("b").unwrap(), ProfileCache::default());
    }
}
