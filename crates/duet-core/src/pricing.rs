use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelPricing {
    pub input_per_million: f64,
    pub cached_input_per_million: f64,
    pub output_per_million: f64,
}

const fn rates(input: f64, cached: f64, output: f64) -> ModelPricing {
    ModelPricing {
        input_per_million: input,
        cached_input_per_million: cached,
        output_per_million: output,
    }
}

// Offline fallback. OpenAI standard short-context rates: https://developers.openai.com/api/docs/pricing
const PRICES: &[(&str, ModelPricing)] = &[
    ("gpt-6.3-astra", rates(8.0, 0.40, 40.0)),
    ("gpt-6.2-astra", rates(8.0, 0.40, 40.0)),
    ("gpt-6.2-sol", rates(2.0, 0.10, 10.0)),
    ("gpt-6.1-sol", rates(2.0, 0.10, 10.0)),
    ("gpt-6-sol", rates(2.0, 0.20, 10.0)),
    ("gpt-6-luna", rates(0.10, 0.01, 0.50)),
    ("gpt-5.6-sol", rates(5.0, 0.50, 30.0)),
    ("gpt-5.4", rates(2.50, 0.25, 15.0)),
    ("gpt-5.3-codex", rates(1.75, 0.175, 14.0)),
    ("gpt-5.2-codex", rates(1.75, 0.175, 14.0)),
    ("gpt-5-codex", rates(1.75, 0.175, 14.0)),
    ("gemini-4-argon", rates(4.0, 0.20, 20.0)),
    ("gemini-4-carbon", rates(4.0, 0.20, 20.0)),
    ("gemini-4-neon", rates(3.0, 0.15, 15.0)),
    ("gemini-4-hydrogen", rates(1.50, 0.075, 7.50)),
    ("gemini-helium", rates(1.50, 0.075, 7.50)),
    ("gemini-4-helium", rates(1.50, 0.075, 7.50)),
    ("gemini-3.8-flash", rates(1.50, 0.15, 7.50)),
    ("gemini-3.5-flash-lite", rates(0.30, 0.03, 2.50)),
    ("gemini-2.5-flash-lite", rates(0.10, 0.01, 0.40)),
    ("gemini-pro-orchestrator-argon", rates(4.0, 0.20, 20.0)),
    ("gemini-pro-orchestrator-neon", rates(3.0, 0.15, 15.0)),
    ("gemini-pro-orchestrator", rates(4.0, 0.20, 20.0)),
    ("claude-opus-5-5", rates(4.0, 0.20, 20.0)),
    ("claude-sonnet-5-5", rates(2.0, 0.20, 10.0)),
    ("claude-opus-4-5", rates(5.0, 0.50, 25.0)),
    ("claude-opus-4-6", rates(5.0, 0.50, 25.0)),
    ("claude-sonnet-4-5", rates(3.0, 0.30, 15.0)),
    ("claude-sonnet-4-6", rates(3.0, 0.30, 15.0)),
    ("claude-haiku-4-5", rates(1.0, 0.10, 5.0)),
];

/// Codex long-context threshold in input tokens (including cached reads).
pub const CODEX_LONG_CONTEXT_THRESHOLD: u64 = 272_000;

/// Ultrafast promo on GPT-6.2 ends March 1, 2027 00:00:00-08:00 (Pacific time).
pub const CODEX_ULTRAFAST_PROMO_ENDS_AT: i64 = 1_803_888_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CodexSpeedTier {
    #[default]
    Standard,
    Fast,
    Ultrafast,
}

impl CodexSpeedTier {
    pub fn parse(tier: Option<&str>) -> Self {
        match tier.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("priority" | "fast") => Self::Fast,
            Some("ultrafast") => Self::Ultrafast,
            _ => Self::Standard,
        }
    }
}

