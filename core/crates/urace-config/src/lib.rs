//! Shared config parameter types accessible to all URACE leaf crates.
//!
//! These are standalone leaf types with serde defaults. `urace/src/config.rs`
//! owns the full `RuntimeConfig` which embeds or mirrors these. Leaf crates
//! (`urace-executor`, `urace-goals`, `urace-work`) can depend on this crate
//! without introducing circular dependencies on `urace`.

pub mod auto_approval;
pub mod drift_guard;
pub mod lexical_gate;
pub use auto_approval::{AutoApprovalDecision, AutoApprovalPolicy, AutoApprover};
pub use drift_guard::{
    CapabilityClass, DriftAxis, DriftGuardConfig, DriftGuardConfigError, ProfileLabel, SlashCurve,
    MAX_EMA_ALPHA_BPS, MAX_K_BPS, MAX_PREMIUM_BPS, MAX_THRESHOLD_BPS, MIN_K_BPS,
};
pub use lexical_gate::LexicalGateConfig;

pub mod executor_roster;
pub use executor_roster::{ExecutorEntry, ExecutorKind, ExecutorRosterConfig, ExecutorRosterError};

pub mod executor_routing;
pub use executor_routing::{
    plan_route, plan_route_default, RoutingDecision, RoutingPreferences, DEFAULT_FALLBACK_TAG,
    DEFAULT_MAIN_TAG,
};

pub mod executor_kind_params;
pub use executor_kind_params::{
    validate_kind_params, AggregatorStrategy, KindParams, KindParamsError,
};

pub mod executor_aggregator_brands;
pub use executor_aggregator_brands::{
    brand_spec, build_aggregator_entry, AggregatorBrand, AggregatorBrandSpec, AggregatorBuildError,
    KNOWN_BRANDS,
};

pub mod executor_chain;
pub use executor_chain::{
    ChainError, ChainNode, ChainSpec, DispatchGroup, DispatchPlan, LifecycleStage,
};

pub mod executor_presets;
pub use executor_presets::RosterPreset;

pub mod executor_onboarding;
pub use executor_onboarding::{
    recommend_onboarding, OnboardingError, OnboardingPlan, ProjectProfile, RepoKind,
};

pub mod setup_wizard;
pub use setup_wizard::{
    canonical_manifest, check_wizard_coverage, CoverageReport, Rail, WizardError, WizardManifest,
    WizardStep,
};

use serde::{Deserialize, Serialize};

/// Token scale constant — mirrors `urace_economics::UNIT`. Do NOT change this value.
/// A compile-time equality assertion lives in `urace-economics` to enforce the two agree.
pub const UNIT_FOR_CONFIG: u64 = 100_000_000;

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

/// Configuration for the unattended gap-closing loop (solo mode).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UnattendedParams {
    /// Whether the unattended loop is enabled when running in solo mode.
    pub enabled: bool,
    /// How often the loop ticks, in seconds.
    pub period_secs: u64,
    /// Maximum executor dispatches per tick period.
    pub max_dispatches_per_period: u32,
    /// Max concurrent dispatches within a tick (default 1 = serial).
    #[serde(default = "default_tick_concurrency")]
    pub max_concurrent_dispatches: u32,
    /// Max age of sandbox directories before the sweeper deletes them (seconds).
    #[serde(default = "default_sandbox_ttl_secs")]
    pub sandbox_ttl_secs: u64,
}

fn default_tick_concurrency() -> u32 {
    1
}
fn default_sandbox_ttl_secs() -> u64 {
    3600
}

impl Default for UnattendedParams {
    fn default() -> Self {
        UnattendedParams {
            enabled: false,
            period_secs: 300,
            max_dispatches_per_period: 3,
            max_concurrent_dispatches: default_tick_concurrency(),
            sandbox_ttl_secs: default_sandbox_ttl_secs(),
        }
    }
}

/// Per-dispatch runtime budget parameters.
///
/// Used by `urace_executor::RuntimeBudget` to enforce wall-time and memory caps.
/// Defaults: 5-minute wall-time, 2 GiB memory.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourceBudgetParams {
    /// Wall-clock timeout per executor dispatch in milliseconds.
    pub wall_ms: u64,
    /// Memory cap per executor dispatch in MiB.
    pub memory_mb: u64,
}

