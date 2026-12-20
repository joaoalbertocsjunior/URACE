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

/// Preferred settlement rail for peg enforcement.
///
/// `Evm` (stablecoin) is the default: micro-transactions settle on-chain against
/// USDC/USDT where 1 UCR base unit = 1 microUSDC ($0.000001).
/// `Lightning` is used for bulk aggregated settlement only (above `lightning_bulk_threshold_units`).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PegRail {
    /// EVM stablecoin — default for micro-transactions. 1 base unit = 1 microUSDC.
    #[default]
    Evm,
    /// Lightning BTC — bulk/aggregated settlement only.
    Lightning,
    Both,
}

/// Peg configuration — UCR is pegged to EVM stablecoins (primary) and Lightning BTC (bulk).
///
/// Stablecoin is primary because feature borrow prices are micro-values ($0.001–$0.25)
/// that map cleanly to stablecoin micro-units. Lightning is reserved for bulk settlement
/// above `lightning_bulk_threshold_units` where on-chain fees are amortised.
///
/// Changing `lightning_sats_per_ucr_unit` or `stablecoin_units_per_ucr_unit` via
/// governance requires waiting `peg_change_timelock_epochs` before activation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PegConfig {
    /// Satoshis per UCR base unit. Used for bulk Lightning settlement only.
    pub lightning_sats_per_ucr_unit: u64,
    /// Stablecoin smallest units per UCR base unit.
    /// Default: 1 (1 base unit = 1 microUSDC = $0.000001 at USDC 6-decimal scale).
    pub stablecoin_units_per_ucr_unit: u64,
    /// Preferred settlement rail. Default: Evm (stablecoin primary).
    pub preferred_rail: PegRail,
    /// Minimum UCR base units for Lightning settlement — amounts below this settle on EVM.
    /// Default: 100_000_000 (1 UCR = $100 at reference peg) to amortise Lightning fees.
    pub lightning_bulk_threshold_units: u64,
    /// Governance proposals to change the peg rate must wait this many epochs before activating.
    pub peg_change_timelock_epochs: u64,
    /// Pre-fund the genesis pool with this many UCR base units on first mint (0 = no seeding).
    pub genesis_pool_units: u64,
}

impl Default for PegConfig {
    fn default() -> Self {
        PegConfig {
            lightning_sats_per_ucr_unit: 1,
            stablecoin_units_per_ucr_unit: 1,
            preferred_rail: PegRail::Evm,
            lightning_bulk_threshold_units: 100_000_000,
            peg_change_timelock_epochs: 72,
            genesis_pool_units: 0,
        }
    }
}

/// PR-C borrow pricing parameters.
///
/// `ceiling_pct` governs the maximum borrow price as a percentage of median executor cost.
/// `floor_pct` controls the anti-manipulation floor relative to market clearing price.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BorrowPricingParams {
    /// Anti-manipulation floor as % of market clearing price (default 90).
    pub floor_pct: u64,
    /// Maximum borrow price as % of executor median cost (default 1 — 1% of executor cost).
    pub ceiling_pct: u64,
    /// Explicit executor cost reference in UCR base units; `None` = auto-query from market.
    pub executor_cost_reference_units: Option<u64>,
    /// PR-A: require a verified payment proof before creating UCR entitlements. Default: true.
    pub require_borrow_payment: bool,
    /// PR-A: payment window validity in seconds. Default: 300.
    pub borrow_payment_timeout_secs: u64,
}

impl Default for BorrowPricingParams {
    fn default() -> Self {
        BorrowPricingParams {
            floor_pct: 90,
            ceiling_pct: 1,
            executor_cost_reference_units: None,
            require_borrow_payment: true,
            borrow_payment_timeout_secs: 300,
        }
    }
}

/// Action taken when a feature's quality score hits the decay floor.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeprecationAction {
    /// Mark the feature deprecated AND release its equity to challengers.
    #[default]
    Both,
    /// Release equity only; do not change lifecycle status.
    ReleaseEquityOnly,
    /// Mark deprecated only; do not release equity.
    MarkDeprecatedOnly,
}

/// Parameters for the automatic deprecation trigger that fires when a feature
/// reaches the score decay floor.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DeprecationTriggerParams {
    /// Whether the trigger is active. Default: true.
    pub enabled: bool,
    /// Epochs to wait after hitting the floor before forcing deprecation. Default: 0.
    pub grace_epochs: u64,
    /// Which action(s) to perform when the floor is hit. Default: Both.
    pub action_on_floor: DeprecationAction,
}

impl Default for DeprecationTriggerParams {
    fn default() -> Self {
        Self {
            enabled: true,
            grace_epochs: 0,
            action_on_floor: DeprecationAction::Both,
        }
    }
}

