//! Compound savings stack — tracks all saving sources for a single task execution.
//!
//! # Design
//! Savings from multiple sources compound multiplicatively, not additively.
//! If cache saves 100%, model selection saves 80%, and token optimisation saves
//! 20%, the total saving is NOT 200% — it's the fraction of cost remaining:
//!
//! ```text
//! remaining = (1 - cache_hit_pct/100)
//!           * (1 - model_discount_pct/100)
//!           * (1 - provider_competition_pct/100)
//!           * (1 - p2p_discount_pct/100)
//!           * (1 - token_savings_pct/100)
//! total_savings_pct = (1 - remaining) * 100
//! ```
//!
//! A `cache_hit = true` short-circuits the whole stack: `total_savings_pct = 100`.
//!
//! # Baseline cost
//! `baseline_usd` computes the cost of executing the task on the reference model
//! (Sonnet) at standard API prices using the compiled `PricingTable`.

use crate::cost_model::PricingTable;

/// Compound savings stack for one task execution.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct SavingsStack {
    /// True when the result was served from the local result cache (100% saving).
    pub cache_hit: bool,
    /// Percentage saved vs Sonnet via model downgrade (0–100 for Haiku, negative for Opus).
    pub model_discount_pct: f64,
    /// Percentage saved from Claude-vs-Codex provider competition (0 when only one available).
    pub provider_competition_pct: f64,
    /// Percentage saved vs direct API via P2P borrow (0 when no peers available).
    pub p2p_discount_pct: f64,
    /// Percentage of tokens eliminated by prompt compression.
    pub token_savings_pct: f64,
    /// Quality boost from dual-planner (0.0 when single provider, up to 0.30).
    pub compound_quality_boost: f64,
    // ── PR-J: peg-aware accounting fields ─────────────────────────────────────
    /// Borrow price in UCR base units for this task (None when served from cache or locally).
    #[serde(default)]
    pub borrow_price_ucr: Option<u64>,
    /// Executor direct-call cost reference in UCR base units.
    #[serde(default)]
    pub executor_cost_ref_ucr: Option<u64>,
    /// Lightning sats per UCR base unit at recording time (snapshot of peg rate).
    #[serde(default)]
    pub peg_rate_snapshot: Option<u64>,
    /// Real money saved: `(executor_cost_ref_ucr - borrow_price_ucr) * peg_rate_snapshot`.
    #[serde(default)]
    pub real_money_saved_sats: Option<u64>,
}

impl SavingsStack {
    /// Compute the total compound savings percentage.
    ///
    /// Returns a value in `[0.0, 100.0]` (clamped; can't save more than 100%).
    ///
    /// # Formula
    /// ```text
    /// remaining = Π(1 - discount_i/100)
    /// total_savings_pct = (1 - remaining) × 100
    /// ```
    ///
    /// A cache hit always returns 100.0.
    pub fn total_savings_pct(&self) -> f64 {
        if self.cache_hit {
            return 100.0;
        }

        let remaining = (1.0 - self.model_discount_pct / 100.0)
            * (1.0 - self.provider_competition_pct / 100.0)
            * (1.0 - self.p2p_discount_pct / 100.0)
            * (1.0 - self.token_savings_pct / 100.0);

        // Clamp to [0, 100]: can't save more than 100% or have negative savings
        // represented as a positive percentage (negative means we paid more than
        // baseline, which is tracked separately).
        let savings = (1.0 - remaining) * 100.0;
        savings.clamp(0.0, 100.0)
    }

    /// Effectiveness multiplier from dual-planner quality boost.
    ///
    /// Single provider = 1.0 (no quality boost).
    /// Dual provider = 1.0 + compound_quality_boost, capped at 1.30.
    pub fn effectiveness_multiplier(&self) -> f64 {
        (1.0 + self.compound_quality_boost).min(1.30)
    }

