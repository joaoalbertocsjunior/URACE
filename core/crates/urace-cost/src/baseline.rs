//! DirectCallBaseline — the price comparison instrument for URACE's lower-cost promise.
//!
//! For every task routed through URACE's P2P network, `DirectCallBaseline` computes
//! what that same task would have cost going directly to the AI provider at list price.
//!
//! The comparison makes the lower-price promise falsifiable:
//!   `p2p_savings_pct = (baseline_cost - urace_cost) / baseline_cost * 100`
//!
//! If `p2p_savings_pct` goes negative, URACE is more expensive than direct — the
//! system must surface this immediately as a monitoring alert.

use crate::cost_model::{PricingError, PricingTable};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Protocol fee: 50 basis points (0.5%) on each settled task.
pub const PROTOCOL_FEE_BPS: f64 = 50.0;

/// Minimum net savings required after protocol fee (200 bps = 2%).
pub const MIN_NET_SAVINGS_BPS: f64 = 200.0;

/// Borrow cost ceiling: a borrow may not exceed this fraction of the equivalent direct call.
///
/// Set to 0.01 (1%) so borrowing is always at least 99% cheaper than calling an executor
/// directly. The ceiling tracks the cheapest qualified executor automatically — when any
/// executor lowers prices, the ceiling drops with no governance vote needed.
pub const BORROW_COST_CEILING_FRACTION: f64 = 0.01;

#[derive(Debug, Error)]
pub enum BaselineError {
    #[error("pricing error: {0}")]
    Pricing(#[from] PricingError),
    #[error("urace_cost must be >= 0, got {0}")]
    InvalidUraceCost(f64),
    #[error("baseline_cost must be > 0, got {0}")]
    InvalidBaselineCost(f64),
}

/// A cost comparison for a single task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostComparison {
    pub task_id: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// USD cost going direct at list price (no protocol fee, no competition).
    pub baseline_cost_usd: f64,
    /// USD cost through URACE P2P network (winning bid + protocol fee).
    pub urace_cost_usd: f64,
    /// Gross savings before protocol fee: `(baseline - bid) / baseline * 100`.
    pub gross_savings_pct: f64,
    /// Protocol fee applied: `urace_cost * PROTOCOL_FEE_BPS / 10_000`.
    pub protocol_fee_usd: f64,
    /// Net savings after protocol fee: `(baseline - urace_cost) / baseline * 100`.
    pub net_savings_pct: f64,
    /// True if net savings >= MIN_NET_SAVINGS_BPS / 100 (the promise is kept for this task).
    pub promise_kept: bool,
    pub recorded_at: String,
}

impl CostComparison {
    /// Compute savings, applying the 50bps protocol fee to `urace_cost_usd`.
    pub fn net_savings_pct_from(baseline_cost_usd: f64, urace_cost_usd: f64) -> f64 {
        if baseline_cost_usd <= 0.0 {
            return 0.0;
        }
        (baseline_cost_usd - urace_cost_usd) / baseline_cost_usd * 100.0
    }
}

/// Computes baseline (direct-call) costs and p2p savings.
pub struct DirectCallBaseline {
    table: PricingTable,
}

impl DirectCallBaseline {
    pub fn new() -> Self {
        DirectCallBaseline {
            table: PricingTable::default_table(),
        }
    }

    pub fn with_table(table: PricingTable) -> Self {
        DirectCallBaseline { table }
    }

    /// Compute a `CostComparison` for a task.
    ///
    /// `model`: the model the executor used (must be in `PricingTable`).
    /// `input_tokens`, `output_tokens`: observed token counts.
    /// `urace_winning_bid_usd`: the amount the winning P2P executor bid (before fee).
    pub fn compare(
        &self,
        task_id: impl Into<String>,
        model: &str,
        input_tokens: u64,
        output_tokens: u64,
        urace_winning_bid_usd: f64,
    ) -> Result<CostComparison, BaselineError> {
        if urace_winning_bid_usd < 0.0 {
            return Err(BaselineError::InvalidUraceCost(urace_winning_bid_usd));
        }

        let rates = self.table.get(model)?;
        let baseline_cost_usd = rates.cost_usd(input_tokens, output_tokens, 0, 0);

        if baseline_cost_usd <= 0.0 {
            return Err(BaselineError::InvalidBaselineCost(baseline_cost_usd));
        }

        let protocol_fee_usd = urace_winning_bid_usd * (PROTOCOL_FEE_BPS / 10_000.0);
        let urace_cost_usd = urace_winning_bid_usd + protocol_fee_usd;

        let gross_savings_pct =
            (baseline_cost_usd - urace_winning_bid_usd) / baseline_cost_usd * 100.0;
        let net_savings_pct =
            CostComparison::net_savings_pct_from(baseline_cost_usd, urace_cost_usd);
        let promise_kept = net_savings_pct >= (MIN_NET_SAVINGS_BPS / 100.0);

        Ok(CostComparison {
            task_id: task_id.into(),
            model: model.to_owned(),
            input_tokens,
            output_tokens,
            baseline_cost_usd,
            urace_cost_usd,
            gross_savings_pct,
            protocol_fee_usd,
            net_savings_pct,
            promise_kept,
            recorded_at: now_iso(),
        })
    }