impl Default for ResourceBudgetParams {
    fn default() -> Self {
        ResourceBudgetParams {
            wall_ms: 300_000,
            memory_mb: 2048,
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

/// A10 — Mode-flip (opt-in to paid rail) JoinBond parameters.
///
/// `bond_usd = min(max_bond_usd, avg_monthly_required_borrow_volume_usd * avg_borrow_volume_fraction)`.
///
/// Governance-adjustable via standard proposal path. Defaults follow the roadmap:
/// `10 USDC` cap and `0.5` of the average monthly Required-rail borrow volume.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct JoinBondConfig {
    /// Hard upper bound on the JoinBond, in USD (e.g. 10.0).
    pub max_bond_usd: f64,
    /// Fraction of the user's avg monthly Required-rail borrow volume to pledge. 0.0 ≤ x ≤ 1.0.
    pub avg_borrow_volume_fraction: f64,
}

impl Default for JoinBondConfig {
    fn default() -> Self {
        Self {
            max_bond_usd: 10.0,
            avg_borrow_volume_fraction: 0.5,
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
    let budget_sum =
        cfg.protocol_reserve_rate + cfg.relay_rate + cfg.bootstrap_rate + cfg.contribution_rate;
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

/// Mint-side redemption vesting. Minted UCR is usable for borrows immediately;
/// only redemption against the pool is time-gated.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MintVestingConfig {
    /// Linear vest schedule length in epochs. Default 72 (3 days at 1h epochs).
    pub vest_epochs: u64,
    /// If true, newly-minted UCR cannot be redeemed until fully vested
    /// (no partial redemption during vest). Default false — partial allowed.
    pub cliff_only: bool,
    /// Master enable/disable for the vesting path. Default true.
    pub enabled: bool,
}
impl Default for MintVestingConfig {
    fn default() -> Self {
        Self {
            vest_epochs: 72,
            cliff_only: false,
            enabled: true,
        }
    }
}

/// Epoch-indexed redemption queue parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RedemptionQueueConfig {
    /// Maximum UCR base units processed per epoch. Default 100 UCR = 100 * UNIT_FOR_CONFIG.
    pub max_units_per_epoch: u64,
    /// Overflow policy. Default: defer to next epoch.
    pub overflow_policy: QueueOverflowPolicy,
    /// Maximum queue depth before new requests are rejected.
    pub max_queue_depth: usize,
}
impl Default for RedemptionQueueConfig {
    fn default() -> Self {
        Self {
            max_units_per_epoch: 100 * UNIT_FOR_CONFIG,
            overflow_policy: QueueOverflowPolicy::DeferToNextEpoch,
            max_queue_depth: 10_000,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QueueOverflowPolicy {
    #[default]
    DeferToNextEpoch,
    RejectExcess,
}

/// Treasury-level circuit breaker — distinct from the per-provider breaker in urace-runtime.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TreasuryBreakerConfig {
    /// Consecutive negative-flow epochs required to trip. Default 3.
    pub consecutive_negative_epochs_to_trip: u64,
    /// Reserve-ratio threshold below which the breaker trips immediately. Default 1.02.
    pub trip_reserve_ratio_floor: f64,
    /// Consecutive positive-flow epochs required for recovery. Default 7.
    pub recovery_positive_epochs: u64,
    pub enabled: bool,
}
impl Default for TreasuryBreakerConfig {
    fn default() -> Self {
        Self {
            consecutive_negative_epochs_to_trip: 3,
            trip_reserve_ratio_floor: 1.02,
            recovery_positive_epochs: 7,
            enabled: true,
        }
    }
}

/// External epoch anchor configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EpochAnchorConfig {
    /// Anchor source. Default: BitcoinBlockHeight.
    pub source: EpochAnchorSource,
    /// Bitcoin blocks per URACE epoch. Default 6 (~1h at 10-min block cadence).
    pub btc_blocks_per_epoch: u64,
    /// Dead-man force-advance threshold in wall seconds. Default 14_400 (4h).
    pub max_wall_seconds_per_epoch: u64,
    /// RPC endpoint for Bitcoin block-height query. None = use internal mock.
    pub btc_rpc_endpoint: Option<String>,
    /// Master enable. Default true. Set false in tests that do not want epoch advancement.
    pub enabled: bool,
}
impl Default for EpochAnchorConfig {
    fn default() -> Self {
        Self {
            source: EpochAnchorSource::BitcoinBlockHeight,
            btc_blocks_per_epoch: 6,
            max_wall_seconds_per_epoch: 14_400,
            btc_rpc_endpoint: None,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EpochAnchorSource {
    #[default]
    BitcoinBlockHeight,
    WallClock,
    QuorumTimestamp,
}

/// Hybrid-D custody configuration (cold contract + hot multisig).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CustodyConfig {
    /// Target cold fraction of total reserve. Default 0.80.
    pub cold_fraction_target: f64,
    /// Tolerance before auto-rebalance triggers. Default 0.05.
    pub cold_fraction_tolerance: f64,
    /// Timelock on cold → hot transfer in seconds. Default 86_400 (24h).
    pub cold_to_hot_timelock_secs: u64,
    /// Hot multisig signature threshold. Default 3.
    pub hot_multisig_threshold: usize,
    /// Hot multisig total signer count. Default 5.
    pub hot_multisig_signer_count: usize,
    /// On-chain address of the cold reserve contract (hex). None until deployed.
    pub cold_reserve_address: Option<String>,
    /// On-chain address of the hot multisig (hex). None until deployed.
    pub hot_multisig_address: Option<String>,
    /// Chain id for the deployment. Default 8453 (Base mainnet).
    pub chain_id: u64,
    /// Emergency top-up delay in seconds. Default 86_400 (24h).
    pub emergency_topup_delay_secs: u64,
}
impl Default for CustodyConfig {
    fn default() -> Self {
        Self {
            cold_fraction_target: 0.80,
            cold_fraction_tolerance: 0.05,
            cold_to_hot_timelock_secs: 86_400,
            hot_multisig_threshold: 3,
            hot_multisig_signer_count: 5,
            cold_reserve_address: None,
            hot_multisig_address: None,
            chain_id: 8453,
            emergency_topup_delay_secs: 86_400,
        }
    }
}

/// Lightning Network settlement rail parameters.
///
/// Used by `urace-settlement::LightningSettlementAdapter` to avoid hardcoded constants.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LightningConfig {
    /// BOLT-11 invoice expiry in seconds. Default 3600 (1 hour).
    pub invoice_ttl_secs: u64,
}

impl Default for LightningConfig {
    fn default() -> Self {
        LightningConfig {
            invoice_ttl_secs: 3600,
        }
    }
}

/// Stage-3 placeholder: stablecoin basket configuration. Single-asset (USDC) in Stage 1.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StablecoinBasketConfig {
    /// token_address → weight_bps. Must sum to 10_000 if non-empty. Empty = single-asset.
    pub assets_bps: std::collections::BTreeMap<String, u64>,
    /// Max single-asset fraction (bps). Default 10_000 (allow 100% single asset).
    pub max_single_asset_bps: u64,
}
impl Default for StablecoinBasketConfig {
    fn default() -> Self {
        Self {
            assets_bps: Default::default(),
            max_single_asset_bps: 10_000,
        }
    }
}

/// Sub-pool accounting splits. Must satisfy operations + insurance + yield == 1.0.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SubPoolConfig {
    /// Fraction of reserve routed to operations. Default 0.05.
    pub operations_fraction: f64,
    /// Fraction routed to insurance. Default 0.05.
    pub insurance_fraction: f64,
    /// Fraction routed to yield payout. Default 0.90.
    pub yield_fraction: f64,
}
impl Default for SubPoolConfig {
    fn default() -> Self {
        Self {
            operations_fraction: 0.05,
            insurance_fraction: 0.05,
            yield_fraction: 0.90,
        }
    }
}

/// Validates that operations + insurance + yield == 1.0 ± 1e-9; all >= 0; each <= 1.0.
pub fn validate_subpool_fractions(c: &SubPoolConfig) -> Result<(), ConfigError> {
    if c.operations_fraction < 0.0 || c.insurance_fraction < 0.0 || c.yield_fraction < 0.0 {
        return Err(ConfigError(
            "sub-pool fractions must all be >= 0.0".to_string(),
        ));
    }
    if c.operations_fraction > 1.0 || c.insurance_fraction > 1.0 || c.yield_fraction > 1.0 {
        return Err(ConfigError(
            "sub-pool fractions must all be <= 1.0".to_string(),
        ));
    }
    let sum = c.operations_fraction + c.insurance_fraction + c.yield_fraction;
    if (sum - 1.0).abs() > 1e-9 {
        return Err(ConfigError(format!(
            "sub-pool fractions must sum to 1.0, got {sum}"
        )));
    }
    Ok(())
}

/// Validates stablecoin basket: if non-empty, weights sum to 10_000; no single > max_single_asset_bps.
pub fn validate_stablecoin_basket(c: &StablecoinBasketConfig) -> Result<(), ConfigError> {
    if c.assets_bps.is_empty() {
        return Ok(());
    }
    let total: u64 = c.assets_bps.values().sum();
    if total != 10_000 {
        return Err(ConfigError(format!(
            "stablecoin basket weights must sum to 10_000, got {total}"
        )));
    }
    for (addr, &bps) in &c.assets_bps {
        if bps > c.max_single_asset_bps {
            return Err(ConfigError(format!(
                "asset {addr} weight {bps} exceeds max_single_asset_bps {}",
                c.max_single_asset_bps
            )));
        }
    }
    Ok(())
}

/// Validates CustodyConfig:
/// - cold_fraction_target in (0, 1)
/// - cold_fraction_tolerance in (0, 0.5)
/// - hot_multisig_threshold >= 1
/// - hot_multisig_threshold <= hot_multisig_signer_count
pub fn validate_custody_config(c: &CustodyConfig) -> Result<(), ConfigError> {
    if c.cold_fraction_target <= 0.0 || c.cold_fraction_target >= 1.0 {
        return Err(ConfigError(format!(
            "cold_fraction_target ({}) must be in (0.0, 1.0)",
            c.cold_fraction_target
        )));
    }
    if c.cold_fraction_tolerance <= 0.0 || c.cold_fraction_tolerance >= 0.5 {
        return Err(ConfigError(format!(
            "cold_fraction_tolerance ({}) must be in (0.0, 0.5)",
            c.cold_fraction_tolerance
        )));
    }
    if c.hot_multisig_threshold == 0 {
        return Err(ConfigError(
            "hot_multisig_threshold must be >= 1".to_string(),
        ));
    }
    if c.hot_multisig_signer_count == 0 {
        return Err(ConfigError(
            "hot_multisig_signer_count must be >= 1".to_string(),
        ));
    }
    if c.hot_multisig_threshold > c.hot_multisig_signer_count {
        return Err(ConfigError(format!(
            "hot_multisig_threshold ({}) must be <= hot_multisig_signer_count ({})",
            c.hot_multisig_threshold, c.hot_multisig_signer_count
        )));
    }
    Ok(())
}

/// Configuration params for the Claude agent adapter.
#[derive(Debug, Clone)]
pub struct ClaudeAdapterParams {
    /// Environment variable name holding the API key. Default: `"ANTHROPIC_API_KEY"`.
    pub api_key_env: String,
    /// Optional base URL override.
    pub base_url: Option<String>,
    /// Request timeout in seconds. Default: 120.
    pub timeout_secs: u64,
}

impl Default for ClaudeAdapterParams {
    fn default() -> Self {
        Self {
            api_key_env: "ANTHROPIC_API_KEY".into(),
            base_url: None,
            timeout_secs: 120,
        }
    }
}

/// Configuration params for the Codex adapter.
#[derive(Debug, Clone)]
pub struct CodexAdapterParams {
    /// Environment variable name holding the API key. Default: `"OPENAI_API_KEY"`.
    pub api_key_env: String,
    /// Environment variable name for the endpoint. Default: `"CODEX_ENDPOINT"`.
    pub endpoint_env: String,
    /// Request timeout in seconds. Default: 120.
    pub timeout_secs: u64,
}

impl Default for CodexAdapterParams {
    fn default() -> Self {
        Self {
            api_key_env: "OPENAI_API_KEY".into(),
            endpoint_env: "CODEX_ENDPOINT".into(),
            timeout_secs: 120,
        }
    }
}

/// Configuration params for the OpenAI adapter (chat/completions API).
#[derive(Debug, Clone)]
pub struct OpenAiAdapterParams {
    /// Environment variable name holding the API key. Default: `"OPENAI_API_KEY"`.
    pub api_key_env: String,
    /// Optional base URL override; defaults to `https://api.openai.com/v1`.
    pub base_url: Option<String>,
    /// Model identifier. Default: `"gpt-4o-mini"`.
    pub model: String,
    /// Request timeout in seconds. Default: 120.
    pub timeout_secs: u64,
}

impl Default for OpenAiAdapterParams {
    fn default() -> Self {
        Self {
            api_key_env: "OPENAI_API_KEY".into(),
            base_url: None,
            model: "gpt-4o-mini".into(),
            timeout_secs: 120,
        }
    }
}

/// Configuration params for the Ollama adapter (native-API local-inference).
///
/// Points at a local Ollama daemon (default `http://127.0.0.1:11434`). No API
/// key needed — Ollama binds to loopback by default. Useful for air-gapped
/// development and cost-free inference on self-hosted models.
#[derive(Debug, Clone)]
pub struct OllamaAdapterParams {
    /// Base URL for the Ollama HTTP API. Default: `http://127.0.0.1:11434`.
    pub base_url: String,
    /// Model tag (e.g. `"llama3"`, `"codellama:7b-instruct"`). Default: `"llama3"`.
    pub model: String,
    /// Request timeout in seconds. Default: 600 (local models can be slow).
    pub timeout_secs: u64,
}

impl Default for OllamaAdapterParams {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:11434".into(),
            model: "llama3".into(),
            timeout_secs: 600,
        }
    }
}

/// Configuration params for the Aider CLI-subprocess adapter.
///
/// Spawns `aider` on the local machine against a git-tracked workspace. The
/// binary path and workspace root are explicit (no `$PATH` ambiguity, no
/// surprise cwd). Treat the subprocess as an untrusted boundary — stdout/
/// stderr are captured, not streamed, and wall-clock is capped.
#[derive(Debug, Clone)]
pub struct AiderAdapterParams {
    /// Absolute path to the `aider` binary. Default: `"aider"` (resolve via PATH).
    pub binary: String,
    /// Workspace root (must be a git repo). Required for Aider to function.
    pub workspace_root: String,
    /// Model identifier to pass with `--model`. Default: `"gpt-4o-mini"`.
    pub model: String,
    /// Environment variable name holding the backing-model API key.
    /// Default: `"OPENAI_API_KEY"`.
    pub api_key_env: String,
    /// Wall-clock timeout in seconds. Default: 900 (15 min).
    pub timeout_secs: u64,
}

impl Default for AiderAdapterParams {
    fn default() -> Self {
        Self {
            binary: "aider".into(),
            workspace_root: ".".into(),
            model: "gpt-4o-mini".into(),
            api_key_env: "OPENAI_API_KEY".into(),
            timeout_secs: 900,
        }
    }
}

/// EVM RPC connectivity parameters — shared single source of truth for all crates
/// that need an EVM JSON-RPC endpoint (settlement, chain anchor, cold reserve).
///
/// Defaults to Polygon Mainnet (chain_id=137). Override via config or env vars.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EvmRpcConfig {
    /// HTTP(S) JSON-RPC endpoint URL.
    pub rpc_url: Option<String>,
    /// EIP-155 chain ID. Default: 137 (Polygon Mainnet).
    pub chain_id: u64,
    /// ERC-20 contract address (USDC token for settlement). None = not configured.
    pub contract_address: Option<String>,
    /// Default gas limit for contract calls.
    pub gas_limit: u64,
    /// Default gas price in Gwei.
    pub gas_price_gwei: u64,
    /// Environment variable name holding the hex private key (never hardcoded).
    pub wallet_key_env: String,
    /// Log tx but do not broadcast. Safe default — set false only after full setup.
    pub dry_run: bool,
}