fn codex_base_model(model: &str) -> String {
    let mut id = model_id(model);
    if let Some((base, _)) = builtin(&id) {
        return base.to_owned();
    }
    while let Some(i) = id.rfind(['-', '@', ':']) {
        if !is_model_revision(&id[i..]) {
            break;
        }
        id.truncate(i);
    }
    id
}

pub fn codex_supports_tiers(model: &str) -> bool {
    matches!(
        codex_base_model(model).as_str(),
        "gpt-6.3-astra"
            | "gpt-6.2-astra"
            | "gpt-6.2-sol"
            | "gpt-6.1-sol"
            | "gpt-6.1-terra"
            | "gpt-6-astra"
            | "gpt-6-sol"
            | "gpt-6-luna"
    )
}

pub fn codex_pricing_tier(
    model: &str,
    speed: CodexSpeedTier,
    timestamp_secs: i64,
    input_tokens: u64,
) -> &'static str {
    if !codex_supports_tiers(model) {
        return "";
    }
    let speed_rate = match speed {
        CodexSpeedTier::Fast => 2,
        CodexSpeedTier::Ultrafast => match codex_base_model(model).as_str() {
            "gpt-6.2-astra" | "gpt-6.2-sol" if timestamp_secs < CODEX_ULTRAFAST_PROMO_ENDS_AT => 3,
            "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.1-sol" | "gpt-6-astra" => 6,
            _ => 1,
        },
        CodexSpeedTier::Standard => 1,
    };
    let long_context = input_tokens > CODEX_LONG_CONTEXT_THRESHOLD;
    match (speed_rate, long_context) {
        (2, false) => "fast",
        (2, true) => "fast,long_context",
        (3, false) => "ultrafast_x3",
        (3, true) => "ultrafast_x3,long_context",
        (6, false) => "ultrafast_x6",
        (6, true) => "ultrafast_x6,long_context",
        (_, true) => "long_context",
        (_, false) => "",
    }
}

/// Standard per-million rates for a known base model or a version of that model.
pub fn model_pricing(model: &str) -> Option<ModelPricing> {
    priced_model(model).map(|(_, pricing)| pricing)
}

fn model_id(model: &str) -> String {
    let id = model
        .trim()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let id = ["openai:", "google:", "anthropic:"]
        .into_iter()
        .find_map(|prefix| id.strip_prefix(prefix))
        .unwrap_or(&id);
    if id.starts_with("claude-") {
        id.replace('.', "-")
    } else {
        id.to_owned()
    }
}

fn builtin(id: &str) -> Option<(&'static str, ModelPricing)> {
    PRICES
        .iter()
        .copied()
        .filter(|(base, _)| id.strip_prefix(*base).is_some_and(is_model_revision))
        .max_by_key(|(base, _)| base.len())
}