/// Backing invariant enforcement configuration.
///
/// Controls whether the pool-balance ≥ outstanding × peg_rate × reserve_ratio invariant
/// is enforced at runtime and how violations are handled.
///
/// `reserve_ratio` is the one governance-controlled parameter for supply: it sets how
/// conservatively the pool must be over-backed. Default 1.1 (110%). Raising it makes the
/// system more conservative; lowering it allows more UCR issuance per real-money unit.
/// Changes to `reserve_ratio` require a governance proposal with the same timelock as
/// `PegConfig.peg_change_timelock_epochs`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BackingInvariantConfig {
    /// When true, minting and settlement are blocked if the pool cannot back all outstanding UCR.
    pub enforce_backing: bool,
    /// Allow temporary under-backing for this many seconds (0 = no grace period).
    pub grace_period_secs: u64,
    /// How often the invariant is polled in background monitoring (seconds).
    pub poll_interval_secs: u64,
    /// Over-collateralisation ratio: pool must back outstanding × reserve_ratio. Default 1.1.
    /// max_supply = pool_balance / (peg_rate × reserve_ratio) — automatic, not governance-voted.
    pub reserve_ratio: f64,
}

impl Default for BackingInvariantConfig {
    fn default() -> Self {
        BackingInvariantConfig {
            enforce_backing: true,
            grace_period_secs: 0,
            poll_interval_secs: 60,
            reserve_ratio: 1.1,
        }
    }
}

/// Bootstrap epoch governance parameters.
///
/// Set once before epoch 0 via governance vote; `absolute_safety_ceiling` is immutable
/// after genesis. `adoption_exit_threshold` may be adjusted via the standard governance
/// timelock (`PegConfig.peg_change_timelock_epochs`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BootstrapGovernanceConfig {
    /// Hard epoch ceiling — bootstrap cannot run past this epoch under any circumstances.
    /// Governance-set at genesis; never changed after epoch 0.
    pub absolute_safety_ceiling: u64,
    /// Outcome-driven early exit: when 7-day borrow volume reaches this many borrows,
    /// the bootstrap incentive is withdrawn and market mechanics take over.
    pub adoption_exit_threshold: u64,
}

impl Default for BootstrapGovernanceConfig {
    fn default() -> Self {
        Self {
            absolute_safety_ceiling: 2_000,
            adoption_exit_threshold: 1_000,
        }
    }
}

/// Network reward rates — all rewards are derived from borrow_price × volume.
///
/// All four rates must satisfy:
/// `protocol_reserve_rate + relay_rate + bootstrap_rate + contribution_rate <= 1.0`.
/// Call `validate_reward_rates` at config load time to enforce the invariant.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RewardRatesConfig {
    /// Fraction of borrow_price routed to the protocol reserve (funds funder floor guarantee). Default 0.02.
    pub protocol_reserve_rate: f64,
    /// Fraction of borrow_price × borrows_relayed paid to relay peers. Default 0.03.
    pub relay_rate: f64,
    /// Fraction of borrow_price × introduced_peer_borrow_count paid as bootstrap reward. Default 0.01.
    pub bootstrap_rate: f64,
    /// Fraction of borrow_price × borrow_count × equity_share paid to contributors. Default 0.94.
    pub contribution_rate: f64,
    /// Volume-based supply cap: cap = total_borrow_volume_ucr × volume_cap_multiplier. Default 10.0.
    pub volume_cap_multiplier: f64,
}

impl Default for RewardRatesConfig {
    fn default() -> Self {
        RewardRatesConfig {
            protocol_reserve_rate: 0.02,
            relay_rate: 0.03,
            bootstrap_rate: 0.01,
            contribution_rate: 0.94,
            volume_cap_multiplier: 10.0,
        }
    }
}

/// Configuration error returned by `validate_reward_rates`.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "config error: {}", self.0)
    }
}

impl std::error::Error for ConfigError {}