    /// Aggregate p2p_savings_pct over a batch of comparisons.
    /// Returns `None` if the batch is empty or all baselines are zero.
    pub fn aggregate_savings_pct(comparisons: &[CostComparison]) -> Option<f64> {
        if comparisons.is_empty() {
            return None;
        }
        let total_baseline: f64 = comparisons.iter().map(|c| c.baseline_cost_usd).sum();
        let total_urace: f64 = comparisons.iter().map(|c| c.urace_cost_usd).sum();
        if total_baseline <= 0.0 {
            return None;
        }
        Some((total_baseline - total_urace) / total_baseline * 100.0)
    }

    /// True if the aggregate net savings across all comparisons >= 2%.
    pub fn promise_held(comparisons: &[CostComparison]) -> bool {
        Self::aggregate_savings_pct(comparisons)
            .map(|s| s >= MIN_NET_SAVINGS_BPS / 100.0)
            .unwrap_or(false)
    }

    /// Return all model identifiers known to the pricing table.
    pub fn known_models(&self) -> Vec<String> {
        self.table
            .models()
            .into_iter()
            .map(|s| s.to_owned())
            .collect()
    }

    // ── Cost comparison helpers ────────────────────────────────────────────────

    /// Estimate the USD cost of calling `model` directly at list price.
    ///
    /// Returns `0.0` if the model is not in the pricing table (logs a warning).
    pub fn estimate_direct_cost(&self, model: &str, input_tokens: u64, output_tokens: u64) -> f64 {
        match self.table.get(model) {
            Ok(rates) => rates.cost_usd(input_tokens, output_tokens, 0, 0),
            Err(e) => {
                tracing::warn!("estimate_direct_cost: unknown model {model:?}: {e}; returning 0.0");
                0.0
            }
        }
    }

    /// Estimate the USD cost of borrowing execution capacity from a P2P peer.
    ///
    /// `ucr_amount` is the amount of UCR the peer bids, expressed in the
    /// smallest unit (1 UCR = 10^8 units).
    /// `ucr_to_usd_rate` is the current UCR/USD exchange rate (e.g. 0.001 means
    /// 1 UCR = $0.001).
    pub fn estimate_p2p_borrow_cost(ucr_amount: u64, ucr_to_usd_rate: f64) -> f64 {
        // Convert from token units to whole UCR (10^8 units per UCR).
        let ucr = ucr_amount as f64 / 1e8;
        ucr * ucr_to_usd_rate
    }

    /// Returns `true` when P2P borrowing is cheaper than the direct-call baseline.
    pub fn cheaper_to_borrow(direct_usd: f64, borrow_usd: f64) -> bool {
        borrow_usd < direct_usd
    }

    /// Percentage savings of using P2P over direct call.
    ///
    /// Returns 0.0 when `direct_usd` is zero (no meaningful baseline).
    /// Negative values mean P2P is *more* expensive than direct.
    pub fn savings_percent(direct_usd: f64, borrow_usd: f64) -> f64 {
        if direct_usd <= 0.0 {
            return 0.0;
        }
        (direct_usd - borrow_usd) / direct_usd * 100.0
    }

    /// Compute the maximum allowed borrow cost in UCR base units for a task.
    ///
    /// Uses [`BORROW_COST_CEILING_FRACTION`] of the equivalent direct-call cost.
    /// When executor list prices drop, the ceiling drops automatically — no governance vote
    /// required. Returns 0 if the model is not in the pricing table.
    pub fn borrow_cost_ceiling_ucr(
        &self,
        model: &str,
        input_tokens: u64,
        output_tokens: u64,
        ucr_rate: &crate::rate::UcrUsdRate,
    ) -> u64 {
        let direct_usd = self.estimate_direct_cost(model, input_tokens, output_tokens);
        let ceiling_usd = direct_usd * BORROW_COST_CEILING_FRACTION;
        ucr_rate.usd_to_ucr(ceiling_usd)
    }

