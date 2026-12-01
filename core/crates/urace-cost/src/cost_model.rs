//! LLM pricing table — compiled-in, no external API call for pricing.
//!
//! Pricing is a compiled table following the same approach as `cost_model.py`'s
//! `PROVIDER_RATES` / `PROVIDER_RATE_TABLE`. litellm is NOT used; instead the
//! rates are baked in here.  Callers can extend the table at runtime by calling
//! `PricingTable::insert`.
//!
//! Rates are in USD per 1 million tokens (per-1M convention).

use std::collections::HashMap;
use thiserror::Error;

/// Date of the compiled-in pricing snapshot (YYYY-MM format).
/// Used by `warn_if_pricing_stale()` to alert operators when the table is >90 days old.
pub const PRICE_SNAPSHOT_DATE: &str = "2025-11";

/// Warn via `tracing::warn!` if the pricing snapshot is older than `max_age_days`.
///
/// Parses `PRICE_SNAPSHOT_DATE` as "YYYY-MM", assumes day 1 of that month,
/// and computes the age in days from `SystemTime::now()`. Returns `true` if stale.
///
/// Call once at startup from `LoopContext::new()`.
pub fn warn_if_pricing_stale(max_age_days: u64) -> bool {
    let snap = PRICE_SNAPSHOT_DATE;
    let parts: Vec<&str> = snap.split('-').collect();
    if parts.len() != 2 {
        return false;
    }
    let year: i64 = parts[0].parse().unwrap_or(2025);
    let month: i64 = parts[1].parse().unwrap_or(11);
    // Approximate: days from 1970-01-01 to snapshot month start.
    // Julian Day Number for YYYY-MM-01:
    let a = (14 - month) / 12;
    let y = year + 4800 - a;
    let m_val = month + 12 * a - 3;
    let jdn = 1 + (153 * m_val + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32045;
    // JDN for 1970-01-01 = 2440588
    let snap_days_since_epoch = jdn - 2440588;
    let now_days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86400)
        .unwrap_or(0) as i64;
    let age_days = now_days - snap_days_since_epoch;
    if age_days > max_age_days as i64 {
        tracing::warn!(
            snapshot = PRICE_SNAPSHOT_DATE,
            age_days,
            max_age_days,
            "pricing table is stale — update PRICE_SNAPSHOT_DATE and model rates in cost_model.rs"
        );
        true
    } else {
        false
    }
}

/// Per-model pricing entry (USD per 1 million tokens).
#[derive(Debug, Clone)]
pub struct ModelRates {
    pub input_per_1m_usd: f64,
    pub output_per_1m_usd: f64,
    /// Cache-write surcharge; 0.0 if provider does not expose it.
    pub cache_write_per_1m_usd: f64,
    /// Cache-read discount; 0.0 if provider does not expose it.
    pub cache_read_per_1m_usd: f64,
    pub provider: &'static str,
    /// Informational: "anthropic.com/pricing", "openai.com/api/pricing", etc.
    pub rate_source: &'static str,
    /// Informational: when this rate snapshot was taken ("2025-11").
    pub rate_effective: &'static str,
}

impl ModelRates {
    /// Compute USD cost for a given token usage.
    pub fn cost_usd(
        &self,
        input_tokens: u64,
        output_tokens: u64,
        cache_write_tokens: u64,
        cache_read_tokens: u64,
    ) -> f64 {
        let m = 1_000_000.0_f64;
        input_tokens as f64 / m * self.input_per_1m_usd
            + output_tokens as f64 / m * self.output_per_1m_usd
            + cache_write_tokens as f64 / m * self.cache_write_per_1m_usd
            + cache_read_tokens as f64 / m * self.cache_read_per_1m_usd
    }
}

#[derive(Debug, Error)]
pub enum PricingError {
    #[error("no published rate for model {0:?}; add it to PricingTable")]
    UnknownModel(String),
}

/// Runtime-extensible pricing table backed by a compiled default set.
pub struct PricingTable {
    inner: HashMap<String, ModelRates>,
}