/// Validates that protocol_reserve_rate + relay_rate + bootstrap_rate + contribution_rate <= 1.0.
///
/// Fails hard if the budget is exceeded so that misconfigured reward rates are
/// caught at startup rather than silently over-minting during operation.
pub fn validate_reward_rates(cfg: &RewardRatesConfig) -> Result<(), ConfigError> {
    let budget_sum = cfg.protocol_reserve_rate
        + cfg.relay_rate
        + cfg.bootstrap_rate
        + cfg.contribution_rate;
    if budget_sum > 1.0 {
        return Err(ConfigError(format!(
            "protocol_reserve_rate ({}) + relay_rate ({}) + bootstrap_rate ({}) + contribution_rate ({}) = {} exceeds budget ceiling of 1.0",
            cfg.protocol_reserve_rate, cfg.relay_rate, cfg.bootstrap_rate, cfg.contribution_rate, budget_sum
        )));
    }
    if cfg.protocol_reserve_rate < 0.0 {
        return Err(ConfigError(format!(
            "protocol_reserve_rate ({}) must be >= 0.0",
            cfg.protocol_reserve_rate
        )));
    }
    if cfg.relay_rate < 0.0 {
        return Err(ConfigError(format!(
            "relay_rate ({}) must be >= 0.0",
            cfg.relay_rate
        )));
    }
    if cfg.contribution_rate < 0.0 {
        return Err(ConfigError(format!(
            "contribution_rate ({}) must be >= 0.0",
            cfg.contribution_rate
        )));
    }
    if cfg.bootstrap_rate <= 0.0 || cfg.bootstrap_rate > 1.0 {
        return Err(ConfigError(format!(
            "bootstrap_rate ({}) must be in (0.0, 1.0]",
            cfg.bootstrap_rate
        )));
    }
    if cfg.volume_cap_multiplier <= 0.0 {
        return Err(ConfigError(format!(
            "volume_cap_multiplier ({}) must be > 0.0",
            cfg.volume_cap_multiplier
        )));
    }
    Ok(())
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
        serde_json::from_str::<PegConfig>("{}").expect("PegConfig: all fields need defaults");
        serde_json::from_str::<BorrowPricingParams>("{}").expect("BorrowPricingParams: all fields need defaults");
        serde_json::from_str::<DeprecationTriggerParams>("{}").expect("DeprecationTriggerParams: all fields need defaults");
        serde_json::from_str::<BackingInvariantConfig>("{}").expect("BackingInvariantConfig: all fields need defaults");
        serde_json::from_str::<RewardRatesConfig>("{}").expect("RewardRatesConfig: all fields need defaults");
        serde_json::from_str::<BootstrapGovernanceConfig>("{}").expect("BootstrapGovernanceConfig: all fields need defaults");
    }

    #[test]
    fn bootstrap_governance_config_defaults() {
        let c = BootstrapGovernanceConfig::default();
        assert_eq!(c.absolute_safety_ceiling, 2_000);
        assert_eq!(c.adoption_exit_threshold, 1_000);
    }

    #[test]
    fn bootstrap_governance_config_round_trips_json() {
        let c = BootstrapGovernanceConfig { absolute_safety_ceiling: 5_000, adoption_exit_threshold: 500 };
        let json = serde_json::to_string(&c).unwrap();
        let c2: BootstrapGovernanceConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(c2.absolute_safety_ceiling, 5_000);
        assert_eq!(c2.adoption_exit_threshold, 500);
    }

    #[test]
    fn borrow_pricing_params_defaults_match_pr_c_spec() {
        let p = BorrowPricingParams::default();
        assert_eq!(p.floor_pct, 90, "anti-manipulation floor must be 90%");
        assert_eq!(p.ceiling_pct, 1, "ceiling must be 1% of executor cost");
        assert!(p.executor_cost_reference_units.is_none(), "auto-query by default");
        assert!(p.require_borrow_payment, "PR-A: require_borrow_payment must default to true");
        assert_eq!(p.borrow_payment_timeout_secs, 300, "PR-A: payment timeout must default to 300s");
    }

    #[test]
    fn borrow_pricing_params_round_trips_through_json() {
        let p = BorrowPricingParams {
            floor_pct: 85,
            ceiling_pct: 8,
            executor_cost_reference_units: Some(500_000_000),
            ..BorrowPricingParams::default()
        };
        let json = serde_json::to_string(&p).unwrap();
        let p2: BorrowPricingParams = serde_json::from_str(&json).unwrap();
        assert_eq!(p2.floor_pct, 85);
        assert_eq!(p2.ceiling_pct, 8);
        assert_eq!(p2.executor_cost_reference_units, Some(500_000_000));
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

    #[test]
    fn peg_config_defaults() {
        let p = PegConfig::default();
        assert_eq!(p.lightning_sats_per_ucr_unit, 1);
        assert_eq!(p.stablecoin_units_per_ucr_unit, 1);
        assert_eq!(p.preferred_rail, PegRail::Evm);
        assert_eq!(p.lightning_bulk_threshold_units, 100_000_000);
        assert_eq!(p.peg_change_timelock_epochs, 72);
        assert_eq!(p.genesis_pool_units, 0);
    }

    #[test]
    fn peg_config_round_trips_through_json() {
        let p = PegConfig {
            lightning_sats_per_ucr_unit: 10,
            stablecoin_units_per_ucr_unit: 100,
            preferred_rail: PegRail::Lightning,
            lightning_bulk_threshold_units: 500_000_000,
            peg_change_timelock_epochs: 48,
            genesis_pool_units: 1_000_000,
        };
        let json = serde_json::to_string(&p).unwrap();
        let p2: PegConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(p2.lightning_sats_per_ucr_unit, 10);
        assert_eq!(p2.preferred_rail, PegRail::Lightning);
        assert_eq!(p2.lightning_bulk_threshold_units, 500_000_000);
        assert_eq!(p2.genesis_pool_units, 1_000_000);
    }

    #[test]
    fn backing_invariant_config_defaults() {
        let c = BackingInvariantConfig::default();
        assert!(c.enforce_backing);
        assert_eq!(c.grace_period_secs, 0);
        assert_eq!(c.poll_interval_secs, 60);
        assert!((c.reserve_ratio - 1.1).abs() < 1e-10, "reserve_ratio must default to 1.1");
    }

    #[test]
    fn backing_invariant_config_round_trips_json() {
        let c = BackingInvariantConfig {
            enforce_backing: false,
            grace_period_secs: 30,
            poll_interval_secs: 120,
            reserve_ratio: 1.2,
        };
        let json = serde_json::to_string(&c).unwrap();
        let c2: BackingInvariantConfig = serde_json::from_str(&json).unwrap();
        assert!(!c2.enforce_backing);
        assert_eq!(c2.grace_period_secs, 30);
        assert_eq!(c2.poll_interval_secs, 120);
        assert!((c2.reserve_ratio - 1.2).abs() < 1e-10);
    }

    // ── RewardRatesConfig & validate_reward_rates ─────────────────────────────

    #[test]
    fn reward_rates_defaults_pass_validation() {
        let cfg = RewardRatesConfig::default();
        assert!(validate_reward_rates(&cfg).is_ok());
    }

    #[test]
    fn reward_rates_budget_exceeded_fails() {
        let cfg = RewardRatesConfig {
            relay_rate: 0.60,
            contribution_rate: 0.60,
            ..RewardRatesConfig::default()
        };
        let err = validate_reward_rates(&cfg).unwrap_err();
        assert!(err.0.contains("exceeds budget ceiling"));
    }

    #[test]
    fn reward_rates_exact_ceiling_passes() {
        // reserve(0.02) + relay(0.03) + bootstrap(0.01) + contribution(0.94) = 1.00 exactly.
        let cfg = RewardRatesConfig {
            protocol_reserve_rate: 0.02,
            relay_rate: 0.03,
            bootstrap_rate: 0.01,
            contribution_rate: 0.94,
            ..RewardRatesConfig::default()
        };
        assert!(validate_reward_rates(&cfg).is_ok());
    }

    #[test]
    fn reward_rates_above_ceiling_fails() {
        // reserve(0.02) + relay(0.03) + bootstrap(0.01) + contribution(0.95) = 1.01 > 1.0.
        let cfg = RewardRatesConfig {
            protocol_reserve_rate: 0.02,
            relay_rate: 0.03,
            bootstrap_rate: 0.01,
            contribution_rate: 0.95,
            ..RewardRatesConfig::default()
        };
        let err = validate_reward_rates(&cfg).unwrap_err();
        assert!(err.0.contains("exceeds budget ceiling"));
    }

    #[test]
    fn reward_rates_invalid_bootstrap_fails() {
        let cfg = RewardRatesConfig {
            bootstrap_rate: 0.0,
            ..RewardRatesConfig::default()
        };
        let err = validate_reward_rates(&cfg).unwrap_err();
        assert!(err.0.contains("bootstrap_rate"));
    }

    #[test]
    fn reward_rates_volume_cap_zero_fails() {
        let cfg = RewardRatesConfig {
            volume_cap_multiplier: 0.0,
            ..RewardRatesConfig::default()
        };
        let err = validate_reward_rates(&cfg).unwrap_err();
        assert!(err.0.contains("volume_cap_multiplier"));
    }

    #[test]
    fn reward_rates_round_trips_json() {
        let cfg = RewardRatesConfig {
            protocol_reserve_rate: 0.02,
            relay_rate: 0.03,
            bootstrap_rate: 0.5,
            contribution_rate: 0.44,
            volume_cap_multiplier: 15.0,
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let cfg2: RewardRatesConfig = serde_json::from_str(&json).unwrap();
        assert!((cfg2.relay_rate - 0.03).abs() < 1e-10);
        assert!((cfg2.contribution_rate - 0.44).abs() < 1e-10);
    }
}