impl Default for EvmRpcConfig {
    fn default() -> Self {
        Self {
            rpc_url: None,
            chain_id: 137,
            contract_address: None,
            gas_limit: 60_000,
            gas_price_gwei: 30,
            wallet_key_env: "URACE_EVM_WALLET_KEY".into(),
            dry_run: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_config_fields_have_serde_defaults() {
        serde_json::from_str::<ResilienceParams>("{}")
            .expect("ResilienceParams: all fields need defaults");
        serde_json::from_str::<ExecutorParams>("{}")
            .expect("ExecutorParams: all fields need defaults");
        serde_json::from_str::<UnattendedParams>("{}")
            .expect("UnattendedParams: all fields need defaults");
        serde_json::from_str::<NetworkParams>("{}")
            .expect("NetworkParams: all fields need defaults");
        serde_json::from_str::<AutoTuneParams>("{}")
            .expect("AutoTuneParams: all fields need defaults");
        serde_json::from_str::<PegConfig>("{}").expect("PegConfig: all fields need defaults");
        serde_json::from_str::<BorrowPricingParams>("{}")
            .expect("BorrowPricingParams: all fields need defaults");
        serde_json::from_str::<DeprecationTriggerParams>("{}")
            .expect("DeprecationTriggerParams: all fields need defaults");
        serde_json::from_str::<BackingInvariantConfig>("{}")
            .expect("BackingInvariantConfig: all fields need defaults");
        serde_json::from_str::<RewardRatesConfig>("{}")
            .expect("RewardRatesConfig: all fields need defaults");
        serde_json::from_str::<BootstrapGovernanceConfig>("{}")
            .expect("BootstrapGovernanceConfig: all fields need defaults");
        serde_json::from_str::<LightningConfig>("{}")
            .expect("LightningConfig: all fields need defaults");
    }

    #[test]
    fn bootstrap_governance_config_defaults() {
        let c = BootstrapGovernanceConfig::default();
        assert_eq!(c.absolute_safety_ceiling, 2_000);
        assert_eq!(c.adoption_exit_threshold, 1_000);
    }

    #[test]
    fn bootstrap_governance_config_round_trips_json() {
        let c = BootstrapGovernanceConfig {
            absolute_safety_ceiling: 5_000,
            adoption_exit_threshold: 500,
        };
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
        assert!(
            p.executor_cost_reference_units.is_none(),
            "auto-query by default"
        );
        assert!(
            p.require_borrow_payment,
            "PR-A: require_borrow_payment must default to true"
        );
        assert_eq!(
            p.borrow_payment_timeout_secs, 300,
            "PR-A: payment timeout must default to 300s"
        );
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
        assert!(
            (c.reserve_ratio - 1.1).abs() < 1e-10,
            "reserve_ratio must default to 1.1"
        );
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

    // ── New hardening config types ────────────────────────────────────────────

    #[test]
    fn new_config_types_have_serde_defaults() {
        serde_json::from_str::<MintVestingConfig>("{}").expect("MintVestingConfig");
        serde_json::from_str::<RedemptionQueueConfig>("{}").expect("RedemptionQueueConfig");
        serde_json::from_str::<TreasuryBreakerConfig>("{}").expect("TreasuryBreakerConfig");
        serde_json::from_str::<EpochAnchorConfig>("{}").expect("EpochAnchorConfig");
        serde_json::from_str::<CustodyConfig>("{}").expect("CustodyConfig");
        serde_json::from_str::<StablecoinBasketConfig>("{}").expect("StablecoinBasketConfig");
        serde_json::from_str::<SubPoolConfig>("{}").expect("SubPoolConfig");
    }

    #[test]
    fn mint_vesting_config_defaults_and_roundtrip() {
        let c = MintVestingConfig::default();
        assert_eq!(c.vest_epochs, 72);
        assert!(!c.cliff_only);
        assert!(c.enabled);
        let json = serde_json::to_string(&c).unwrap();
        let c2: MintVestingConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(c2.vest_epochs, 72);
    }

    #[test]
    fn redemption_queue_config_defaults_and_roundtrip() {
        let c = RedemptionQueueConfig::default();
        assert_eq!(c.max_units_per_epoch, 100 * UNIT_FOR_CONFIG);
        assert_eq!(c.overflow_policy, QueueOverflowPolicy::DeferToNextEpoch);
        assert_eq!(c.max_queue_depth, 10_000);
        let json = serde_json::to_string(&c).unwrap();
        let c2: RedemptionQueueConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(c2.max_units_per_epoch, 100 * UNIT_FOR_CONFIG);
    }

    #[test]
    fn treasury_breaker_config_defaults_and_roundtrip() {
        let c = TreasuryBreakerConfig::default();
        assert_eq!(c.consecutive_negative_epochs_to_trip, 3);
        assert!((c.trip_reserve_ratio_floor - 1.02).abs() < 1e-10);
        assert_eq!(c.recovery_positive_epochs, 7);
        assert!(c.enabled);
        let json = serde_json::to_string(&c).unwrap();
        let c2: TreasuryBreakerConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(c2.consecutive_negative_epochs_to_trip, 3);
    }

    #[test]
    fn epoch_anchor_config_defaults_and_roundtrip() {
        let c = EpochAnchorConfig::default();
        assert_eq!(c.source, EpochAnchorSource::BitcoinBlockHeight);
        assert_eq!(c.btc_blocks_per_epoch, 6);
        assert_eq!(c.max_wall_seconds_per_epoch, 14_400);
        assert!(c.btc_rpc_endpoint.is_none());
        let json = serde_json::to_string(&c).unwrap();
        let c2: EpochAnchorConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(c2.btc_blocks_per_epoch, 6);
    }

    #[test]
    fn custody_config_defaults_and_roundtrip() {
        let c = CustodyConfig::default();
        assert!((c.cold_fraction_target - 0.80).abs() < 1e-10);
        assert!((c.cold_fraction_tolerance - 0.05).abs() < 1e-10);
        assert_eq!(c.cold_to_hot_timelock_secs, 86_400);
        assert_eq!(c.hot_multisig_threshold, 3);
        assert_eq!(c.hot_multisig_signer_count, 5);
        assert_eq!(c.chain_id, 8453);
        let json = serde_json::to_string(&c).unwrap();
        let c2: CustodyConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(c2.chain_id, 8453);
        assert_eq!(c2.hot_multisig_threshold, 3);
    }

    #[test]
    fn subpool_fractions_valid() {
        assert!(validate_subpool_fractions(&SubPoolConfig::default()).is_ok());
    }

    #[test]
    fn subpool_fractions_negative_fails() {
        let c = SubPoolConfig {
            operations_fraction: -0.01,
            ..SubPoolConfig::default()
        };
        assert!(validate_subpool_fractions(&c).is_err());
    }

    #[test]
    fn subpool_fractions_sum_not_one_fails() {
        let c = SubPoolConfig {
            operations_fraction: 0.10,
            ..SubPoolConfig::default()
        };
        // 0.10 + 0.05 + 0.90 = 1.05 ≠ 1.0
        assert!(validate_subpool_fractions(&c).is_err());
    }

    #[test]
    fn stablecoin_basket_empty_is_valid() {
        assert!(validate_stablecoin_basket(&StablecoinBasketConfig::default()).is_ok());
    }

    #[test]
    fn stablecoin_basket_non_empty_valid() {
        let mut c = StablecoinBasketConfig::default();
        c.assets_bps.insert("0xUSDS".to_string(), 6_000);
        c.assets_bps.insert("0xDAI".to_string(), 4_000);
        assert!(validate_stablecoin_basket(&c).is_ok());
    }

    #[test]
    fn stablecoin_basket_wrong_sum_fails() {
        let mut c = StablecoinBasketConfig::default();
        c.assets_bps.insert("0xUSDS".to_string(), 5_000);
        assert!(validate_stablecoin_basket(&c).is_err());
    }

    #[test]
    fn custody_config_valid_defaults() {
        assert!(validate_custody_config(&CustodyConfig::default()).is_ok());
    }

    #[test]
    fn custody_config_threshold_exceeds_signer_count_fails() {
        let c = CustodyConfig {
            hot_multisig_threshold: 6,
            hot_multisig_signer_count: 5,
            ..CustodyConfig::default()
        };
        assert!(validate_custody_config(&c).is_err());
    }

    #[test]
    fn custody_config_cold_fraction_out_of_range_fails() {
        let c = CustodyConfig {
            cold_fraction_target: 1.0,
            ..CustodyConfig::default()
        };
        assert!(validate_custody_config(&c).is_err());
    }

    #[test]
    fn unit_for_config_is_correct_scale() {
        assert_eq!(UNIT_FOR_CONFIG, 100_000_000u64);
    }

    #[test]
    fn evm_rpc_config_defaults() {
        let c = EvmRpcConfig::default();
        assert_eq!(c.chain_id, 137);
        assert_eq!(c.gas_limit, 60_000);
        assert_eq!(c.gas_price_gwei, 30);
        assert!(c.dry_run, "dry_run must default to true for safety");
        assert!(c.rpc_url.is_none());
        assert!(c.contract_address.is_none());
    }

    #[test]
    fn evm_rpc_config_roundtrips_json() {
        let c = EvmRpcConfig {
            rpc_url: Some("https://polygon-rpc.com".into()),
            chain_id: 137,
            contract_address: Some("0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48".into()),
            gas_limit: 80_000,
            gas_price_gwei: 50,
            wallet_key_env: "MY_WALLET_KEY".into(),
            dry_run: false,
        };
        let json = serde_json::to_string(&c).unwrap();
        let c2: EvmRpcConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(c2.chain_id, 137);
        assert_eq!(c2.gas_limit, 80_000);
        assert!(!c2.dry_run);
        assert_eq!(c2.rpc_url.as_deref(), Some("https://polygon-rpc.com"));
    }
}

// ── Dual-rail economy configuration (A2 / A2b / A2c) ─────────────────────────
//
// `EconomyMode` is the operator-visible bi-state. `ParticipationPolicy` is
// the authoritative PDP input — the mode is a convenience preset over the
// matrix. `EconomyConfig` composes both plus auto-scoping rules.
//
// A2e collapsed the former tri-state (`On|Off|Hybrid`) to `{Paid, Off}`:
// `On` was indistinguishable from `Hybrid` in the policy matrix, and the
// word gave no hint that both rails participate. `Paid` names the only
// non-off mode — "this node participates in the paid rail" — and the
// `HybridSubPolicy` enum carries the per-axis variants inside `Paid`.

use urace_types::EconomyScope;

/// Operator-visible node mode. `Paid` is the recommended default (participates
/// in the paid rail with the `HybridSubPolicy::Balanced` sub-policy); `Off`
/// is commons-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EconomyMode {
    /// Participates in both rails under a per-axis `ParticipationPolicy`.
    #[default]
    Paid,
    /// Commons-only. Hard-floored out of every UCR path.
    Off,
}

/// Per-axis participation matrix. PEP consumes this, not the raw mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParticipationPolicy {
    pub mint_required: bool,
    pub mint_meta_only: bool,
    pub borrow_required: bool,
    pub borrow_meta_only: bool,
    pub attest_required: bool,
    pub attest_meta_only: bool,
    /// Fund-pool (UCR lockup for pool shares). Opt-in — never on by default.
    pub fund_pool: bool,
}

impl Default for ParticipationPolicy {
    /// Recommended `Paid` defaults — see `project_economy_split_design.md`.
    fn default() -> Self {
        Self {
            mint_required: true,
            mint_meta_only: true,
            borrow_required: true,
            borrow_meta_only: true,
            attest_required: true,
            attest_meta_only: true,
            fund_pool: false,
        }
    }
}

impl ParticipationPolicy {
    /// Preset for `EconomyMode::Paid` — every axis enabled on both rails,
    /// `fund_pool` opt-in. This is the same matrix the old `On` preset
    /// produced; the pre-A2e `Hybrid` / `On` duplicate has been collapsed.
    #[must_use]
    pub const fn preset_paid() -> Self {
        Self {
            mint_required: true,
            mint_meta_only: true,
            borrow_required: true,
            borrow_meta_only: true,
            attest_required: true,
            attest_meta_only: true,
            fund_pool: false,
        }
    }

