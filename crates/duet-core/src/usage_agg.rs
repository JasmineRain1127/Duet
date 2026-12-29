use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Duration, Local, NaiveDate, Utc};

use crate::codex_profile::{CodexProfile, ProfileSummary};
use crate::models::{
    DailyModelUsage, DailyToolUsage, ModelUsageRow, ToolKind, UsageRecord, UsageSummary,
};
use crate::pricing::{current_catalog, nanos_to_usd, CostNanos, ModelPricing, PriceCatalog};

const ACTIVITY_DAYS: i64 = 365;

/// Keep both day boundaries, so switching the report timezone needs no log scan.
pub(crate) fn group_usage(records: impl IntoIterator<Item = UsageRecord>) -> Vec<UsageRecord> {
    let mut groups = HashMap::new();
    for rec in records {
        let key = (
            rec.tool,
            rec.date.clone(),
            rec.utc_date.clone(),
            rec.model.clone(),
            rec.pricing_tier.clone(),
        );
        groups
            .entry(key)
            .and_modify(|agg: &mut UsageRecord| {
                agg.input = agg.input.saturating_add(rec.input);
                agg.cached_input = agg.cached_input.saturating_add(rec.cached_input);
                agg.output = agg.output.saturating_add(rec.output);
                agg.reasoning = agg.reasoning.saturating_add(rec.reasoning);
                agg.total = agg.total.saturating_add(rec.total);
            })
            .or_insert(rec);
    }
    groups.into_values().collect()
}

/// Groups Antigravity effort suffixes and known model revisions under their base names.
pub fn normalize_model_name(tool: ToolKind, raw: &str) -> String {
    normalize_and_price_model(tool, raw, &current_catalog())
        .0
        .to_owned()
}

fn normalize_and_price_model<'a>(
    tool: ToolKind,
    raw: &'a str,
    catalog: &'a PriceCatalog,
) -> (&'a str, Option<ModelPricing>) {
    let trimmed = raw.trim();
    let base = if tool == ToolKind::Antigravity {
        strip_agy_effort(trimmed)
    } else {
        trimmed
    };
    catalog
        .resolve(base)
        .map_or((base, None), |(canonical, pricing)| {
            (canonical, Some(pricing))
        })
}

fn strip_agy_effort(trimmed: &str) -> &str {
    if trimmed.is_empty() {
        return trimmed;
    }

    let mut base = trimmed;
    const EFFORT_SUFFIXES: &[&str] = &["-xhigh", "-high", "-medium", "-low", "-minimal", "-max"];
    for suffix in EFFORT_SUFFIXES {
        if let Some(stripped) = strip_suffix_ignore_ascii_case(base, suffix) {
            if !stripped.is_empty() {
                base = stripped;
                break;
            }
        }
    }
    if let Some(stripped) = strip_suffix_ignore_ascii_case(base, "-tiered") {
        if !stripped.is_empty() {
            base = stripped;
        }
    }
    base
}

fn strip_suffix_ignore_ascii_case<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    if s.len() < suffix.len() {
        return None;
    }
    let split = s.len() - suffix.len();
    if s.is_char_boundary(split) && s[split..].eq_ignore_ascii_case(suffix) {
        Some(&s[..split])
    } else {
        None
    }
}

#[derive(Default)]
struct DailyCosts<'a> {
    codex: u128,
    agy: u128,
    models: HashMap<(ToolKind, &'a str), (u64, Option<u128>)>,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInfo {
    pub fetched_at: DateTime<Utc>,
    pub first_date: String,
    pub through: String,
    pub summary: ProfileSummary,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    pub total_tokens: u64,
    pub local_tokens: u64,
    pub codex_profile: Option<ProfileInfo>,
    pub unpriced_tokens: u64,
    pub total_cost_usd: f64,
    pub by_model: Vec<ModelUsageRow>,
    /// Only active dates are returned for arbitrary ranges.
    pub daily: Vec<DailyToolUsage>,
    /// The regular snapshot already includes the local calendar.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub utc_calendar: Vec<DailyToolUsage>,
}

/// Local calendar dates, inclusive. A custom range can reach further back than
/// the activity heat map, without allocating an entry for every empty day.
pub fn usage_report(
    records: &[UsageRecord],
    tool: Option<ToolKind>,
    from: NaiveDate,
    to: NaiveDate,
) -> anyhow::Result<UsageReport> {
    report_for_dates(records, tool, from, to, None)
}

/// The optional UTC calendar ends on the current UTC date, independently of
/// the selected range. The tray and local dashboard keep their local dates.
pub fn report_for_dates(
    records: &[UsageRecord],
    tool: Option<ToolKind>,
    from: NaiveDate,
    to: NaiveDate,
    utc_today: Option<NaiveDate>,
) -> anyhow::Result<UsageReport> {
    report_with_profile(records, tool, from, to, utc_today, None)
}

