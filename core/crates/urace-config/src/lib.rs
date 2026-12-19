//! Shared config parameter types accessible to all URACE leaf crates.
//!
//! These are standalone leaf types with serde defaults. `urace/src/config.rs`
//! owns the full `RuntimeConfig` which embeds or mirrors these. Leaf crates
//! (`urace-executor`, `urace-goals`, `urace-work`) can depend on this crate
//! without introducing circular dependencies on `urace`.

pub mod auto_approval;
pub use auto_approval::{AutoApprovalDecision, AutoApprovalPolicy, AutoApprover};

use serde::{Deserialize, Serialize};

/// Resilience parameters: circuit breaker thresholds and retry stages.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ResilienceParams {
    pub circuit_breaker_failure_threshold: u32,
    pub circuit_breaker_reset_timeout_secs: u64,
    pub rate_limit_initial_backoff_secs: u64,
    pub network_error_max_attempts: u32,
}

impl Default for ResilienceParams {
    fn default() -> Self {
        ResilienceParams {
            circuit_breaker_failure_threshold: 5,
            circuit_breaker_reset_timeout_secs: 60,
            rate_limit_initial_backoff_secs: 120,
            network_error_max_attempts: 8,
        }
    }
}

/// Executor-level parameters used by dispatch and output validation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ExecutorParams {
    pub request_timeout_secs: u64,
    pub max_output_bytes: usize,
    pub semantic_injection_check: bool,
    pub intent_confidence_threshold: f32,
}

impl Default for ExecutorParams {
    fn default() -> Self {
        ExecutorParams {
            request_timeout_secs: 120,
            max_output_bytes: 1_048_576,
            semantic_injection_check: true,
            intent_confidence_threshold: 0.7,
        }
    }
}

/// Network-level parameters used by work routing and bid rate limiting.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkParams {
    pub max_bids_per_peer_per_window: usize,
    pub bid_rate_window_secs: u64,
}

impl Default for NetworkParams {
    fn default() -> Self {
        NetworkParams {
            max_bids_per_peer_per_window: 100,
            bid_rate_window_secs: 60,
        }
    }
}

/// Auto-tuner parameters including per-axis toggles and anti-thrashing guards.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoTuneParams {
    pub quality_threshold: bool,
    pub stuck_goal_timeout: bool,
    pub max_concurrent_tasks: bool,
    pub mint_rate: bool,
    pub model_selection: bool,
    pub market_priority_boost: bool,
    pub decay: f64,
    pub prior_weight: f64,
    /// Minimum observations before auto-tuner adjusts a parameter. Default 5.
    pub min_observations: u32,
    /// Minimum cycles between successive adjustments (dampening). Default 10.
    pub adjustment_interval_cycles: u32,
    /// Minimum relative change (%) required to trigger an adjustment. Default 5.0.
    pub change_threshold_pct: f64,
}

impl Default for AutoTuneParams {
    fn default() -> Self {
        AutoTuneParams {
            quality_threshold: true,
            stuck_goal_timeout: true,
            max_concurrent_tasks: true,
            mint_rate: true,
            model_selection: true,
            market_priority_boost: true,
            decay: 0.99,
            prior_weight: 10.0,
            min_observations: 5,
            adjustment_interval_cycles: 10,
            change_threshold_pct: 5.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_config_fields_have_serde_defaults() {
        serde_json::from_str::<ResilienceParams>("{}").expect("ResilienceParams: all fields need defaults");
        serde_json::from_str::<ExecutorParams>("{}").expect("ExecutorParams: all fields need defaults");
        serde_json::from_str::<NetworkParams>("{}").expect("NetworkParams: all fields need defaults");
        serde_json::from_str::<AutoTuneParams>("{}").expect("AutoTuneParams: all fields need defaults");
    }

    #[test]
    fn resilience_defaults_match_spec() {
        let p = ResilienceParams::default();
        assert_eq!(p.circuit_breaker_failure_threshold, 5);
        assert_eq!(p.circuit_breaker_reset_timeout_secs, 60);
    }

    #[test]
    fn auto_tune_anti_thrashing_defaults() {
        let p = AutoTuneParams::default();
        assert_eq!(p.min_observations, 5);
        assert_eq!(p.adjustment_interval_cycles, 10);
        assert!((p.change_threshold_pct - 5.0).abs() < 1e-9);
    }
}