    /// Preset for `EconomyMode::Off` — commons-only. Every Required axis off.
    #[must_use]
    pub const fn preset_off() -> Self {
        Self {
            mint_required: false,
            mint_meta_only: true,
            borrow_required: false,
            borrow_meta_only: true,
            attest_required: false,
            attest_meta_only: true,
            fund_pool: false,
        }
    }

    /// Derive a policy from a mode. Starting point before per-field overrides.
    #[must_use]
    pub const fn for_mode(mode: EconomyMode) -> Self {
        match mode {
            EconomyMode::Paid => Self::preset_paid(),
            EconomyMode::Off => Self::preset_off(),
        }
    }

    /// PEP primitive: can the node mint an asset of this scope?
    #[must_use]
    pub const fn can_mint(&self, scope: EconomyScope) -> bool {
        match scope {
            EconomyScope::Required => self.mint_required,
            EconomyScope::MetaOnly => self.mint_meta_only,
        }
    }

    /// PEP primitive: can the node borrow (consume) an asset of this scope?
    #[must_use]
    pub const fn can_borrow(&self, scope: EconomyScope) -> bool {
        match scope {
            EconomyScope::Required => self.borrow_required,
            EconomyScope::MetaOnly => self.borrow_meta_only,
        }
    }

    /// PEP primitive: can the node attest an asset of this scope?
    #[must_use]
    pub const fn can_attest(&self, scope: EconomyScope) -> bool {
        match scope {
            EconomyScope::Required => self.attest_required,
            EconomyScope::MetaOnly => self.attest_meta_only,
        }
    }
}

/// A2d — Named sub-policies inside `EconomyMode::Paid`.
///
/// `preset_paid()` returns the `Balanced` baseline. A node can override
/// at init time with one of the named sub-policies to express an intent
/// like "I want to consume the market but never mint anything paid" without
/// filling every per-axis bool by hand. The sub-policies are "hybrid" in
/// the sense that each one mixes paid-rail and MetaOnly-rail participation
/// per axis — the enum keeps that name even though the operator-visible
/// `EconomyMode` is now bi-state (A2e).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HybridSubPolicy {
    /// Current default — every axis on both rails enabled, fund_pool off.
    #[default]
    Balanced,
    /// Consume-only. Borrow on both rails, no mint, no attest.
    BorrowFirst,
    /// Produce-only. Mint + attest, no borrow (prevents free-riding on others).
    ContributeFirst,
    /// Required-only mint/attest; MetaOnly reduced to borrow.
    RequiredFocused,
    /// MetaOnly-only mint/attest; Required reduced to borrow.
    MetaFocused,
}