fn priced_model(model: &str) -> Option<(&'static str, ModelPricing)> {
    builtin(&model_id(model))
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceCatalog {
    pub updated_at: Option<DateTime<Utc>>,
    prices: HashMap<String, ModelPricing>,
}

// The desktop app publishes only validated, immutable snapshots. Pure core/CLI
// users keep the offline defaults without triggering file or network access.
static CATALOG: OnceLock<RwLock<Arc<PriceCatalog>>> = OnceLock::new();

pub fn current_catalog() -> Arc<PriceCatalog> {
    CATALOG
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn install_catalog(catalog: PriceCatalog) {
    *CATALOG
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|e| e.into_inner()) = Arc::new(catalog);
}

impl PriceCatalog {
    pub fn from_models_dev(bytes: &[u8]) -> anyhow::Result<Self> {
        // Deserialize only direct providers. Aggregators can list the same ID
        // with a different markup. Ignore unrelated fields in the full feed.
        #[derive(Deserialize)]
        struct Feed {
            openai: Provider,
            anthropic: Provider,
            google: Provider,
            #[serde(default)]
            deepseek: Provider,
            #[serde(default)]
            xiaomi: Provider,
        }
        #[derive(Default, Deserialize)]
        struct Provider {
            models: HashMap<String, Model>,
        }
        #[derive(Deserialize)]
        struct Model {
            cost: Option<Cost>,
        }
        #[derive(Deserialize)]
        struct Cost {
            input: Option<f64>,
            output: Option<f64>,
            cache_read: Option<f64>,
        }
        let feed = serde_json::from_slice::<Feed>(bytes)?;
        let mut prices = HashMap::new();
        for provider in [
            feed.openai,
            feed.anthropic,
            feed.google,
            feed.deepseek,
            feed.xiaomi,
        ] {
            for (id, model) in provider.models {
                let Some(Cost {
                    input: Some(input),
                    cache_read: Some(cached),
                    output: Some(output),
                }) = model.cost
                else {
                    continue;
                };
                let price = rates(input, cached, output);
                if !id.is_empty() && price.valid() {
                    prices.insert(model_id(&id), price);
                }
            }
        }
        let catalog = Self {
            updated_at: Some(Utc::now()),
            prices,
        };
        anyhow::ensure!(catalog.valid(), "模型价表缺少有效数据");
        Ok(catalog)
    }

    pub fn valid(&self) -> bool {
        self.updated_at.is_some()
            && ["gpt-", "gemini-", "claude-"]
                .iter()
                .all(|prefix| self.prices.keys().any(|key| key.starts_with(prefix)))
            && self.prices.values().all(|price| price.valid())
    }

    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let folder = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("无效价表路径"))?;
        std::fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer(&mut file, self)?;
        file.persist(path)?;
        Ok(())
    }

    pub fn load(path: &std::path::Path) -> Option<Self> {
        let catalog: Self = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        catalog.valid().then_some(catalog)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.prices.contains_key(id)
    }

    pub(crate) fn resolve(&self, model: &str) -> Option<(&str, ModelPricing)> {
        let id = model_id(model);
        let fallback = builtin(&id);
        let exact = self.prices.get_key_value(&id);
        let found = exact.or_else(|| {
            id.rmatch_indices(['-', '@', ':']).find_map(|(i, _)| {
                if i < fallback.map_or(0, |(name, _)| name.len()) || !is_model_revision(&id[i..]) {
                    return None;
                }
                self.prices.get_key_value(&id[..i])
            })
        });
        found
            .map(|(name, price)| (name.as_str(), *price))
            .or(fallback)
    }
}

fn is_model_revision(suffix: &str) -> bool {
    suffix.is_empty()
        || suffix.strip_prefix(['-', '@', ':']).is_some_and(|rest| {
            rest.split(['-', '@', ':']).all(|part| {
                matches!(
                    part,
                    "latest"
                        | "preview"
                        | "exp"
                        | "tiered"
                        | "minimal"
                        | "low"
                        | "medium"
                        | "high"
                        | "xhigh"
                        | "max"
                ) || (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                    || part.strip_prefix('v').is_some_and(|version| {
                        version
                            .split('.')
                            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                    })
            })
        })
}

/// Keep sub-cent amounts until all rows have been added.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CostNanos {
    pub input: u128,
    pub cached_input: u128,
    pub output: u128,
}

impl CostNanos {
    pub(crate) fn add(&mut self, cost: Self) {
        self.input += cost.input;
        self.cached_input += cost.cached_input;
        self.output += cost.output;
    }

    pub(crate) fn total(self) -> u128 {
        self.input + self.cached_input + self.output
    }
}

impl ModelPricing {
    fn valid(&self) -> bool {
        self.input_per_million > 0.0
            && self.output_per_million > 0.0
            && (0.0..=self.input_per_million).contains(&self.cached_input_per_million)
            && self.input_per_million <= 100_000.0
            && self.output_per_million <= 100_000.0
    }