impl PricingTable {
    /// Build the default table from published provider rates (2025-11 snapshot).
    pub fn default_table() -> Self {
        let mut t = HashMap::new();

        macro_rules! rate {
            ($name:expr, $in:expr, $out:expr, $cw:expr, $cr:expr, $provider:expr, $source:expr, $eff:expr) => {
                t.insert(
                    $name.to_string(),
                    ModelRates {
                        input_per_1m_usd: $in,
                        output_per_1m_usd: $out,
                        cache_write_per_1m_usd: $cw,
                        cache_read_per_1m_usd: $cr,
                        provider: $provider,
                        rate_source: $source,
                        rate_effective: $eff,
                    },
                )
            };
        }

        // ── Anthropic ──────────────────────────────────────────────────────────
        rate!(
            "claude-3-5-sonnet",
            3.00,
            15.00,
            3.75,
            0.30,
            "anthropic",
            "anthropic.com/pricing",
            "2025-11"
        );
        // Alias used in Python source
        rate!(
            "claude-sonnet-4-6",
            3.00,
            15.00,
            3.75,
            0.30,
            "anthropic",
            "anthropic.com/pricing",
            "2025-11"
        );
        rate!(
            "claude-3-5-haiku",
            0.80,
            4.00,
            1.00,
            0.08,
            "anthropic",
            "anthropic.com/pricing",
            "2025-11"
        );
        // Alias (versioned)
        rate!(
            "claude-haiku-4-5-20251001",
            0.80,
            4.00,
            1.00,
            0.08,
            "anthropic",
            "anthropic.com/pricing",
            "2025-11"
        );
        // Short alias
        rate!(
            "claude-haiku-4-5",
            0.80,
            4.00,
            1.00,
            0.08,
            "anthropic",
            "anthropic.com/pricing",
            "2025-11"
        );
        rate!(
            "claude-3-opus",
            15.00,
            75.00,
            18.75,
            1.50,
            "anthropic",
            "anthropic.com/pricing",
            "2025-11"
        );
        // Alias
        rate!(
            "claude-opus-4-7",
            15.00,
            75.00,
            18.75,
            1.50,
            "anthropic",
            "anthropic.com/pricing",
            "2025-11"
        );

        // ── OpenAI ─────────────────────────────────────────────────────────────
        rate!(
            "gpt-4o",
            2.50,
            10.00,
            0.00,
            1.25,
            "openai",
            "openai.com/api/pricing",
            "2025-11"
        );
        rate!(
            "gpt-4o-mini",
            0.15,
            0.60,
            0.00,
            0.075,
            "openai",
            "openai.com/api/pricing",
            "2025-11"
        );
        rate!(
            "o1-mini",
            3.00,
            12.00,
            0.00,
            0.00,
            "openai",
            "openai.com/api/pricing",
            "2025-11"
        );
        rate!(
            "o3-mini",
            1.10,
            4.40,
            0.00,
            0.00,
            "openai",
            "openai.com/api/pricing",
            "2025-11"
        );
        rate!(
            "gpt-4-turbo",
            10.00,
            30.00,
            0.00,
            0.00,
            "openai",
            "openai.com/api/pricing",
            "2025-11"
        );
        rate!(
            "gpt-3.5-turbo",
            0.50,
            1.50,
            0.00,
            0.00,
            "openai",
            "openai.com/api/pricing",
            "2025-11"
        );

        // ── Mistral ────────────────────────────────────────────────────────────
        rate!(
            "mistral-large-latest",
            4.00,
            12.00,
            0.00,
            0.00,
            "mistral",
            "mistral.ai/pricing",
            "2025-11"
        );
        rate!(
            "mistral-small-latest",
            1.00,
            3.00,
            0.00,
            0.00,
            "mistral",
            "mistral.ai/pricing",
            "2025-11"
        );

        PricingTable { inner: t }
    }

    /// Look up rates for `model`, returning an error for unknown models.
    pub fn get(&self, model: &str) -> Result<&ModelRates, PricingError> {
        self.inner
            .get(model)
            .ok_or_else(|| PricingError::UnknownModel(model.to_owned()))
    }

    /// Insert or replace a model's rates (allows runtime extension).
    pub fn insert(&mut self, model: impl Into<String>, rates: ModelRates) {
        self.inner.insert(model.into(), rates);
    }

    /// List all known model names.
    pub fn models(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.inner.keys().map(|s| s.as_str()).collect();
        names.sort();
        names
    }

    /// Compute USD cost for a model directly.
    pub fn cost_usd(
        &self,
        model: &str,
        input_tokens: u64,
        output_tokens: u64,
        cache_write_tokens: u64,
        cache_read_tokens: u64,
    ) -> Result<f64, PricingError> {
        let rates = self.get(model)?;
        Ok(rates.cost_usd(
            input_tokens,
            output_tokens,
            cache_write_tokens,
            cache_read_tokens,
        ))
    }
}

impl Default for PricingTable {
    fn default() -> Self {
        Self::default_table()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_models_present() {
        let t = PricingTable::default_table();
        for model in &[
            "gpt-4o",
            "gpt-4o-mini",
            "o1-mini",
            "o3-mini",
            "gpt-4-turbo",
            "gpt-3.5-turbo",
            "claude-3-5-sonnet",
            "claude-3-5-haiku",
            "claude-haiku-4-5",
            "claude-sonnet-4-6",
            "claude-opus-4-7",
            "claude-3-opus",
        ] {
            assert!(t.get(model).is_ok(), "missing model: {model}");
        }
    }

    #[test]
    fn zero_tokens_zero_cost() {
        let t = PricingTable::default_table();
        let cost = t.cost_usd("gpt-4o", 0, 0, 0, 0).unwrap();
        assert_eq!(cost, 0.0);
    }

    #[test]
    fn cost_calculation() {
        let t = PricingTable::default_table();
        // 1M input + 1M output at $2.50/$10.00 = $12.50
        let cost = t.cost_usd("gpt-4o", 1_000_000, 1_000_000, 0, 0).unwrap();
        assert!((cost - 12.50).abs() < 1e-9, "expected 12.50 got {cost}");
    }

    #[test]
    fn unknown_model_error() {
        let t = PricingTable::default_table();
        assert!(matches!(
            t.get("no-such-model"),
            Err(PricingError::UnknownModel(_))
        ));
    }

    #[test]
    fn runtime_extension() {
        let mut t = PricingTable::default_table();
        t.insert(
            "my-custom-model",
            ModelRates {
                input_per_1m_usd: 1.0,
                output_per_1m_usd: 2.0,
                cache_write_per_1m_usd: 0.0,
                cache_read_per_1m_usd: 0.0,
                provider: "custom",
                rate_source: "internal",
                rate_effective: "2025-11",
            },
        );
        assert!(t.get("my-custom-model").is_ok());
    }
}