impl HybridSubPolicy {
    /// Project the sub-policy onto a full `ParticipationPolicy` matrix.
    #[must_use]
    pub const fn policy(self) -> ParticipationPolicy {
        match self {
            Self::Balanced => ParticipationPolicy::preset_paid(),
            Self::BorrowFirst => ParticipationPolicy {
                mint_required: false,
                mint_meta_only: false,
                borrow_required: true,
                borrow_meta_only: true,
                attest_required: false,
                attest_meta_only: false,
                fund_pool: false,
            },
            Self::ContributeFirst => ParticipationPolicy {
                mint_required: true,
                mint_meta_only: true,
                borrow_required: false,
                borrow_meta_only: false,
                attest_required: true,
                attest_meta_only: true,
                fund_pool: false,
            },
            Self::RequiredFocused => ParticipationPolicy {
                mint_required: true,
                mint_meta_only: false,
                borrow_required: true,
                borrow_meta_only: true,
                attest_required: true,
                attest_meta_only: false,
                fund_pool: false,
            },
            Self::MetaFocused => ParticipationPolicy {
                mint_required: false,
                mint_meta_only: true,
                borrow_required: true,
                borrow_meta_only: true,
                attest_required: false,
                attest_meta_only: true,
                fund_pool: false,
            },
        }
    }
}