    /// Combined value score: cost savings fraction × effectiveness multiplier.
    pub fn value_score(&self) -> f64 {
        let cost_factor = 1.0 - self.total_savings_pct() / 100.0;
        // Invert cost_factor: more savings = lower remaining cost = higher value.
        // Value = (1 - remaining_cost_fraction) × effectiveness.
        (1.0 - cost_factor) * self.effectiveness_multiplier()
    }

    /// Human-readable summary of savings and quality.
    pub fn summary(&self) -> String {
        if self.cache_hit {
            return "cache hit — 100% cost saving".to_string();
        }
        let savings = self.total_savings_pct();
        let quality_pct = (self.compound_quality_boost * 100.0).round() as i64;
        if quality_pct > 0 {
            format!("saved {savings:.0}% cost, +{quality_pct}% quality vs direct call")
        } else {
            format!("saved {savings:.0}% cost vs direct call")
        }
    }

    /// Compute the baseline USD cost — what the task would have cost on the
    /// reference Sonnet model at standard API prices.
    ///
    /// Uses `in_tok` input tokens and `out_tok` output tokens.
    /// Falls back to a conservative estimate if the model is not in the table.
    pub fn baseline_usd(&self, model: &str, in_tok: u64, out_tok: u64) -> f64 {
        let table = PricingTable::default_table();
        // Use Sonnet as the reference baseline (standardises the baseline regardless
        // of which model was actually selected).
        // Fall back to the given model, then to hardcoded Sonnet rates.
        if let Ok(r) = table.get("claude-sonnet-4-6") {
            return r.cost_usd(in_tok, out_tok, 0, 0);
        }
        if let Ok(r) = table.get(model) {
            return r.cost_usd(in_tok, out_tok, 0, 0);
        }
        // Last resort: 3.00/15.00 per 1M (Sonnet pricing).
        let m = 1_000_000.0_f64;
        in_tok as f64 / m * 3.00 + out_tok as f64 / m * 15.00
    }

    /// Compute the actual USD cost after applying compound savings.
    ///
    /// `baseline` should be from `self.baseline_usd(...)`.
    pub fn actual_usd(&self, baseline: f64) -> f64 {
        let savings_fraction = self.total_savings_pct() / 100.0;
        (baseline * (1.0 - savings_fraction)).max(0.0)
    }

    /// Construct a stack representing a cache hit (100% saving, no other components).
    pub fn cache_hit() -> Self {
        SavingsStack {
            cache_hit: true,
            ..Default::default()
        }
    }

    /// Compute the real money saved in satoshis from the peg-aware fields.
    ///
    /// Returns `None` when any required field is absent.
    pub fn compute_real_money_saved_sats(&self) -> Option<u64> {
        let borrow = self.borrow_price_ucr?;
        let exec_ref = self.executor_cost_ref_ucr?;
        let peg = self.peg_rate_snapshot?;
        let saved_ucr = exec_ref.saturating_sub(borrow);
        Some(saved_ucr.saturating_mul(peg))
    }

    /// Borrow cost as a percentage of executor direct-call reference cost.
    ///
    /// Returns `None` when peg-aware fields are absent.
    /// Target: ≤ 10% (BORROW_COST_CEILING_FRACTION).
    pub fn savings_vs_executor_pct(&self) -> Option<f64> {
        let borrow = self.borrow_price_ucr?;
        let exec_ref = self.executor_cost_ref_ucr?;
        if exec_ref == 0 {
            return None;
        }
        Some(borrow as f64 / exec_ref as f64 * 100.0)
    }

    /// Construct a stack with model and token savings only (no cache hit, no P2P).
    pub fn local_only(model_discount_pct: f64, token_savings_pct: f64) -> Self {
        SavingsStack {
            cache_hit: false,
            model_discount_pct,
            provider_competition_pct: 0.0,
            p2p_discount_pct: 0.0,
            token_savings_pct,
            compound_quality_boost: 0.0,
            borrow_price_ucr: None,
            executor_cost_ref_ucr: None,
            peg_rate_snapshot: None,
            real_money_saved_sats: None,
        }
    }