    pub(crate) fn cost(self, input: u64, cached_input: u64, output: u64) -> CostNanos {
        // Online rates may have more than three fractional digits per million.
        let nanos = |tokens: u64, per_million: f64| {
            (u128::from(tokens) * (per_million * 1_000_000_000.0).round() as u128 + 500_000)
                / 1_000_000
        };
        CostNanos {
            input: nanos(input.saturating_sub(cached_input), self.input_per_million),
            cached_input: nanos(cached_input, self.cached_input_per_million),
            output: nanos(output, self.output_per_million),
        }
    }

    pub(crate) fn cost_for_tier(
        self,
        input: u64,
        cached_input: u64,
        output: u64,
        tier: &str,
    ) -> CostNanos {
        if tier.is_empty() {
            return self.cost(input, cached_input, output);
        }
        let mut p = self;
        let mut speed_mult = 1.0;
        for tag in tier.split(',') {
            match tag.trim() {
                "long_context" => {
                    p.input_per_million *= 2.0;
                    p.cached_input_per_million *= 2.0;
                    p.output_per_million *= 1.5;
                }
                "fast" => speed_mult = 2.0,
                "ultrafast_x3" => speed_mult = 3.0,
                "ultrafast_x6" => speed_mult = 6.0,
                _ => {}
            }
        }
        p.input_per_million *= speed_mult;
        p.cached_input_per_million *= speed_mult;
        p.output_per_million *= speed_mult;
        p.cost(input, cached_input, output)
    }
}