/// Predicate over feature metadata used by auto-scope selection.
/// Kept intentionally small — heavier predicates are added in A2c.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum AutoRulePredicate {
    /// Always matches — useful as the last rule to fix a scope.
    Always,
    /// Matches when the source language equals the given tag.
    LanguageIs(String),
    /// Matches when the lines-of-code is ≤ this bound.
    LocAtMost(u32),
    /// Matches when the SPDX licence tag equals this string.
    LicenceIs(String),
}

impl AutoRulePredicate {
    /// Evaluate the predicate against a minimal feature-metadata facet.
    #[must_use]
    pub fn matches(&self, facet: &AutoRuleFacet) -> bool {
        match self {
            Self::Always => true,
            Self::LanguageIs(s) => facet.language.as_deref() == Some(s.as_str()),
            Self::LocAtMost(n) => facet.loc.is_some_and(|x| x <= *n),
            Self::LicenceIs(s) => facet.licence.as_deref() == Some(s.as_str()),
        }
    }
}

/// Minimal feature-metadata facet passed to the AutoRule engine at mint time.
/// Extend with new fields as predicates grow — all optional for backward compat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoRuleFacet {
    pub language: Option<String>,
    pub loc: Option<u32>,
    pub licence: Option<String>,
}

/// Single auto-scoping rule: `when <predicate> then scope=<...>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoRule {
    pub when: AutoRulePredicate,
    pub then: EconomyScope,
}

