//! Smart model selection — pick the cheapest model that satisfies the task.
//!
//! # Savings impact
//! Routing low-complexity tasks to Haiku instead of Sonnet saves ~80% per token
//! on that tier. This is the second layer of the compound savings stack.
//!
//! # Selection rules
//! | Condition                      | Model selected          |
//! |--------------------------------|-------------------------|
//! | `budget_usd < 0.001`           | `claude-haiku-4-5`      |
//! | `complexity < 0.3`             | `claude-haiku-4-5`      |
//! | `0.3 ≤ complexity < 0.7`       | `claude-sonnet-4-6`     |
//! | `complexity ≥ 0.7`             | `claude-opus-4-7`       |
//!
//! Budget overrides complexity: a task with complexity 0.9 but only $0.0005
//! remaining budget still gets Haiku, because Opus would exceed the budget.

/// Haiku model — cheapest tier (~80% cheaper than Sonnet).
pub const MODEL_HAIKU: &str = "claude-haiku-4-5";
/// Sonnet model — default mid-tier.
pub const MODEL_SONNET: &str = "claude-sonnet-4-6";
/// Opus model — most capable, highest cost.
pub const MODEL_OPUS: &str = "claude-opus-4-7";

/// Budget threshold below which we always downgrade to Haiku.
pub const BUDGET_FLOOR_USD: f64 = 0.001;

/// Select the appropriate Claude model for a task.
///
/// # Arguments
/// * `task_complexity` — 0.0 (trivial) to 1.0 (most complex).
/// * `budget_usd` — remaining budget in USD.  Values < `BUDGET_FLOOR_USD`
///   force Haiku regardless of complexity.
///
/// # Returns
/// A `'static str` model ID.
pub fn select_model(task_complexity: f64, budget_usd: f64) -> &'static str {
    // Budget gate: never use Sonnet or Opus when budget is very tight.
    if budget_usd < BUDGET_FLOOR_USD {
        return MODEL_HAIKU;
    }

    if task_complexity < 0.3 {
        MODEL_HAIKU
    } else if task_complexity < 0.7 {
        MODEL_SONNET
    } else {
        MODEL_OPUS
    }
}

/// Estimate the percentage cost discount from model selection relative to the
/// default (Sonnet).
///
/// Returns `0.0` when Sonnet is selected (the reference), positive when
/// a cheaper model is selected, and negative when Opus is selected.
pub fn model_discount_pct(model: &str) -> f64 {
    match model {
        MODEL_HAIKU => 80.0,   // ~80% cheaper than Sonnet
        MODEL_SONNET => 0.0,   // reference
        MODEL_OPUS => -300.0,  // roughly 4× Sonnet price — a "negative discount"
        _ => 0.0,              // unknown model → no discount assumed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_complexity_uses_haiku() {
        assert_eq!(select_model(0.1, 1.0), MODEL_HAIKU);
        assert_eq!(select_model(0.0, 1.0), MODEL_HAIKU);
        assert_eq!(select_model(0.299, 1.0), MODEL_HAIKU);
    }

    #[test]
    fn mid_complexity_uses_sonnet() {
        assert_eq!(select_model(0.3, 1.0), MODEL_SONNET);
        assert_eq!(select_model(0.5, 1.0), MODEL_SONNET);
        assert_eq!(select_model(0.699, 1.0), MODEL_SONNET);
    }

    #[test]
    fn high_complexity_uses_opus() {
        assert_eq!(select_model(0.7, 1.0), MODEL_OPUS);
        assert_eq!(select_model(1.0, 1.0), MODEL_OPUS);
    }

    #[test]
    fn budget_below_floor_always_haiku() {
        // Even with complexity 1.0 (Opus territory), budget < floor forces Haiku.
        assert_eq!(select_model(1.0, 0.0005), MODEL_HAIKU);
        assert_eq!(select_model(0.8, 0.0), MODEL_HAIKU);
        assert_eq!(select_model(0.5, 0.0009), MODEL_HAIKU);
    }

    #[test]
    fn budget_at_floor_uses_complexity() {
        // Exactly at floor: budget is not below threshold.
        assert_eq!(select_model(0.8, BUDGET_FLOOR_USD), MODEL_OPUS);
        assert_eq!(select_model(0.4, BUDGET_FLOOR_USD), MODEL_SONNET);
    }

    #[test]
    fn model_discount_values() {
        assert!((model_discount_pct(MODEL_HAIKU) - 80.0).abs() < 1e-10);
        assert_eq!(model_discount_pct(MODEL_SONNET), 0.0);
        assert!(model_discount_pct(MODEL_OPUS) < 0.0);
    }
}
