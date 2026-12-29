use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::pricing::ModelPricing;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolKind {
    Codex,
    Antigravity,
}

impl ToolKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ToolKind::Codex => "codex",
            ToolKind::Antigravity => "antigravity",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            ToolKind::Codex => "Codex",
            ToolKind::Antigravity => "Antigravity",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    pub tool: ToolKind,
    pub group: String,
    pub window: String,
    pub remaining_percent: f64,
    pub used_percent: f64,
    pub resets_at: Option<DateTime<Utc>>,
    pub source: String,
    pub fetched_at: DateTime<Utc>,
}

impl QuotaWindow {
    pub fn window_key(&self) -> String {
        format!("{}:{}:{}", self.tool.as_str(), self.group, self.window)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRecord {
    pub date: String,
    /// Day of the same usage in UTC. Split on both boundaries before aggregation.
    #[serde(default)]
    pub utc_date: String,
    pub tool: ToolKind,
    pub model: String,
    /// Optional Codex pricing surcharge tags (e.g. "fast", "long_context", "fast,long_context").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pricing_tier: String,
    pub input: u64,
    pub cached_input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyModelUsage {
    pub tool: ToolKind,
    pub model: String,
    pub total: u64,
    pub estimated_cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyToolUsage {
    pub date: String,
    pub codex_tokens: u64,
    pub agy_tokens: u64,
    pub total_tokens: u64,
    /// Only local requests contribute to model rows and cost estimates.
    #[serde(default)]
    pub local_tokens: u64,
    #[serde(default)]
    pub codex_official: bool,
    #[serde(default)]
    pub codex_cost_usd: f64,
    #[serde(default)]
    pub agy_cost_usd: f64,
    #[serde(default)]
    pub total_cost_usd: f64,
    #[serde(default)]
    pub unpriced_tokens: u64,
    /// Only requested chart dates include the compact hover breakdown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<DailyModelUsage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsageRow {
    pub tool: ToolKind,
    pub model: String,
    pub input: u64,
    pub cached_input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub total: u64,
    pub estimated_cost_usd: Option<f64>,
    pub input_cost_usd: Option<f64>,
    pub cached_input_cost_usd: Option<f64>,
    pub output_cost_usd: Option<f64>,
    pub pricing: Option<ModelPricing>,
    #[serde(default)]
    pub online_price: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummary {
    pub today_tokens: u64,
    pub seven_day_tokens: u64,
    pub thirty_day_tokens: u64,
    #[serde(default)]
    pub today_cost_usd: f64,
    #[serde(default)]
    pub seven_day_cost_usd: f64,
    #[serde(default)]
    pub thirty_day_cost_usd: f64,
    #[serde(default)]
    pub unpriced_tokens_30d: u64,
    pub daily: Vec<DailyToolUsage>,
    pub by_model: Vec<ModelUsageRow>,
    /// Retained only on the combined snapshot. Do not send session history over IPC.
    #[serde(skip)]
    pub history: std::sync::Arc<Vec<UsageRecord>>,
    #[serde(skip)]
    pub codex_profile: Option<std::sync::Arc<crate::codex_profile::ProfileCache>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyAccountSnapshot {
    pub id: String,
    pub label: String,
    pub is_active: bool,
    pub quotas: Vec<QuotaWindow>,
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub forecasts: Vec<crate::recovery::Forecast>,
    pub bound_email: Option<String>,
    #[serde(default)]
    pub has_unrecorded_activity: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexAccountInfo {
    pub plan_type: Option<String>,
    pub auth_type: Option<String>,
    pub email: Option<String>,
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardSnapshot {
    pub quotas: Vec<QuotaWindow>,
    pub agy_accounts: Vec<AgyAccountSnapshot>,
    pub active_agy_account_id: String,
    #[serde(default)]
    pub codex_account: Option<CodexAccountInfo>,
    pub codex_usage: UsageSummary,
    pub agy_usage: UsageSummary,
    pub combined_usage: UsageSummary,
    pub warnings: Vec<String>,
    pub refreshed_at: DateTime<Utc>,
    pub quota_updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuetSettings {
    /// Kept in the serialized settings for compatibility with earlier versions.
    #[serde(
        skip_deserializing,
        default = "crate::settings::fixed_idle_refresh_interval_secs"
    )]
    pub refresh_interval_secs: u64,
    #[serde(alias = "alert_thresholds")]
    pub alert_thresholds: Vec<f64>,
    #[serde(alias = "notifications_enabled")]
    pub notifications_enabled: bool,
    #[serde(default)]
    pub recovery_since: std::collections::BTreeMap<String, DateTime<Utc>>,
    #[serde(default)]
    pub early_reminder: bool,
    #[serde(
        default = "crate::settings::default_agy_sidecar_fast_quota",
        alias = "agy_sidecar_fast_quota"
    )]
    pub agy_sidecar_fast_quota: bool,
    #[serde(default)]
    pub agy_auto_network: bool,
    #[serde(default)]
    pub local_only_auto_refresh: bool,
}

impl Default for DuetSettings {
    fn default() -> Self {
        Self {
            refresh_interval_secs: crate::settings::IDLE_REFRESH_INTERVAL_SECS,
            alert_thresholds: vec![20.0, 5.0],
            notifications_enabled: true,
            recovery_since: Default::default(),
            early_reminder: false,
            agy_sidecar_fast_quota: true,
            agy_auto_network: false,
            local_only_auto_refresh: false,
        }
    }
}