pub fn report_with_profile(
    records: &[UsageRecord],
    tool: Option<ToolKind>,
    from: NaiveDate,
    to: NaiveDate,
    utc_today: Option<NaiveDate>,
    profile: Option<&CodexProfile>,
) -> anyhow::Result<UsageReport> {
    anyhow::ensure!(from <= to, "开始日期不能晚于结束日期");
    let profile = profile.filter(|_| tool != Some(ToolKind::Antigravity));
    let filtered = records
        .iter()
        .filter(|r| tool.is_none_or(|tool| r.tool == tool));
    let catalog = current_catalog();
    let Some(today) = utc_today else {
        // Local mode uses exact local rollout timestamps only. Never overlay UTC official buckets.
        return Ok(aggregate(filtered, from, to, false, &catalog, None));
    };
    let utc: Vec<_> = filtered
        .cloned()
        .map(|mut row| {
            if !row.utc_date.is_empty() {
                row.date = std::mem::take(&mut row.utc_date);
            }
            row
        })
        .collect();
    let mut report = aggregate(utc.iter(), from, to, false, &catalog, profile);
    report.utc_calendar = aggregate(utc.iter(), today, today, true, &catalog, profile).daily;
    Ok(report)
}

/// Builds a 365-day local activity calendar and trailing 30-day summaries.
pub fn summarize_records(records: &[UsageRecord], now: DateTime<Utc>) -> UsageSummary {
    summarize(records.iter(), now, None)
}

pub fn reprice_snapshot(snapshot: &mut crate::DashboardSnapshot) {
    let records = snapshot.combined_usage.history.clone();
    let now = Utc::now();
    let cache = snapshot.combined_usage.codex_profile.take();
    // Dashboard & tray summaries use local dates; keep the cached UTC profile strictly for UTC mode.
    snapshot.codex_usage = summarize(
        records.iter().filter(|r| r.tool == ToolKind::Codex),
        now,
        None,
    );
    snapshot.agy_usage = summarize(
        records.iter().filter(|r| r.tool == ToolKind::Antigravity),
        now,
        None,
    );
    snapshot.combined_usage = summarize(records.iter(), now, None);
    snapshot.combined_usage.codex_profile = cache;
    snapshot.combined_usage.history = records;
}

fn summarize<'a>(
    records: impl Iterator<Item = &'a UsageRecord>,
    now: DateTime<Utc>,
    profile: Option<&CodexProfile>,
) -> UsageSummary {
    let today = now.with_timezone(&Local).date_naive();
    let report = aggregate(
        records,
        today - Duration::days(29),
        today,
        true,
        &current_catalog(),
        profile,
    );
    let last = report
        .daily
        .last()
        .expect("activity calendar includes today");
    let week = &report.daily[report.daily.len() - 7..];
    UsageSummary {
        today_tokens: last.total_tokens,
        today_cost_usd: last.total_cost_usd,
        seven_day_tokens: week
            .iter()
            .fold(0_u64, |n, d| n.saturating_add(d.total_tokens)),
        seven_day_cost_usd: nanos_to_usd(
            week.iter()
                .map(|d| (d.total_cost_usd * 1e9).round() as u128)
                .sum(),
        ),
        thirty_day_tokens: report.total_tokens,
        thirty_day_cost_usd: report.total_cost_usd,
        unpriced_tokens_30d: report.unpriced_tokens,
        daily: report.daily,
        by_model: report.by_model,
        ..Default::default()
    }
}