/// E9 — Collusion-graph edge weights + cartel threshold.
///
/// Each signal observed between a user-pair contributes its weight to that
/// edge. The graph flags a connected component as a cartel when any
/// pairwise edge in that component meets or exceeds `cartel_threshold`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CollusionWeights {
    /// Shared custody root (same FROST signer set, cold reserve, or hot-multisig).
    pub shared_custody: f64,
    /// Payee-overlap in Required-rail borrows (both users paid the same seller).
    pub payee_overlap: f64,
    /// Co-funding cluster (both users funded the same pool share).
    pub co_funding: f64,
    /// Rep drift correlation above the `drift_corr` significance floor.
    pub rep_drift: f64,
    /// Same-IP cohort observed at mint/borrow time.
    pub ip_cohort: f64,
    /// Shared SPIFFE trust-domain issuer.
    pub spiffe_issuer: f64,
    /// Confirm-cartel threshold on any pairwise edge weight in the component.
    pub cartel_threshold: f64,
    /// False-positive tolerance used by the appeal window when flagging.
    pub cartel_fp_tolerance: f64,
}

impl Default for CollusionWeights {
    fn default() -> Self {
        Self {
            shared_custody: 1.00,
            payee_overlap: 0.30,
            co_funding: 0.25,
            rep_drift: 0.20,
            ip_cohort: 0.15,
            spiffe_issuer: 0.40,
            cartel_threshold: 0.75,
            cartel_fp_tolerance: 0.05,
        }
    }
}

/// E8 — Compose-on-top novelty gate thresholds.
///
/// Applied when a derived artifact's inputs include a `BorrowedRequired`
/// source: the derivative must clear ALL three deltas or the mint is
/// refused as laundering (thin wrapper on paid work).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoveltyGateConfig {
    /// Minimum LOC delta over the input baseline. Default: 40 lines.
    pub novelty_min_loc: u32,
    /// Minimum API-surface delta (new exports, params, types). Default: 2.
    pub novelty_min_api: u32,
    /// Minimum APS (aggregate product score) delta. Default: 0.10.
    pub novelty_min_aps: f64,
}

impl Default for NoveltyGateConfig {
    fn default() -> Self {
        Self {
            novelty_min_loc: 40,
            novelty_min_api: 2,
            novelty_min_aps: 0.10,
        }
    }
}

/// Dual-rail economy configuration. Operator-visible root for the A-series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EconomyConfig {
    pub mode: EconomyMode,
    pub policy: ParticipationPolicy,
    /// Scope used when no AutoRule matches at mint time. Safer default = MetaOnly.
    pub auto_mint_default: EconomyScope,
    /// Ordered auto-scoping rules. Last match wins (deterministic, replay-safe).
    pub auto_rules: Vec<AutoRule>,
    /// E8 — novelty-gate thresholds for compose-on-top mints.
    pub novelty_gate: NoveltyGateConfig,
    /// E9 — collusion-graph edge weights + cartel threshold.
    pub collusion_weights: CollusionWeights,
}

impl Default for EconomyConfig {
    fn default() -> Self {
        Self {
            mode: EconomyMode::Paid,
            policy: ParticipationPolicy::preset_paid(),
            auto_mint_default: EconomyScope::MetaOnly,
            auto_rules: Vec::new(),
            novelty_gate: NoveltyGateConfig::default(),
            collusion_weights: CollusionWeights::default(),
        }
    }
}

impl EconomyConfig {
    /// Resolve the effective scope for a new mint given a feature facet.
    /// Last matching rule wins; falls through to `auto_mint_default`.
    #[must_use]
    pub fn resolve_mint_scope(&self, facet: &AutoRuleFacet) -> EconomyScope {
        let mut chosen = self.auto_mint_default;
        for r in &self.auto_rules {
            if r.when.matches(facet) {
                chosen = r.then;
            }
        }
        chosen
    }
}

#[cfg(test)]
mod economy_config_tests {
    use super::*;

    #[test]
    fn default_mode_is_paid() {
        assert_eq!(EconomyConfig::default().mode, EconomyMode::Paid);
    }

    #[test]
    fn paid_policy_recommended_defaults() {
        let p = ParticipationPolicy::preset_paid();
        assert!(p.mint_required && p.mint_meta_only);
        assert!(p.borrow_required && p.borrow_meta_only);
        assert!(p.attest_required && p.attest_meta_only);
        assert!(!p.fund_pool, "fund_pool must be opt-in");
    }

    #[test]
    fn off_preset_blocks_every_required_axis() {
        let p = ParticipationPolicy::preset_off();
        assert!(!p.can_mint(EconomyScope::Required));
        assert!(!p.can_borrow(EconomyScope::Required));
        assert!(!p.can_attest(EconomyScope::Required));
        assert!(p.can_borrow(EconomyScope::MetaOnly));
    }

    #[test]
    fn auto_mint_default_meta_only() {
        let cfg = EconomyConfig::default();
        let facet = AutoRuleFacet::default();
        assert_eq!(cfg.resolve_mint_scope(&facet), EconomyScope::MetaOnly);
    }

    #[test]
    fn auto_rule_last_match_wins() {
        let cfg = EconomyConfig {
            auto_rules: vec![
                AutoRule {
                    when: AutoRulePredicate::Always,
                    then: EconomyScope::MetaOnly,
                },
                AutoRule {
                    when: AutoRulePredicate::LanguageIs("rust".into()),
                    then: EconomyScope::Required,
                },
            ],
            ..EconomyConfig::default()
        };
        let facet = AutoRuleFacet {
            language: Some("rust".into()),
            ..AutoRuleFacet::default()
        };
        assert_eq!(cfg.resolve_mint_scope(&facet), EconomyScope::Required);
    }

    #[test]
    fn auto_rule_no_match_uses_default() {
        let cfg = EconomyConfig {
            auto_mint_default: EconomyScope::Required,
            auto_rules: vec![AutoRule {
                when: AutoRulePredicate::LanguageIs("go".into()),
                then: EconomyScope::MetaOnly,
            }],
            ..EconomyConfig::default()
        };
        let facet = AutoRuleFacet {
            language: Some("rust".into()),
            ..AutoRuleFacet::default()
        };
        assert_eq!(cfg.resolve_mint_scope(&facet), EconomyScope::Required);
    }

    #[test]
    fn serde_roundtrip_default() {
        let cfg = EconomyConfig::default();
        let json = serde_json::to_string(&cfg).unwrap();
        let back: EconomyConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(cfg, back);
    }

    #[test]
    fn predicate_loc_bound() {
        let pred = AutoRulePredicate::LocAtMost(100);
        assert!(pred.matches(&AutoRuleFacet {
            loc: Some(50),
            ..Default::default()
        }));
        assert!(pred.matches(&AutoRuleFacet {
            loc: Some(100),
            ..Default::default()
        }));
        assert!(!pred.matches(&AutoRuleFacet {
            loc: Some(101),
            ..Default::default()
        }));
        assert!(!pred.matches(&AutoRuleFacet {
            loc: None,
            ..Default::default()
        }));
    }