pub(crate) fn nanos_to_usd(nanos: u128) -> f64 {
    nanos as f64 / 1_000_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_all_supplied_model_rates() {
        let cases = [
            ("gpt-6.3-astra", (8.0, 0.40, 40.0)),
            ("gpt-6.2-astra", (8.0, 0.40, 40.0)),
            ("gpt-6.2-sol", (2.0, 0.10, 10.0)),
            ("gpt-6.1-sol", (2.0, 0.10, 10.0)),
            ("gpt-6-sol", (2.0, 0.20, 10.0)),
            ("gpt-6-luna", (0.10, 0.01, 0.50)),
            ("gpt-5.6-sol", (5.0, 0.50, 30.0)),
            ("gpt-5.4", (2.50, 0.25, 15.0)),
            ("gpt-5.3-codex", (1.75, 0.175, 14.0)),
            ("gpt-5.2-codex", (1.75, 0.175, 14.0)),
            ("gpt-5-codex", (1.75, 0.175, 14.0)),
            ("gemini-4-argon", (4.0, 0.20, 20.0)),
            ("gemini-4-carbon", (4.0, 0.20, 20.0)),
            ("gemini-4-neon", (3.0, 0.15, 15.0)),
            ("gemini-4-hydrogen", (1.50, 0.075, 7.50)),
            ("gemini-helium", (1.50, 0.075, 7.50)),
            ("gemini-4-helium", (1.50, 0.075, 7.50)),
            ("gemini-3.8-flash", (1.50, 0.15, 7.50)),
            ("gemini-3.5-flash-lite", (0.30, 0.03, 2.50)),
            ("gemini-2.5-flash-lite", (0.10, 0.01, 0.40)),
            ("gemini-pro-orchestrator-argon", (4.0, 0.20, 20.0)),
            ("gemini-pro-orchestrator-neon", (3.0, 0.15, 15.0)),
            ("gemini-pro-orchestrator", (4.0, 0.20, 20.0)),
            ("claude-opus-5-5", (4.0, 0.20, 20.0)),
            ("claude-sonnet-5-5", (2.0, 0.20, 10.0)),
            ("claude-opus-4-5", (5.0, 0.50, 25.0)),
            ("claude-opus-4-6", (5.0, 0.50, 25.0)),
            ("claude-sonnet-4-5", (3.0, 0.30, 15.0)),
            ("claude-sonnet-4-6", (3.0, 0.30, 15.0)),
            ("claude-haiku-4-5", (1.0, 0.10, 5.0)),
        ];
        assert_eq!(cases.len(), PRICES.len());
        for (model, (input, cached, output)) in cases {
            assert_eq!(
                model_pricing(model),
                Some(rates(input, cached, output)),
                "{model}"
            );
        }
    }

    #[test]
    fn matches_provider_prefixes_and_revisions_without_guessing_other_variants() {
        for (version, base) in [
            (" OpenAI/GPT-5.4-2026-08-01 ", "gpt-5.4"),
            ("anthropic:claude-sonnet-4.6-20260320", "claude-sonnet-4-6"),
            (
                "publishers/google/models/gemini-4-neon-preview@002",
                "gemini-4-neon",
            ),
            (
                "gemini-pro-orchestrator-neon-v2.1",
                "gemini-pro-orchestrator-neon",
            ),
            ("gemini-4-hydrogen-tiered-high", "gemini-4-hydrogen"),
        ] {
            assert_eq!(priced_model(version).unwrap().0, base);
        }
        for model in [
            "unknown",
            "",
            "codex-auto-review",
            "gpt-5.4-mini",
            "gpt-5.40",
            "gemini-pro-orchestrator-other",
            "claude-opus-4-62",
        ] {
            assert_eq!(model_pricing(model), None, "{model}");
        }
    }

    #[test]
    fn splits_cost_and_handles_cache_larger_than_input() {
        let pricing = model_pricing("gemini-4-hydrogen").unwrap();
        let cost = pricing.cost(1_000_001, 600_001, 200_003);
        assert_eq!(cost.input, 600_000_000);
        assert_eq!(cost.cached_input, 45_000_075);
        assert_eq!(cost.output, 1_500_022_500);
        assert_eq!(nanos_to_usd(cost.total()), 2.145022575);

        let inconsistent = pricing.cost(5, 9, 0);
        assert_eq!(inconsistent.input, 0);
        assert_eq!(inconsistent.total(), 675);
    }

    #[test]
    fn updates_direct_prices_and_keeps_fallback_for_unknown_or_incomplete_entries() {
        let data = br#"{
            "openai":{"models":{
                "gpt-6.3-astra":{"cost":{"input":9,"cache_read":0.4,"output":50}},
                "gpt-new":{"cost":{"input":2,"cache_read":0.0028,"output":3}},
                "gpt-missing-cache":{"cost":{"input":2,"output":3}},
                "gpt-invalid":{"cost":{"input":1,"cache_read":-1,"output":3}}
            }},
            "google":{"models":{"gemini-new":{"cost":{"input":1,"cache_read":0.1,"output":3}}}},
            "anthropic":{"models":{"claude-new":{"cost":{"input":2,"cache_read":0.2,"output":5}}}},
            "proxy":{"models":{"codex-auto-review":{"cost":{"input":1,"cache_read":0,"output":1}}}}
        }"#;
        let catalog = PriceCatalog::from_models_dev(data).unwrap();
        assert_eq!(
            catalog
                .resolve("openai/GPT-6.3-astra-2026-12-17")
                .unwrap()
                .1,
            rates(9.0, 0.4, 50.0)
        );
        let rate = catalog.resolve("gpt-new").unwrap().1;
        assert_eq!(rate.cost(1_000_000, 1_000_000, 0).cached_input, 2_800_000);
        assert_eq!(catalog.resolve("gpt-5.4"), priced_model("gpt-5.4"));
        for missing in [
            "gpt-missing-cache",
            "gpt-invalid",
            "codex-auto-review",
            "gpt-new-pro",
        ] {
            assert!(catalog.resolve(missing).is_none());
        }
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("prices.json");
        catalog.save(&cache).unwrap();
        assert!(PriceCatalog::from_models_dev(b"{}").is_err());
        let loaded = PriceCatalog::load(&cache).unwrap();
        assert_eq!(catalog.prices, loaded.prices);
        assert_eq!(catalog.updated_at, loaded.updated_at);
        std::fs::write(&cache, b"{").unwrap();
        assert!(PriceCatalog::load(&cache).is_none());
    }

    #[test]
    fn resolves_codex_speed_and_long_context_tiers_and_stacks_rates() {
        let over = CODEX_LONG_CONTEXT_THRESHOLD + 1;
        let promo_end = CODEX_ULTRAFAST_PROMO_ENDS_AT;
        assert_eq!(
            codex_pricing_tier("gpt-6.3-astra", CodexSpeedTier::Fast, 0, 10),
            "fast"
        );
        assert_eq!(
            codex_pricing_tier("gpt-6.3-astra", CodexSpeedTier::Standard, 0, over),
            "long_context"
        );
        assert_eq!(
            codex_pricing_tier("gpt-6.3-astra", CodexSpeedTier::Fast, 0, over),
            "fast,long_context"
        );
        assert_eq!(
            codex_pricing_tier(
                "gpt-6.3-astra",
                CodexSpeedTier::Standard,
                0,
                CODEX_LONG_CONTEXT_THRESHOLD
            ),
            ""
        );
        // GPT-6.3 Astra has no Ultrafast tier
        assert_eq!(
            codex_pricing_tier("gpt-6.3-astra", CodexSpeedTier::Ultrafast, 0, 10),
            ""
        );
        // Ultrafast promo boundary (2027-03-01T00:00:00-08:00)
        assert_eq!(
            codex_pricing_tier(
                "openai/gpt-6.2-sol@high",
                CodexSpeedTier::Ultrafast,
                promo_end - 1,
                10
            ),
            "ultrafast_x3"
        );
        assert_eq!(
            codex_pricing_tier(
                "gpt-6.2-astra-2026-07-01",
                CodexSpeedTier::Ultrafast,
                promo_end,
                over
            ),
            "ultrafast_x6,long_context"
        );
        assert_eq!(
            codex_pricing_tier("gpt-6.1-sol", CodexSpeedTier::Ultrafast, 0, 10),
            "ultrafast_x6"
        );
        assert_eq!(
            codex_pricing_tier("gpt-5.4", CodexSpeedTier::Fast, 0, over),
            ""
        );
        assert_eq!(CodexSpeedTier::parse(Some("priority")), CodexSpeedTier::Fast);
        assert_eq!(CodexSpeedTier::parse(Some("fast")), CodexSpeedTier::Fast);
        assert_eq!(
            CodexSpeedTier::parse(Some("ultrafast")),
            CodexSpeedTier::Ultrafast
        );
        assert_eq!(
            CodexSpeedTier::parse(Some("default")),
            CodexSpeedTier::Standard
        );
        assert_eq!(CodexSpeedTier::parse(None), CodexSpeedTier::Standard);

        // Verify stacked multipliers: gpt-6.3-astra base = (8.0, 0.40, 40.0)
        let base = model_pricing("gpt-6.3-astra").unwrap();
        let std_cost = base.cost_for_tier(2_000_000, 1_000_000, 500_000, "");
        assert_eq!(std_cost.input, 8_000_000_000);
        assert_eq!(std_cost.cached_input, 400_000_000);
        assert_eq!(std_cost.output, 20_000_000_000);

        let fast_cost = base.cost_for_tier(2_000_000, 1_000_000, 500_000, "fast");
        assert_eq!(fast_cost.input, std_cost.input * 2);
        assert_eq!(fast_cost.cached_input, std_cost.cached_input * 2);
        assert_eq!(fast_cost.output, std_cost.output * 2);

        let lc_cost = base.cost_for_tier(2_000_000, 1_000_000, 500_000, "long_context");
        assert_eq!(lc_cost.input, std_cost.input * 2);
        assert_eq!(lc_cost.cached_input, std_cost.cached_input * 2);
        assert_eq!(lc_cost.output, std_cost.output * 3 / 2);

        let stacked = base.cost_for_tier(2_000_000, 1_000_000, 500_000, "fast,long_context");
        assert_eq!(stacked.input, std_cost.input * 4);
        assert_eq!(stacked.cached_input, std_cost.cached_input * 4);
        assert_eq!(stacked.output, std_cost.output * 3);
    }
}