fn aggregate<'a>(
    records: impl Iterator<Item = &'a UsageRecord>,
    from: NaiveDate,
    to: NaiveDate,
    include_calendar: bool,
    catalog: &PriceCatalog,
    profile: Option<&CodexProfile>,
) -> UsageReport {
    let mut daily_map = BTreeMap::new();
    let first = if include_calendar {
        for offset in 0..ACTIVITY_DAYS {
            daily_map.insert(
                (to - Duration::days(offset)).to_string(),
                (DailyToolUsage::default(), DailyCosts::default()),
            );
        }
        to - Duration::days(ACTIVITY_DAYS - 1)
    } else {
        from
    }
    .to_string();
    let from = from.to_string();
    let to = to.to_string();
    let mut local_tokens = 0_u64;
    let mut total_cost = 0;
    let mut unpriced_tokens = 0_u64;
    let mut model_map = HashMap::new();
    for rec in records {
        if rec.date < first || rec.date > to {
            continue;
        }
        let (day, daily_cost) = daily_map.entry(rec.date.clone()).or_default();
        let (normalized_model, pricing) = normalize_and_price_model(rec.tool, &rec.model, catalog);
        let cost = pricing.map(|pricing| {
            pricing.cost_for_tier(rec.input, rec.cached_input, rec.output, &rec.pricing_tier)
        });
        let day_cost = cost.map_or(0, CostNanos::total);
        day.local_tokens = day.local_tokens.saturating_add(rec.total);
        match rec.tool {
            ToolKind::Codex => {
                day.codex_tokens = day.codex_tokens.saturating_add(rec.total);
                daily_cost.codex += day_cost;
            }
            ToolKind::Antigravity => {
                day.agy_tokens = day.agy_tokens.saturating_add(rec.total);
                daily_cost.agy += day_cost;
            }
        }

        if cost.is_none() {
            day.unpriced_tokens = day.unpriced_tokens.saturating_add(rec.total);
        }
        if rec.date < from {
            continue;
        }
        // Keep calendar snapshots small. The range report already has the right
        // day boundary, normalized name and price, so hover needs no extra IPC.
        if !include_calendar {
            let (tokens, nanos) = daily_cost
                .models
                .entry((rec.tool, normalized_model))
                .or_default();
            *tokens = tokens.saturating_add(rec.total);
            if cost.is_some() {
                *nanos.get_or_insert(0) += day_cost;
            }
        }
        local_tokens = local_tokens.saturating_add(rec.total);
        total_cost += day_cost;
        let (entry, model_cost) = model_map
            .entry((rec.tool, normalized_model))
            .or_insert_with(|| {
                (
                    ModelUsageRow {
                        tool: rec.tool,
                        model: normalized_model.to_owned(),
                        input: 0,
                        cached_input: 0,
                        output: 0,
                        reasoning: 0,
                        total: 0,
                        estimated_cost_usd: None,
                        input_cost_usd: None,
                        cached_input_cost_usd: None,
                        output_cost_usd: None,
                        pricing,
                        online_price: catalog.contains(normalized_model),
                    },
                    CostNanos::default(),
                )
            });
        entry.input = entry.input.saturating_add(rec.input);
        entry.cached_input = entry.cached_input.saturating_add(rec.cached_input);
        entry.output = entry.output.saturating_add(rec.output);
        entry.reasoning = entry.reasoning.saturating_add(rec.reasoning);
        entry.total = entry.total.saturating_add(rec.total);
        if let Some(cost) = cost {
            model_cost.add(cost);
        } else {
            unpriced_tokens = unpriced_tokens.saturating_add(rec.total);
        }
    }

    // The official calendar is sparse. Interior gaps are inactive days, not
    // permission to count a local request again on a different date. Outside
    // the covered interval (often today), retain the local estimate.
    let codex_profile = profile.and_then(|p| {
        let first_date = p.days.first_key_value()?.0.clone();
        let through = p.days.last_key_value()?.0.clone();
        for (date, _) in p.days.range(first..=to) {
            daily_map.entry(date.clone()).or_default();
        }
        for (date, (day, _)) in daily_map.range_mut(first_date.clone()..=through.clone()) {
            day.codex_tokens = p.days.get(date).copied().unwrap_or(0);
            day.codex_official = true;
        }
        Some(ProfileInfo {
            fetched_at: p.fetched_at,
            first_date,
            through,
            summary: p.summary.clone(),
        })
    });
    let mut total_tokens = 0_u64;
    let daily = daily_map
        .into_iter()
        .map(|(date, (mut day, cost))| {
            day.total_tokens = day.codex_tokens.saturating_add(day.agy_tokens);
            if date >= from {
                total_tokens = total_tokens.saturating_add(day.total_tokens);
            }
            day.date = date;
            let total = cost.codex + cost.agy;
            day.codex_cost_usd = nanos_to_usd(cost.codex);
            day.agy_cost_usd = nanos_to_usd(cost.agy);
            day.total_cost_usd = nanos_to_usd(total);
            day.models = cost
                .models
                .into_iter()
                .map(|((tool, model), (total, nanos))| DailyModelUsage {
                    tool,
                    model: model.to_owned(),
                    total,
                    estimated_cost_usd: nanos.map(nanos_to_usd),
                })
                .collect();
            day.models.sort_unstable_by(|a, b| {
                a.model
                    .cmp(&b.model)
                    .then_with(|| a.tool.as_str().cmp(b.tool.as_str()))
            });
            day
        })
        .collect();

    let mut by_model: Vec<ModelUsageRow> = model_map
        .into_values()
        .map(|(mut row, cost)| {
            if row.pricing.is_some() {
                row.input_cost_usd = Some(nanos_to_usd(cost.input));
                row.cached_input_cost_usd = Some(nanos_to_usd(cost.cached_input));
                row.output_cost_usd = Some(nanos_to_usd(cost.output));
                row.estimated_cost_usd = Some(nanos_to_usd(cost.total()));
            }
            row
        })
        .collect();
    by_model.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.model.cmp(&b.model)));

    UsageReport {
        total_tokens,
        local_tokens,
        codex_profile,
        total_cost_usd: nanos_to_usd(total_cost),
        unpriced_tokens,
        daily,
        by_model,
        utc_calendar: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn snapshot_and_repricing_use_the_same_account_as_the_chart() {
        use crate::codex_profile::ProfileCache;
        use std::sync::Arc;

        let today = Local::now().date_naive();
        let day = today - Duration::days(1);
        let row = |tool, model: &str, total| UsageRecord {
            date: day.to_string(),
            utc_date: day.to_string(),
            tool,
            model: model.into(),
            pricing_tier: String::new(),
            input: total,
            cached_input: 0,
            output: 0,
            reasoning: 0,
            total,
        };
        let history = Arc::new(vec![
            row(ToolKind::Codex, "gpt-6.3-astra", 82_175_491),
            row(ToolKind::Codex, "codex-auto-review", 2_545_632),
            row(ToolKind::Antigravity, "unknown", 123),
        ]);
        let mut snap = crate::DashboardSnapshot {
            quotas: vec![],
            agy_accounts: vec![],
            active_agy_account_id: String::new(),
            codex_account: None,
            codex_usage: Default::default(),
            agy_usage: Default::default(),
            combined_usage: UsageSummary {
                history: history.clone(),
                ..Default::default()
            },
            warnings: vec![],
            refreshed_at: Utc::now(),
            quota_updated_at: None,
        };
        reprice_snapshot(&mut snap);
        let local = snap.codex_usage.clone();
        assert_eq!(local.seven_day_tokens, 84_721_123);
        let cache = Arc::new(ProfileCache {
            profile: Some(CodexProfile {
                fetched_at: Utc::now(),
                days: [(day.to_string(), 276_597_357)].into_iter().collect(),
                summary: Default::default(),
            }),
            ..Default::default()
        });
        snap.combined_usage.codex_profile = Some(cache.clone());
        for _ in 0..2 {
            reprice_snapshot(&mut snap);
            let local_report =
                report_with_profile(&history, None, day, today, None, cache.profile.as_ref())
                    .unwrap();
            // Local mode strictly matches local rollout totals; UTC profile is NOT overlaid.
            assert_eq!(snap.codex_usage.seven_day_tokens, 84_721_123);
            assert_eq!(snap.combined_usage.seven_day_tokens, 84_721_246);
            assert_eq!(local_report.total_tokens, 84_721_246);
            assert_eq!(local_report.local_tokens, 84_721_246);
            assert!(local_report.codex_profile.is_none());
            assert_eq!(snap.combined_usage.codex_profile.as_ref(), Some(&cache));
            assert_eq!(
                snap.codex_usage.seven_day_cost_usd,
                local.seven_day_cost_usd
            );
            assert_eq!(snap.codex_usage.by_model, local.by_model);
            let calendar = &snap.codex_usage.daily[363];
            assert!(!calendar.codex_official);
            assert_eq!(calendar.total_tokens, 84_721_123);
            assert_eq!(calendar.local_tokens, 84_721_123);
            assert!(!snap.codex_usage.daily[364].codex_official);
            assert!(!snap.agy_usage.daily[363].codex_official);
            assert_eq!(snap.agy_usage.seven_day_tokens, 123);

            // UTC mode DOES overlay CodexProfile onto matching UTC dates.
            let utc_report =
                report_with_profile(&history, None, day, today, Some(today), cache.profile.as_ref())
                    .unwrap();
            assert_eq!(utc_report.total_tokens, 276_597_480);
            assert_eq!(utc_report.local_tokens, 84_721_246);
            assert!(utc_report.codex_profile.is_some());
            assert!(utc_report.utc_calendar[363].codex_official);
            assert_eq!(utc_report.utc_calendar[363].total_tokens, 276_597_480);
        }
        snap.combined_usage.codex_profile = None;
        reprice_snapshot(&mut snap);
        assert_eq!(snap.codex_usage, local);
    }

    #[test]
    fn profile_replaces_codex_only_and_keeps_local_pricing_and_official_dates() {
        let day = |d| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let profile = CodexProfile::parse(
            serde_json::json!({
                "dailyUsageBuckets": [
                    {"startDate":"2026-12-16","tokens":32110880},
                    {"startDate":"2026-12-17","tokens":38516982}
                ]
            }),
            Utc::now(),
        )
        .unwrap();
        let row = |tool, model: &str, total| UsageRecord {
            date: day(17).to_string(),
            utc_date: day(16).to_string(),
            tool,
            model: model.into(),
            pricing_tier: String::new(),
            input: total,
            cached_input: 0,
            output: 0,
            reasoning: 0,
            total,
        };
        let records = [
            row(ToolKind::Codex, "gpt-5.4", 47_797_972),
            row(ToolKind::Antigravity, "unknown", 43_982_469),
        ];
        let read = |tool, a, b, utc| {
            report_with_profile(&records, tool, day(a), day(b), utc, Some(&profile)).unwrap()
        };
        let codex = Some(ToolKind::Codex);
        // Local mode never overlays UTC CodexProfile
        let local_only = read(codex, 16, 16, None);
        assert_eq!((local_only.total_tokens, local_only.local_tokens), (0, 0));
        assert!(local_only.codex_profile.is_none());
        let both_local = read(None, 17, 17, None);
        assert_eq!(
            (both_local.total_tokens, both_local.local_tokens),
            (91_780_441, 91_780_441)
        );
        assert!(both_local.codex_profile.is_none());
        let local = usage_report(&records, None, day(17), day(17)).unwrap();
        assert_eq!(both_local.by_model, local.by_model);
        assert_eq!(both_local.total_cost_usd, local.total_cost_usd);
        let agy = read(Some(ToolKind::Antigravity), 16, 17, None);
        assert_eq!(agy.total_tokens, 43_982_469);
        assert!(agy.codex_profile.is_none());
        // UTC mode overlays official buckets cleanly on UTC dates
        let utc = read(codex, 16, 17, Some(day(17)));
        assert_eq!(utc.total_tokens, 32_110_880 + 38_516_982);
        assert_eq!(utc.utc_calendar[363].local_tokens, 47_797_972);
        assert_eq!(utc.utc_calendar[364].total_tokens, 38_516_982);
        assert_eq!(utc.utc_calendar[364].local_tokens, 0);
        let utc_both = read(None, 16, 16, Some(day(17)));
        assert_eq!(
            (utc_both.total_tokens, utc_both.local_tokens),
            (32_110_880 + 43_982_469, 91_780_441)
        );
        assert_eq!(utc_both.unpriced_tokens, 43_982_469);
    }

    #[test]
    fn sparse_official_history_does_not_double_count_and_latest_day_replaces_estimate() {
        let end = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let start = end - Duration::days(6);
        let mut profile = CodexProfile {
            fetched_at: Utc::now(),
            days: [
                ("2026-11-01".into(), 999),
                ("2026-12-13".into(), 60),
                ("2026-12-18".into(), 80),
            ]
            .into_iter()
            .collect(),
            summary: Default::default(),
        };
        let rows = [16, 18, 19].map(|d| UsageRecord {
            date: format!("2026-12-{d}"),
            utc_date: format!("2026-12-{d}"),
            tool: ToolKind::Codex,
            model: "unknown".into(),
            pricing_tier: String::new(),
            input: 12,
            cached_input: 0,
            output: 0,
            reasoning: 0,
            total: 12,
        });
        let read_utc = |p: &CodexProfile| {
            report_with_profile(&rows, None, start, end, Some(end), Some(p)).unwrap()
        };
        let interim = read_utc(&profile);
        assert_eq!(interim.total_tokens, 60 + 80 + 12);
        assert_eq!(interim.daily[1].total_tokens, 0);
        assert!(!interim.daily.last().unwrap().codex_official);
        profile.days.insert(end.to_string(), 45);
        let updated = read_utc(&profile);
        assert_eq!(updated.total_tokens, 60 + 80 + 45);
        assert_eq!(updated.local_tokens, 36);
        assert!(updated.daily.last().unwrap().codex_official);
        let now = Local
            .with_ymd_and_hms(2026, 12, 19, 12, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        let summary = summarize(rows.iter(), now, None);
        assert_eq!(
            (
                summary.today_tokens,
                summary.seven_day_tokens,
                summary.thirty_day_tokens
            ),
            (12, 36, 36)
        );
    }

    #[test]
    fn both_calendars_reconcile_dates_models_and_prices_across_midnight() {
        let row = |utc_date: &str, model: &str, input| UsageRecord {
            date: "2026-12-17".into(),
            utc_date: utc_date.into(),
            tool: ToolKind::Codex,
            model: model.into(),
            pricing_tier: String::new(),
            input,
            cached_input: 0,
            output: 0,
            reasoning: 0,
            total: input,
        };
        let records = group_usage([
            row("2026-12-16", "gpt-5.4", 1_000_000),
            row("2026-12-17", "gpt-5.4", 2_000_000),
            row("2026-12-17", "codex-auto-review", 77),
        ]);
        let date = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        let local = usage_report(&records, None, date, date).unwrap();
        assert_eq!((local.total_tokens, local.total_cost_usd), (3_000_077, 7.5));
        let utc = report_for_dates(&records, None, date, date, Some(date)).unwrap();
        assert_eq!((utc.total_tokens, utc.total_cost_usd), (2_000_077, 5.0));
        assert_eq!(utc.unpriced_tokens, 77);
        assert_eq!(utc.utc_calendar.len(), 365);
        assert_eq!(utc.utc_calendar[363].total_tokens, 1_000_000);
        assert_eq!(utc.utc_calendar[364].total_tokens, utc.total_tokens);
        assert_eq!(utc.utc_calendar[364].total_cost_usd, utc.total_cost_usd);
        assert_eq!(utc.by_model[0].estimated_cost_usd, Some(5.0));
        assert_eq!(utc.daily[0].models.len(), 2);
        assert_eq!(utc.daily[0].models[1].total, 2_000_000);
        assert_eq!(local.daily[0].models[1].total, 3_000_000);
        assert!(utc.utc_calendar.iter().all(|day| day.models.is_empty()));
    }

    #[test]
    fn summarizes_and_combines_both_tools() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 1, 12, 0, 0)
            .single()
            .unwrap()
            .with_timezone(&Utc);
        let d0 = now.with_timezone(&Local).date_naive();
        let d_today = d0.format("%Y-%m-%d").to_string();
        let d_6 = (d0 - Duration::days(6)).format("%Y-%m-%d").to_string();
        let d_20 = (d0 - Duration::days(20)).format("%Y-%m-%d").to_string();
        let d_40 = (d0 - Duration::days(40)).format("%Y-%m-%d").to_string();

        let records = vec![
            UsageRecord {
                utc_date: String::new(),
                date: d_today.clone(),
                tool: ToolKind::Codex,
                model: "gpt-5.4".into(),
                pricing_tier: String::new(),
                input: 100,
                cached_input: 20,
                output: 30,
                reasoning: 10,
                total: 130,
            },
            UsageRecord {
                utc_date: String::new(),
                date: d_today,
                tool: ToolKind::Antigravity,
                model: "gemini-4-neon-xhigh".into(),
                pricing_tier: String::new(),
                input: 200,
                cached_input: 50,
                output: 40,
                reasoning: 0,
                total: 240,
            },
            UsageRecord {
                utc_date: String::new(),
                date: d_6,
                tool: ToolKind::Codex,
                model: "gpt-5.4".into(),
                pricing_tier: String::new(),
                input: 50,
                cached_input: 0,
                output: 50,
                reasoning: 0,
                total: 100,
            },
            UsageRecord {
                utc_date: String::new(),
                date: d_20,
                tool: ToolKind::Antigravity,
                model: "claude-opus-5-5-high".into(),
                pricing_tier: String::new(),
                input: 400,
                cached_input: 0,
                output: 100,
                reasoning: 0,
                total: 500,
            },
            UsageRecord {
                utc_date: String::new(),
                date: d_40.clone(),
                tool: ToolKind::Codex,
                model: "old".into(),
                pricing_tier: String::new(),
                input: 999,
                cached_input: 0,
                output: 1,
                reasoning: 0,
                total: 1000,
            },
        ];

        let summary = summarize_records(&records, now);
        assert_eq!(summary.today_tokens, 370);
        assert_eq!(summary.seven_day_tokens, 470);
        assert_eq!(summary.thirty_day_tokens, 970);
        assert_eq!(summary.unpriced_tokens_30d, 0);
        let old_day = summary.daily.iter().find(|day| day.date == d_40).unwrap();
        assert_eq!(old_day.total_tokens, 1000);
        assert_eq!(old_day.total_cost_usd, 0.0);
        assert_eq!(summary.by_model.len(), 3);
        assert_eq!(summary.by_model[0].model, "claude-opus-5-5");
        assert_eq!(summary.by_model[0].total, 500);
        assert_eq!(summary.by_model[1].model, "gemini-4-neon");
        assert_eq!(summary.by_model[1].total, 240);
        assert_eq!(summary.by_model[2].model, "gpt-5.4");
        assert_eq!(summary.by_model[2].total, 230);
    }

    #[test]
    fn merges_agy_effort_and_tiered_suffixes_into_base_model() {
        assert_eq!(
            normalize_model_name(ToolKind::Antigravity, "gemini-4-neon-xhigh"),
            "gemini-4-neon"
        );
        assert_eq!(
            normalize_model_name(ToolKind::Antigravity, "gemini-4-neon-high"),
            "gemini-4-neon"
        );
        assert_eq!(
            normalize_model_name(ToolKind::Antigravity, "gemini-4-hydrogen-tiered-high"),
            "gemini-4-hydrogen"
        );
        assert_eq!(
            normalize_model_name(ToolKind::Antigravity, "gemini-4-hydrogen-medium"),
            "gemini-4-hydrogen"
        );
        assert_eq!(
            normalize_model_name(ToolKind::Antigravity, "claude-opus-5-5-high"),
            "claude-opus-5-5"
        );
        assert_eq!(
            normalize_model_name(ToolKind::Antigravity, "gemini-pro-orchestrator-neon"),
            "gemini-pro-orchestrator-neon"
        );
        assert_eq!(normalize_model_name(ToolKind::Codex, "gpt-5.4"), "gpt-5.4");
    }

    #[test]
    fn reconciles_daily_and_model_costs_and_preserves_unpriced_usage() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 1, 12, 0, 0)
            .unwrap()
            .to_utc();
        let today = now.with_timezone(&Local).date_naive();
        let record =
            |days, tool, model: &str, input, cached_input, output, reasoning| UsageRecord {
                utc_date: String::new(),
                date: (today - Duration::days(days)).to_string(),
                tool,
                model: model.into(),
                pricing_tier: String::new(),
                input,
                cached_input,
                output,
                reasoning,
                total: input + output,
            };
        let records = [
            record(
                0,
                ToolKind::Codex,
                "openai/gpt-5.4-2026-08-01",
                100,
                20,
                30,
                10,
            ),
            record(
                0,
                ToolKind::Antigravity,
                "gemini-4-neon-tiered-high",
                200,
                50,
                40,
                20,
            ),
            record(6, ToolKind::Codex, "gpt-5.4", 50, 0, 50, 0),
            record(
                29,
                ToolKind::Antigravity,
                "claude-opus-5-5-high",
                400,
                0,
                100,
                0,
            ),
            record(0, ToolKind::Antigravity, "unknown", 40, 0, 13, 4),
            record(30, ToolKind::Codex, "gpt-6.2-astra", 1000, 0, 1000, 0),
        ];

        let summary = summarize_records(&records, now);
        assert_eq!(summary.today_cost_usd, 0.0017125);
        assert_eq!(summary.seven_day_cost_usd, 0.0025875);
        assert_eq!(summary.thirty_day_cost_usd, 0.0061875);
        assert_eq!(summary.thirty_day_tokens, 1023);
        assert_eq!(summary.unpriced_tokens_30d, 53);

        let last_day = summary.daily.last().unwrap();
        assert_eq!(last_day.codex_cost_usd, 0.000655);
        assert_eq!(last_day.agy_cost_usd, 0.0010575);
        assert_eq!(last_day.total_cost_usd, summary.today_cost_usd);
        let historical_day = &summary.daily[summary.daily.len() - 31];
        assert_eq!(
            historical_day.date,
            (today - Duration::days(30)).to_string()
        );
        assert_eq!(historical_day.codex_tokens, 2000);
        assert_eq!(historical_day.total_cost_usd, 0.048);
        let nanos = |usd: f64| (usd * 1_000_000_000.0).round() as u128;
        let day_total: u128 = summary.daily[summary.daily.len() - 30..]
            .iter()
            .map(|day| nanos(day.total_cost_usd))
            .sum();
        let model_total: u128 = summary
            .by_model
            .iter()
            .filter_map(|row| row.estimated_cost_usd)
            .map(nanos)
            .sum();
        assert_eq!(day_total, model_total);
        assert_eq!(day_total, nanos(summary.thirty_day_cost_usd));

        assert_eq!(summary.by_model.len(), 4);
        let codex = summary
            .by_model
            .iter()
            .find(|row| row.model == "gpt-5.4")
            .unwrap();
        assert_eq!(codex.total, 230);
        assert_eq!(codex.input_cost_usd, Some(0.000325));
        assert_eq!(codex.cached_input_cost_usd, Some(0.000005));
        assert_eq!(codex.output_cost_usd, Some(0.0012));
        assert_eq!(codex.estimated_cost_usd, Some(0.00153));
        let unknown = summary
            .by_model
            .iter()
            .find(|row| row.model == "unknown")
            .unwrap();
        assert_eq!(unknown.total, 53);
        assert_eq!(unknown.pricing, None);
        assert_eq!(unknown.estimated_cost_usd, None);
        assert_eq!(unknown.input_cost_usd, None);
        assert_eq!(unknown.cached_input_cost_usd, None);
        assert_eq!(unknown.output_cost_usd, None);
    }

    #[test]
    fn fills_exactly_365_local_days_through_today() {
        let now = Local
            .with_ymd_and_hms(2024, 6, 1, 0, 15, 0)
            .unwrap()
            .to_utc();
        let today = now.with_timezone(&Local).date_naive();
        let record = |offset, tokens| UsageRecord {
            utc_date: String::new(),
            date: (today - Duration::days(offset)).to_string(),
            tool: ToolKind::Antigravity,
            model: "gemini-4-neon".into(),
            pricing_tier: String::new(),
            input: tokens,
            cached_input: 0,
            output: 0,
            reasoning: 0,
            total: tokens,
        };
        let summary = summarize_records(&[record(365, 1), record(364, 10), record(-1, 100)], now);

        assert_eq!(summary.daily.len(), 365);
        for (index, day) in summary.daily.iter().enumerate() {
            assert_eq!(
                day.date,
                (today - Duration::days(364 - index as i64)).to_string()
            );
        }
        assert_eq!(summary.daily[0].agy_tokens, 10);
        assert_eq!(summary.daily[0].total_cost_usd, 0.00003);
        assert!(summary.daily[1..].iter().all(|day| day.total_tokens == 0));
        assert_eq!(summary.thirty_day_tokens, 0);
        assert_eq!(summary.thirty_day_cost_usd, 0.0);
        assert!(summary.by_model.is_empty());
    }

    #[test]
    fn reports_inclusive_custom_ranges_across_tools_and_beyond_the_heatmap() {
        let row = |date: &str, tool, model: &str| UsageRecord {
            utc_date: String::new(),
            date: date.into(),
            tool,
            model: model.into(),
            pricing_tier: String::new(),
            input: 100,
            cached_input: 80,
            output: 20,
            reasoning: 10,
            total: 120,
        };
        let rows = [
            row("2023-12-31", ToolKind::Codex, "gpt-6.3-astra"),
            row("2024-01-01", ToolKind::Codex, "gpt-6.3-astra"),
            row("2024-01-01", ToolKind::Codex, "gpt-6.3-astra-2026-12-17"),
            row("2024-01-02", ToolKind::Codex, "codex-auto-review"),
            row("2024-01-04", ToolKind::Antigravity, "gemini-4-neon-xhigh"),
            row("2024-01-05", ToolKind::Codex, "gpt-6.3-astra"),
        ];
        let from = NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        let to = from + Duration::days(3);
        let report = usage_report(&rows, None, from, to).unwrap();
        assert_eq!(report.total_tokens, 480);
        assert_eq!(report.by_model.len(), 3);
        assert_eq!(report.by_model[0].model, "gpt-6.3-astra");
        assert_eq!(report.by_model[0].total, 240);
        assert_eq!(report.unpriced_tokens, 120);
        assert_eq!(report.daily.len(), 3);
        assert_eq!(report.daily[1].unpriced_tokens, 120);
        assert_eq!(report.total_cost_usd, 0.002356);
        assert_eq!(report.daily[0].models.len(), 1);
        assert_eq!(report.daily[0].models[0].model, "gpt-6.3-astra");
        assert_eq!(report.daily[0].models[0].total, 240);
        assert_eq!(report.daily[1].models[0].estimated_cost_usd, None);
        assert_eq!(report.daily[2].models[0].model, "gemini-4-neon");
        for day in &report.daily {
            assert_eq!(
                day.models.iter().map(|r| r.total).sum::<u64>(),
                day.total_tokens
            );
            let sum = day
                .models
                .iter()
                .filter_map(|r| r.estimated_cost_usd)
                .sum::<f64>();
            assert!((sum - day.total_cost_usd).abs() < 1e-9);
        }
        let today = usage_report(&rows, Some(ToolKind::Codex), from, from).unwrap();
        assert_eq!(today.total_tokens, 240);
        assert_eq!(today.total_cost_usd, 0.001984);
        let agy = usage_report(&rows, Some(ToolKind::Antigravity), from, to).unwrap();
        assert_eq!(agy.by_model[0].model, "gemini-4-neon");
        assert_eq!(agy.total_tokens, 120);
        let empty = usage_report(&rows, Some(ToolKind::Antigravity), from, from).unwrap();
        assert!(empty.by_model.is_empty());
        assert_eq!(empty.total_tokens, 0);
        assert!(usage_report(&rows, None, to, from).is_err());
    }

    #[test]
    fn merges_codex_tiers_under_one_model_row_and_applies_fast_multiplier() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        let make = |pricing_tier: &str| UsageRecord {
            date: day.to_string(),
            utc_date: day.to_string(),
            tool: ToolKind::Codex,
            model: "gpt-6.3-astra".into(),
            pricing_tier: pricing_tier.into(),
            input: 1_000_000,
            cached_input: 0,
            output: 0,
            reasoning: 0,
            total: 1_000_000,
        };
        let grouped = group_usage([make(""), make("fast")]);
        assert_eq!(grouped.len(), 2);
        let report = usage_report(&grouped, Some(ToolKind::Codex), day, day).unwrap();
        assert_eq!(report.by_model.len(), 1);
        assert_eq!(report.by_model[0].model, "gpt-6.3-astra");
        assert_eq!(report.by_model[0].total, 2_000_000);
        // Standard = $8.00, Fast (2x) = $16.00, total = $24.00
        assert_eq!(report.total_cost_usd, 24.0);
        assert_eq!(report.by_model[0].estimated_cost_usd, Some(24.0));
    }
}