    // ── A2d HybridSubPolicy ──────────────────────────────────────────────────

    #[test]
    fn a2d_balanced_equals_preset_paid() {
        assert_eq!(
            HybridSubPolicy::Balanced.policy(),
            ParticipationPolicy::preset_paid()
        );
    }

    #[test]
    fn a2d_borrow_first_disables_all_mint_and_attest() {
        let p = HybridSubPolicy::BorrowFirst.policy();
        assert!(!p.mint_required && !p.mint_meta_only);
        assert!(!p.attest_required && !p.attest_meta_only);
        assert!(p.borrow_required && p.borrow_meta_only);
    }

    #[test]
    fn a2d_contribute_first_disables_all_borrow() {
        let p = HybridSubPolicy::ContributeFirst.policy();
        assert!(!p.borrow_required && !p.borrow_meta_only);
        assert!(p.mint_required && p.mint_meta_only);
        assert!(p.attest_required && p.attest_meta_only);
    }

    #[test]
    fn a2d_required_focused_shuts_meta_mint_and_attest() {
        let p = HybridSubPolicy::RequiredFocused.policy();
        assert!(p.mint_required && !p.mint_meta_only);
        assert!(p.attest_required && !p.attest_meta_only);
        // Both borrows stay on — the "focused" node still consumes freely.
        assert!(p.borrow_required && p.borrow_meta_only);
    }

    #[test]
    fn a2d_meta_focused_shuts_required_mint_and_attest() {
        let p = HybridSubPolicy::MetaFocused.policy();
        assert!(!p.mint_required && p.mint_meta_only);
        assert!(!p.attest_required && p.attest_meta_only);
        assert!(p.borrow_required && p.borrow_meta_only);
    }

    #[test]
    fn a2d_no_variant_enables_fund_pool_by_default() {
        for v in [
            HybridSubPolicy::Balanced,
            HybridSubPolicy::BorrowFirst,
            HybridSubPolicy::ContributeFirst,
            HybridSubPolicy::RequiredFocused,
            HybridSubPolicy::MetaFocused,
        ] {
            assert!(
                !v.policy().fund_pool,
                "{:?} must not enable fund_pool by default",
                v
            );
        }
    }

    #[test]
    fn a2d_default_is_balanced() {
        assert_eq!(HybridSubPolicy::default(), HybridSubPolicy::Balanced);
    }

    #[test]
    fn a2d_serde_roundtrip_snake_case() {
        let p = HybridSubPolicy::MetaFocused;
        let s = serde_json::to_string(&p).unwrap();
        assert_eq!(s, "\"meta_focused\"");
        let back: HybridSubPolicy = serde_json::from_str(&s).unwrap();
        assert_eq!(back, p);
    }
}

/// E2: ResolveSelector cheaper-of config.
///
/// Governs the decision between rebuilding a missing fragment via the
/// executor, rebuilding via escrow (work market), and borrowing from
/// the Required rail. Off by default (back-compat); enable per node.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResolveSelectorConfig {
    /// Master switch. When `false`, callers bypass the selector.
    #[serde(default)]
    pub cheaper_of_enabled: bool,
    /// Minimum UCR balance (base units) below which borrow candidates are dropped.
    /// Defaults to 0 (never gate on floor).
    #[serde(default)]
    pub credit_floor_ucr: u64,
    /// Opaque identifier for the registered executor cost estimator.
    /// The selector passes this to the estimator-registry lookup;
    /// unknown values fall back to the default estimator.
    #[serde(default = "default_cost_estimator")]
    pub executor_cost_estimator: String,
    /// Maximum ms to wait for an escrow rebuild quote. Over the budget → drop EscrowRebuild.
    #[serde(default = "default_escrow_timeout_ms")]
    pub escrow_quote_timeout_ms: u64,
    /// E6 — fallback behaviour when the cheaper-of candidate set is empty
    /// (e.g. caller below `credit_floor_ucr`, no escrow quote, and no
    /// executor cost estimate). Defaults to [`NoFallback`] which surfaces
    /// an error — callers must decide. Flip to `DegradeToFree` to
    /// synthesise a zero-cost `UseFree` decision for the degraded mode.
    #[serde(default)]
    pub no_credit_fallback: NoCreditFallback,
}

/// E6 — fallback strategy when the selector has no feasible candidate
/// (typically because the caller is below the credit floor).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum NoCreditFallback {
    /// Surface a `NoFeasibleStrategy` error; the caller decides.
    #[default]
    NoFallback,
    /// Synthesise a zero-cost `UseFree` decision. The caller still
    /// delivers best-effort free output; no UCR flow occurs.
    DegradeToFree,
}

fn default_cost_estimator() -> String {
    "default".to_owned()
}

fn default_escrow_timeout_ms() -> u64 {
    2_000
}

impl Default for ResolveSelectorConfig {
    fn default() -> Self {
        Self {
            cheaper_of_enabled: false,
            credit_floor_ucr: 0,
            executor_cost_estimator: default_cost_estimator(),
            escrow_quote_timeout_ms: default_escrow_timeout_ms(),
            no_credit_fallback: NoCreditFallback::default(),
        }
    }
}

#[cfg(test)]
mod resolve_selector_config_tests {
    use super::*;

    #[test]
    fn default_disabled() {
        let cfg = ResolveSelectorConfig::default();
        assert!(!cfg.cheaper_of_enabled);
        assert_eq!(cfg.credit_floor_ucr, 0);
        assert_eq!(cfg.executor_cost_estimator, "default");
        assert_eq!(cfg.escrow_quote_timeout_ms, 2_000);
        assert_eq!(cfg.no_credit_fallback, NoCreditFallback::NoFallback);
    }

    #[test]
    fn serde_roundtrip() {
        let cfg = ResolveSelectorConfig {
            cheaper_of_enabled: true,
            credit_floor_ucr: 100_000_000,
            executor_cost_estimator: "custom".to_owned(),
            escrow_quote_timeout_ms: 5_000,
            no_credit_fallback: NoCreditFallback::DegradeToFree,
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let back: ResolveSelectorConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(cfg, back);
    }

    #[test]
    fn legacy_record_deserializes_with_defaults() {
        let back: ResolveSelectorConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(back, ResolveSelectorConfig::default());
    }
}