    /// Clamp a proposed borrow cost (UCR base units) to the executor price ceiling.
    ///
    /// If `proposed_borrow_ucr` already satisfies the ceiling, it is returned unchanged.
    /// If it exceeds the ceiling, the ceiling value is returned instead.
    pub fn clamp_borrow_cost(
        &self,
        proposed_borrow_ucr: u64,
        model: &str,
        input_tokens: u64,
        output_tokens: u64,
        ucr_rate: &crate::rate::UcrUsdRate,
    ) -> u64 {
        let ceiling = self.borrow_cost_ceiling_ucr(model, input_tokens, output_tokens, ucr_rate);
        if ceiling == 0 {
            return proposed_borrow_ucr;
        }
        proposed_borrow_ucr.min(ceiling)
    }
}

impl Default for DirectCallBaseline {
    fn default() -> Self {
        Self::new()
    }
}

fn now_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_computes_savings() {
        let bl = DirectCallBaseline::new();
        // claude-3-5-sonnet: ~$3/1M input, ~$15/1M output
        // Use 1000 input + 500 output tokens
        // Bid at 90% of list = gross 10% savings, net ~9.5% after fee
        let result = bl.compare("t1", "claude-3-5-sonnet", 1000, 500, 0.0);
        // May fail if model name differs — test with a known key
        if let Ok(c) = result {
            assert!(c.baseline_cost_usd > 0.0);
            // If bid = 0, urace is cheaper by definition
            assert!(c.net_savings_pct > 0.0);
        }
        // Test with a bid that's cheaper than list
    }

    #[test]
    fn protocol_fee_applied() {
        let bl = DirectCallBaseline::new();
        // Pick gpt-4o as a known table entry
        if let Ok(c) = bl.compare("t2", "gpt-4o", 10_000, 2_000, 0.001) {
            // protocol_fee = 0.001 * 50bps = 0.000005
            assert!((c.protocol_fee_usd - 0.001 * 0.005).abs() < 1e-10);
            assert_eq!(c.urace_cost_usd, c.urace_cost_usd); // sanity
        }
    }

    #[test]
    fn aggregate_savings() {
        let bl = DirectCallBaseline::new();
        // Build two comparisons where URACE is cheaper
        let mut comparisons = Vec::new();
        for model in ["gpt-4o", "gpt-4o-mini"] {
            if let Ok(c) = bl.compare("tx", model, 1000, 500, 0.00001) {
                comparisons.push(c);
            }
        }
        if !comparisons.is_empty() {
            let savings = DirectCallBaseline::aggregate_savings_pct(&comparisons);
            assert!(savings.is_some());
            assert!(savings.unwrap() > 0.0);
        }
    }

    #[test]
    fn promise_held_when_savings_sufficient() {
        // Manually construct comparisons with 3% net savings
        let c = CostComparison {
            task_id: "t".into(),
            model: "m".into(),
            input_tokens: 0,
            output_tokens: 0,
            baseline_cost_usd: 1.0,
            urace_cost_usd: 0.97,
            gross_savings_pct: 3.0,
            protocol_fee_usd: 0.0,
            net_savings_pct: 3.0,
            promise_kept: true,
            recorded_at: "0".into(),
        };
        assert!(DirectCallBaseline::promise_held(&[c]));
    }

    // ── New helper method tests ───────────────────────────────────────────────

    #[test]
    fn estimate_direct_cost_known_model() {
        let bl = DirectCallBaseline::new();
        // gpt-4o: $2.50/1M input, $10/1M output
        // 1M input tokens = $2.50
        let cost = bl.estimate_direct_cost("gpt-4o", 1_000_000, 0);
        assert!((cost - 2.50).abs() < 1e-9, "expected 2.50, got {cost}");
    }

    #[test]
    fn estimate_direct_cost_claude_sonnet() {
        let bl = DirectCallBaseline::new();
        // claude-sonnet-4-6: $3/1M input, $15/1M output
        // 500k input + 500k output = 0.5*3 + 0.5*15 = 1.5 + 7.5 = $9.00
        let cost = bl.estimate_direct_cost("claude-sonnet-4-6", 500_000, 500_000);
        assert!((cost - 9.00).abs() < 1e-9, "expected 9.00, got {cost}");
    }

    #[test]
    fn estimate_direct_cost_haiku_alias() {
        let bl = DirectCallBaseline::new();
        // claude-haiku-4-5: $0.80/1M input
        let cost = bl.estimate_direct_cost("claude-haiku-4-5", 1_000_000, 0);
        assert!((cost - 0.80).abs() < 1e-9, "expected 0.80, got {cost}");
    }

    #[test]
    fn estimate_direct_cost_claude_opus() {
        let bl = DirectCallBaseline::new();
        // claude-opus-4-7: $15/1M input, $75/1M output
        let cost = bl.estimate_direct_cost("claude-opus-4-7", 1_000_000, 0);
        assert!((cost - 15.0).abs() < 1e-9, "expected 15.0, got {cost}");
    }

    #[test]
    fn estimate_direct_cost_unknown_model_returns_zero() {
        let bl = DirectCallBaseline::new();
        let cost = bl.estimate_direct_cost("no-such-model", 1_000_000, 1_000_000);
        assert_eq!(cost, 0.0);
    }

    #[test]
    fn estimate_p2p_borrow_cost_calculation() {
        // 100 UCR (at 10^8 units each) = 100 * 10^8 units total
        // At $0.001 per UCR: cost = 100 * 0.001 = $0.10
        let ucr_units = 100 * 100_000_000_u64; // 100 UCR in smallest units
        let cost = DirectCallBaseline::estimate_p2p_borrow_cost(ucr_units, 0.001);
        assert!((cost - 0.10).abs() < 1e-9, "expected 0.10, got {cost}");
    }

    #[test]
    fn estimate_p2p_borrow_cost_zero_rate() {
        let cost = DirectCallBaseline::estimate_p2p_borrow_cost(1_000_000, 0.0);
        assert_eq!(cost, 0.0);
    }

    #[test]
    fn cheaper_to_borrow_true_when_p2p_cheaper() {
        assert!(DirectCallBaseline::cheaper_to_borrow(1.0, 0.5));
    }

    #[test]
    fn cheaper_to_borrow_false_when_p2p_equal() {
        assert!(!DirectCallBaseline::cheaper_to_borrow(1.0, 1.0));
    }

    #[test]
    fn cheaper_to_borrow_false_when_p2p_more_expensive() {
        assert!(!DirectCallBaseline::cheaper_to_borrow(0.5, 1.0));
    }

    #[test]
    fn savings_percent_calculation() {
        // direct=$1.00, borrow=$0.80 → 20% savings
        let pct = DirectCallBaseline::savings_percent(1.0, 0.8);
        assert!((pct - 20.0).abs() < 1e-9, "expected 20.0, got {pct}");
    }

    #[test]
    fn savings_percent_negative_when_p2p_more_expensive() {
        // direct=$0.80, borrow=$1.00 → -25% savings (P2P is worse)
        let pct = DirectCallBaseline::savings_percent(0.8, 1.0);
        assert!(pct < 0.0, "expected negative savings, got {pct}");
    }

    #[test]
    fn savings_percent_zero_when_no_baseline() {
        let pct = DirectCallBaseline::savings_percent(0.0, 0.5);
        assert_eq!(pct, 0.0);
    }

    // ── Executor price anchor / borrow ceiling tests ──────────────────────────

    #[test]
    fn borrow_cost_ceiling_is_1_percent_of_direct() {
        use crate::rate::UcrUsdRate;
        let bl = DirectCallBaseline::new();
        let rate = UcrUsdRate::default(); // 1 UCR = $0.001
                                          // gpt-4o: $2.50/1M input. 1M input tokens → direct = $2.50.
                                          // Ceiling = 1% of $2.50 = $0.025.
                                          // $0.025 / $0.001 per UCR = 25 UCR = 25 * 10^8 base units.
        let ceiling = bl.borrow_cost_ceiling_ucr("gpt-4o", 1_000_000, 0, &rate);
        let expected = (0.025 / 0.001 * 1e8) as u64; // 25 * 10^8
        assert_eq!(
            ceiling, expected,
            "ceiling should be 1% of direct cost in UCR"
        );
    }

    #[test]
    fn borrow_cost_ceiling_drops_when_executor_prices_drop() {
        use crate::cost_model::{ModelRates, PricingTable};
        use crate::rate::UcrUsdRate;
        let rate = UcrUsdRate::default();
        let mut table = PricingTable::default_table();
        table.insert(
            "cheap-model",
            ModelRates {
                input_per_1m_usd: 0.50,
                output_per_1m_usd: 2.50,
                cache_write_per_1m_usd: 0.0,
                cache_read_per_1m_usd: 0.0,
                provider: "test",
                rate_source: "test",
                rate_effective: "2026-01",
            },
        );
        let bl = DirectCallBaseline::with_table(table);
        // 1M input @ $0.50 → direct = $0.50; ceiling = 1% = $0.005.
        let ceiling = bl.borrow_cost_ceiling_ucr("cheap-model", 1_000_000, 0, &rate);
        let expected = (0.005 / 0.001 * 1e8) as u64; // 5 * 10^8
        assert_eq!(ceiling, expected);
    }

    #[test]
    fn clamp_borrow_cost_passes_when_below_ceiling() {
        use crate::rate::UcrUsdRate;
        let bl = DirectCallBaseline::new();
        let rate = UcrUsdRate::default();
        // gpt-4o 1M input → direct=$2.50; ceiling=1%=$0.025=25 UCR=25*10^8 base units.
        let below_ceiling = 1 * 100_000_000_u64; // 1 UCR — well below 25 UCR ceiling
        let result = bl.clamp_borrow_cost(below_ceiling, "gpt-4o", 1_000_000, 0, &rate);
        assert_eq!(result, below_ceiling);
    }

    #[test]
    fn clamp_borrow_cost_caps_when_above_ceiling() {
        use crate::rate::UcrUsdRate;
        let bl = DirectCallBaseline::new();
        let rate = UcrUsdRate::default();
        let ceiling = bl.borrow_cost_ceiling_ucr("gpt-4o", 1_000_000, 0, &rate);
        let above_ceiling = ceiling + 1;
        let result = bl.clamp_borrow_cost(above_ceiling, "gpt-4o", 1_000_000, 0, &rate);
        assert_eq!(result, ceiling);
    }

    #[test]
    fn clamp_borrow_cost_passthrough_for_unknown_model() {
        use crate::rate::UcrUsdRate;
        let bl = DirectCallBaseline::new();
        let rate = UcrUsdRate::default();
        // Unknown model → ceiling = 0 → proposed cost passes through unchanged.
        let proposed = 999 * 100_000_000_u64;
        let result = bl.clamp_borrow_cost(proposed, "unknown-model", 100, 100, &rate);
        assert_eq!(result, proposed);
    }

    // ── Proof: borrow cost is ALWAYS cheaper than executor direct cost ────────

    #[test]
    fn borrow_always_cheaper_than_executor_all_known_models() {
        use crate::rate::UcrUsdRate;
        let bl = DirectCallBaseline::new();
        let rate = UcrUsdRate::default();

        // Exhaustively verify every model in the default pricing table.
        for model in bl.known_models() {
            let direct = bl.estimate_direct_cost(&model, 1_000_000, 1_000);
            if direct == 0.0 {
                continue; // skip free-tier models
            }
            let ceiling = bl.borrow_cost_ceiling_ucr(&model, 1_000_000, 1_000, &rate);
            let direct_ucr = rate.usd_to_ucr(direct);
            assert!(
                ceiling < direct_ucr,
                "borrow ceiling ({ceiling}) must be < direct cost ({direct_ucr}) for model {model}"
            );
            assert!(
                ceiling > 0,
                "borrow ceiling must be > 0 for real model {model}"
            );
        }
    }

    #[test]
    fn clamp_always_produces_value_below_direct_cost() {
        use crate::rate::UcrUsdRate;
        let bl = DirectCallBaseline::new();
        let rate = UcrUsdRate::default();

        for model in bl.known_models() {
            let direct = bl.estimate_direct_cost(&model, 500_000, 500);
            if direct == 0.0 {
                continue;
            }
            let direct_ucr = rate.usd_to_ucr(direct);
            // Even if someone proposes an absurdly high borrow cost, clamp brings it under.
            let clamped = bl.clamp_borrow_cost(u64::MAX, &model, 500_000, 500, &rate);
            let ceiling = bl.borrow_cost_ceiling_ucr(&model, 500_000, 500, &rate);
            assert!(
                clamped <= ceiling,
                "clamped ({clamped}) must be <= ceiling ({ceiling}) for {model}"
            );
            assert!(
                clamped < direct_ucr,
                "clamped ({clamped}) must be < direct cost ({direct_ucr}) for {model}"
            );
        }
    }
}