    /// Construct a full stack with all saving sources.
    pub fn full(
        cache_hit: bool,
        model_discount_pct: f64,
        p2p_discount_pct: f64,
        token_savings_pct: f64,
    ) -> Self {
        SavingsStack {
            cache_hit,
            model_discount_pct,
            provider_competition_pct: 0.0,
            p2p_discount_pct,
            token_savings_pct,
            compound_quality_boost: 0.0,
            borrow_price_ucr: None,
            executor_cost_ref_ucr: None,
            peg_rate_snapshot: None,
            real_money_saved_sats: None,
        }
    }

    /// Construct a full stack with all layers including provider competition and quality boost.
    pub fn compound(
        cache_hit: bool,
        model_discount_pct: f64,
        provider_competition_pct: f64,
        p2p_discount_pct: f64,
        token_savings_pct: f64,
        compound_quality_boost: f64,
    ) -> Self {
        SavingsStack {
            cache_hit,
            model_discount_pct,
            provider_competition_pct,
            p2p_discount_pct,
            token_savings_pct,
            compound_quality_boost: compound_quality_boost.clamp(0.0, 0.30),
            borrow_price_ucr: None,
            executor_cost_ref_ucr: None,
            peg_rate_snapshot: None,
            real_money_saved_sats: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_hit_saves_100_pct() {
        let s = SavingsStack::cache_hit();
        assert_eq!(s.total_savings_pct(), 100.0);
    }

    #[test]
    fn zero_discounts_saves_nothing() {
        let s = SavingsStack::default();
        assert_eq!(s.total_savings_pct(), 0.0);
    }

    #[test]
    fn model_discount_only() {
        let s = SavingsStack::local_only(80.0, 0.0); // Haiku: 80% off
                                                     // Remaining: (1 - 0.80) = 0.20 → 80% savings
        assert!((s.total_savings_pct() - 80.0).abs() < 1e-10);
    }

    #[test]
    fn compound_model_and_tokens() {
        // 80% model + 20% token = 1 - (0.20 × 0.80) = 1 - 0.16 = 84%
        let s = SavingsStack::local_only(80.0, 20.0);
        let expected = (1.0 - 0.20 * 0.80) * 100.0;
        assert!((s.total_savings_pct() - expected).abs() < 1e-9);
    }

    #[test]
    fn p2p_adds_to_compound_stack() {
        // 50% model + 30% P2P + 10% tokens
        let s = SavingsStack::full(false, 50.0, 30.0, 10.0);
        let remaining = 0.50 * 0.70 * 0.90;
        let expected = (1.0 - remaining) * 100.0;
        assert!((s.total_savings_pct() - expected).abs() < 1e-9);
    }

    #[test]
    fn total_savings_clamped_at_100() {
        // 110% model discount is nonsensical but should not overflow.
        let s = SavingsStack {
            cache_hit: false,
            model_discount_pct: 110.0,
            provider_competition_pct: 0.0,
            p2p_discount_pct: 0.0,
            token_savings_pct: 0.0,
            compound_quality_boost: 0.0,
            ..Default::default()
        };
        assert_eq!(s.total_savings_pct(), 100.0);
    }

    #[test]
    fn compound_all_layers() {
        // 50% model + 20% provider competition + 30% P2P + 10% tokens
        let s = SavingsStack::compound(false, 50.0, 20.0, 30.0, 10.0, 0.0);
        let remaining = 0.50 * 0.80 * 0.70 * 0.90;
        let expected = (1.0 - remaining) * 100.0;
        assert!((s.total_savings_pct() - expected).abs() < 1e-9);
    }

    #[test]
    fn effectiveness_multiplier_single_provider() {
        let s = SavingsStack::default(); // quality boost = 0
        assert!((s.effectiveness_multiplier() - 1.0).abs() < 1e-10);
    }

    #[test]
    fn effectiveness_multiplier_dual_provider_capped() {
        let s = SavingsStack {
            compound_quality_boost: 0.50,
            ..Default::default()
        };
        // Should be capped at 1.30
        assert!((s.effectiveness_multiplier() - 1.30).abs() < 1e-10);
    }

    #[test]
    fn effectiveness_multiplier_dual_provider_typical() {
        let s = SavingsStack {
            compound_quality_boost: 0.20,
            ..Default::default()
        };
        assert!((s.effectiveness_multiplier() - 1.20).abs() < 1e-10);
    }

    #[test]
    fn summary_cache_hit() {
        let s = SavingsStack::cache_hit();
        assert!(s.summary().contains("100%"));
    }

    #[test]
    fn summary_savings_with_quality_boost() {
        let s = SavingsStack {
            model_discount_pct: 80.0,
            compound_quality_boost: 0.18,
            ..Default::default()
        };
        let sum = s.summary();
        assert!(sum.contains("saved"), "summary={sum}");
        assert!(sum.contains("quality"), "summary={sum}");
    }

    #[test]
    fn baseline_usd_nonzero() {
        let s = SavingsStack::default();
        let baseline = s.baseline_usd("claude-sonnet-4-6", 1_000, 500);
        assert!(baseline > 0.0, "baseline should be positive");
    }

    #[test]
    fn actual_usd_less_than_baseline_on_savings() {
        let s = SavingsStack::local_only(80.0, 20.0);
        let baseline = s.baseline_usd("claude-sonnet-4-6", 1_000, 500);
        let actual = s.actual_usd(baseline);
        assert!(
            actual < baseline,
            "actual {actual} should be < baseline {baseline}"
        );
    }

    #[test]
    fn actual_usd_zero_on_cache_hit() {
        let s = SavingsStack::cache_hit();
        let baseline = s.baseline_usd("claude-sonnet-4-6", 10_000, 2_000);
        let actual = s.actual_usd(baseline);
        assert_eq!(actual, 0.0);
    }

    // ── PR-J: peg-aware accounting tests ─────────────────────────────────────

    #[test]
    fn compute_real_money_saved_sats_with_peg() {
        // 1000 UCR units × peg_rate=10 = 10_000 sats saved when borrow=0, exec_ref=1000.
        let s = SavingsStack {
            borrow_price_ucr: Some(0),
            executor_cost_ref_ucr: Some(1000),
            peg_rate_snapshot: Some(10),
            ..Default::default()
        };
        assert_eq!(s.compute_real_money_saved_sats(), Some(10_000));
    }

    #[test]
    fn compute_real_money_saved_sats_at_10pct_ceiling() {
        // exec_ref=1000, borrow=100 (10% of exec) → saved=900; 900*10=9000 sats.
        let s = SavingsStack {
            borrow_price_ucr: Some(100),
            executor_cost_ref_ucr: Some(1000),
            peg_rate_snapshot: Some(10),
            ..Default::default()
        };
        assert_eq!(s.compute_real_money_saved_sats(), Some(9_000));
    }

    #[test]
    fn compute_real_money_saved_sats_absent_when_fields_missing() {
        let s = SavingsStack::default();
        assert!(s.compute_real_money_saved_sats().is_none());
    }

    #[test]
    fn savings_vs_executor_pct_at_10pct_ceiling() {
        let s = SavingsStack {
            borrow_price_ucr: Some(100),
            executor_cost_ref_ucr: Some(1000),
            ..Default::default()
        };
        let pct = s.savings_vs_executor_pct().unwrap();
        assert!((pct - 10.0).abs() < 1e-9, "expected 10%, got {pct}");
    }

    #[test]
    fn savings_vs_executor_pct_none_when_missing() {
        let s = SavingsStack::default();
        assert!(s.savings_vs_executor_pct().is_none());
    }
}
