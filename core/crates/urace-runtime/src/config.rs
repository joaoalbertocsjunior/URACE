//! Runtime configuration — `RuntimeConfig` struct, load/save, schema validation.
//!
//! Ported from `runtime/urace/config_access.py` and `runtime/urace/config_schema.py`.
//!
//! Config is stored at `~/.urace/config.yaml` (YAML is preferred for new installs).
//! `~/.urace/config.json` is accepted on load for backward compatibility.
//! All mutations must go through the authority check before taking effect (§62z).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
pub use urace_config::{validate_reward_rates, RewardRatesConfig};

// ── Constrained string enums — invalid values fail at deserialise time ───────

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Default,
    strum_macros::Display,
    strum_macros::EnumString,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum NetworkMode {
    Intranet,
    #[default]
    Hybrid,
    Internet,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Default,
    strum_macros::Display,
    strum_macros::EnumString,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Effort {
    Low,
    #[default]
    Medium,
    High,
    Inherit,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Default,
    strum_macros::Display,
    strum_macros::EnumString,
)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum EvolutionMode {
    #[default]
    NecessaryOnly,
    Continuous,
    Disabled,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Default,
    strum_macros::Display,
    strum_macros::EnumString,
)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum LogLevel {
    Debug,
    Info,
    #[default]
    Warning,
    Error,
}

// ── Config structs ────────────────────────────────────────────────────────────

/// An operator-defined goal template that is merged with the auto-goal engine's
/// built-in suggestions.
///
/// Each template defines a goal that the engine can suggest when the runtime
/// starts up and no matching active goal exists. Templates are non-authoritative:
/// they are suggestions, not commands — the §62z gate still applies before the
/// goal is persisted.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GoalTemplate {
    /// Short title shown in `urace status`.
    pub title: String,
    /// Extended description of what the goal aims to improve.
    pub description: String,
    /// Name of the product metric or property being optimised (e.g. "latency_ms").
    pub target_metric: String,
    /// Priority hint in [0.0, 1.0]; higher = preferred when the auto-goal engine
    /// picks the next goal to work on.
    pub priority: f64,
    // ── KPI binding fields (Sprint 234) ──────────────────────────────────────
    /// Current value of the target metric at template creation time.
    #[serde(default)]
    pub target_metric_value: Option<f64>,
    /// "higher_is_better" or "lower_is_better".
    #[serde(default)]
    pub target_metric_direction: Option<String>,
    /// Goal auto-completes when kpi_current meets this threshold.
    #[serde(default)]
    pub target_metric_threshold: Option<f64>,
}

/// Top-level URACE runtime configuration.
///
/// Mirrors the Python `URACEConfig` Pydantic model.  Unknown keys are preserved
/// via the `extra` field (product overlays).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RuntimeConfig {
    /// Config schema version — defaults to 1.
    pub config_version: u32,

    /// Capability feature toggles.
    pub capability_flags: CapabilityFlags,

    /// P2P network settings.
    pub network: NetworkConfig,

    /// AI executor provider settings.
    pub executor: ExecutorConfig,

    /// Source adapter settings.
    pub sources: SourcesConfig,

    /// Automatic goal derivation.
    pub auto_goals: AutoGoalsConfig,

    /// Resource allocation settings.
    pub resources: ResourcesConfig,

    /// Self-evolution policy.
    pub self_evolution_policy: SelfEvolutionPolicy,

    /// Logging settings.
    pub logging: LoggingConfig,

    /// Runtime workflow (cycle) settings.
    pub runtime_workflow: RuntimeWorkflowConfig,

    /// MCP server settings.
    pub mcp: McpConfig,

    /// Operator-defined goal templates merged with the auto-goal engine's built-ins.
    ///
    /// Templates are non-authoritative suggestions: the §62z gate still applies
    /// before any template-derived goal is persisted.
    #[serde(default)]
    pub goal_templates: Vec<GoalTemplate>,

    /// When `true`, the runtime runs with Balanced autonomy, a $1/day budget ceiling,
    /// and auto-deploy disabled. Set via `urace run --safe`.
    #[serde(default)]
    pub safe_mode: bool,

    /// Minimum number of peers advertising attestation capability required before
    /// a qualification round. `urace doctor` warns when live count is below this.
    #[serde(default = "default_attestation_threshold")]
    pub attestation_threshold: u8,

    /// Active settlement rail — written by `urace settle configure`.
    /// Valid values: "lightning", "evm", "none", "managed_lightning".
    #[serde(default)]
    pub settlement_rail: String,
    /// Circuit breaker and retry resilience tuning.
    #[serde(default)]
    pub resilience: ResilienceConfig,

    /// Per-axis toggles for the adaptive auto-tuner.
    #[serde(default)]
    pub auto_tune: AutoTuneConfig,

    /// Operator-defined scope → executor bindings (G218).
    #[serde(default)]
    pub scope_executor_pins: Vec<ScopeExecutorPin>,

    /// Single-node mode: disables P2P quorum, uses local self-attestation. Default: false.
    #[serde(default)]
    pub solo_mode: bool,

    /// PR-A: require a verified payment proof before recording any borrow and creating UCR
    /// entitlements. When false, borrows are allowed without a real-money payment proof
    /// (useful for testing). Default: true.
    #[serde(default = "default_require_borrow_payment")]
    pub require_borrow_payment: bool,

    /// PR-A: seconds a borrow payment window stays valid before it is considered timed out.
    /// Default: 300 seconds.
    #[serde(default = "default_borrow_payment_timeout_secs")]
    pub borrow_payment_timeout_secs: u64,

    /// PR-E: network reward rates — relay, bootstrap, and contribution fractions of borrow_price × volume.
    /// Validated at config load: relay_rate + contribution_rate <= 0.99.
    #[serde(default)]
    pub reward_rates: RewardRatesConfig,

    /// PR-F: peg configuration — fixed UCR↔Lightning/EVM rate. `None` defers to `PegConfig::default()`.
    #[serde(default)]
    pub peg: Option<urace_config::PegConfig>,

    /// A2: dual-rail economy configuration. Tri-state mode + per-axis
    /// `ParticipationPolicy` + mint-time `AutoRule` engine.
    /// Default = Hybrid with recommended defaults (see
    /// `urace_config::EconomyConfig::default`).
    #[serde(default)]
    pub economy: urace_config::EconomyConfig,

    /// E2/E4: cheaper-of resolve selector configuration. Off by default
    /// for back-compat; flip `cheaper_of_enabled` to route the auto
    /// product-improve lifecycle through `resolve_freeform_prompt`
    /// before each executor dispatch.
    #[serde(default)]
    pub resolve_selector: urace_config::ResolveSelectorConfig,
}

fn default_attestation_threshold() -> u8 {
    2
}
fn default_require_borrow_payment() -> bool {
    true
}
fn default_borrow_payment_timeout_secs() -> u64 {
    300
}

/// Circuit breaker and retry resilience tuning — configures per-class backoff and
/// the breaker thresholds so operators can adapt to their infrastructure's reliability.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ResilienceConfig {
    /// Consecutive failures before the circuit breaker opens. Default 5.
    #[serde(default = "default_cb_failure_threshold")]
    pub circuit_breaker_failure_threshold: u32,
    /// Seconds in Open state before transitioning to HalfOpen. Default 60.
    #[serde(default = "default_cb_reset_timeout_secs")]
    pub circuit_breaker_reset_timeout_secs: u64,
    /// Initial backoff stage for rate-limit errors (seconds). Default 120.
    #[serde(default = "default_rate_limit_initial_backoff_secs")]
    pub rate_limit_initial_backoff_secs: u64,
    /// Maximum retry attempts for network errors. Default 8.
    #[serde(default = "default_network_error_max_attempts")]
    pub network_error_max_attempts: u32,
}

fn default_cb_failure_threshold() -> u32 {
    5
}
fn default_cb_reset_timeout_secs() -> u64 {
    60
}
fn default_rate_limit_initial_backoff_secs() -> u64 {
    120
}
fn default_network_error_max_attempts() -> u32 {
    8
}

impl Default for ResilienceConfig {
    fn default() -> Self {
        ResilienceConfig {
            circuit_breaker_failure_threshold: 5,
            circuit_breaker_reset_timeout_secs: 60,
            rate_limit_initial_backoff_secs: 120,
            network_error_max_attempts: 8,
        }
    }
}

/// Per-axis feature toggles for the adaptive auto-tuner (Sprint 300).
/// Each boolean enables/disables one adaptive dimension independently.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoTuneConfig {
    /// Adapt quality_threshold from observed score distribution. Default true.
    #[serde(default = "bool_true")]
    pub quality_threshold: bool,
    /// Adapt stuck_goal_timeout from p90 completion latency. Default true.
    #[serde(default = "bool_true")]
    pub stuck_goal_timeout: bool,
    /// Adapt max_concurrent_tasks from backlog/latency ratio. Default true.
    #[serde(default = "bool_true")]
    pub max_concurrent_tasks: bool,
    /// Adapt UCR mint rate from savings percentage. Default true.
    #[serde(default = "bool_true")]
    pub mint_rate: bool,
    /// Adapt model selection from AutoTuner Beta distributions. Default true.
    #[serde(default = "bool_true")]
    pub model_selection: bool,
    /// Boost goal priority from live market clearing price. Default true.
    #[serde(default = "bool_true")]
    pub market_priority_boost: bool,
    /// Recency decay factor for AutoTuner Beta distributions [0.90, 0.9999]. Default 0.99.
    #[serde(default = "default_auto_tune_decay")]
    pub decay: f64,
    /// Prior weight (fake observations from benchmarks). Default 10.0.
    #[serde(default = "default_auto_tune_prior_weight")]
    pub prior_weight: f64,
    /// Minimum observations before the auto-tuner adjusts a parameter. Default 5.
    #[serde(default = "default_auto_tune_min_obs")]
    pub min_observations: u32,
    /// Minimum cycles between successive adjustments (dampening). Default 10.
    #[serde(default = "default_auto_tune_interval")]
    pub adjustment_interval_cycles: u32,
    /// Minimum relative change (%) required to trigger an adjustment. Default 5.0.
    #[serde(default = "default_auto_tune_change_pct")]
    pub change_threshold_pct: f64,
}

fn bool_true() -> bool {
    true
}
fn default_auto_tune_decay() -> f64 {
    0.99
}
fn default_auto_tune_prior_weight() -> f64 {
    10.0
}
fn default_auto_tune_min_obs() -> u32 {
    5
}
fn default_auto_tune_interval() -> u32 {
    10
}
fn default_auto_tune_change_pct() -> f64 {
    5.0
}

impl Default for AutoTuneConfig {
    fn default() -> Self {
        AutoTuneConfig {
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

/// Bind all goals/tasks whose scope matches `scope_glob` to a specific executor.
///
/// Pattern: simple glob syntax — `*` matches any sequence of characters.
/// Example: `scope_glob = "code*"` binds `code_generation`, `code_review`, etc.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScopeExecutorPin {
    /// Glob pattern matched against the task's `capability_tag` or scope string.
    #[serde(default)]
    pub scope_glob: String,
    /// Logical agent ID to route to (e.g. `"claude"`, `"codex"`, `"openhands"`).
    #[serde(default)]
    pub executor_id: String,
}

impl ScopeExecutorPin {
    pub fn matches(&self, scope: &str) -> bool {
        glob_match(&self.scope_glob, scope)
    }
}

fn glob_match(pattern: &str, s: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = s.chars().collect();
    glob_match_inner(&p, &t)
}

fn glob_match_inner(p: &[char], s: &[char]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some(&'*'), _) => {
            glob_match_inner(&p[1..], s) || (!s.is_empty() && glob_match_inner(p, &s[1..]))
        }
        (Some(pc), Some(sc)) if pc == sc => glob_match_inner(&p[1..], &s[1..]),
        _ => false,
    }
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        RuntimeConfig {
            config_version: 1,
            capability_flags: CapabilityFlags::default(),
            network: NetworkConfig::default(),
            executor: ExecutorConfig::default(),
            sources: SourcesConfig::default(),
            auto_goals: AutoGoalsConfig::default(),
            resources: ResourcesConfig::default(),
            self_evolution_policy: SelfEvolutionPolicy::default(),
            logging: LoggingConfig::default(),
            runtime_workflow: RuntimeWorkflowConfig::default(),
            mcp: McpConfig::default(),
            goal_templates: vec![],
            safe_mode: false,
            attestation_threshold: 2,
            settlement_rail: String::new(),
            resilience: ResilienceConfig::default(),
            auto_tune: AutoTuneConfig::default(),
            scope_executor_pins: vec![],
            solo_mode: false,
            require_borrow_payment: true,
            borrow_payment_timeout_secs: 300,
            reward_rates: RewardRatesConfig::default(),
            peg: None,
            economy: urace_config::EconomyConfig::default(),
            resolve_selector: urace_config::ResolveSelectorConfig::default(),
        }
    }
}

impl RuntimeConfig {
    /// Return the optimal zero-config profile for a home-PC node.
    ///
    /// This is the **recommended starting point** — it activates the full
    /// autonomous improvement loop, enables minting and P2P borrowing, sets
    /// internet-mode networking, and uses the `claude-sonnet-4-6` executor at
    /// medium effort. No manual YAML editing is required beyond setting API keys
    /// via environment variables (`ANTHROPIC_API_KEY`, optionally
    /// `URACE_EVM_RPC_URL` + `URACE_EVM_CONTRACT_ADDR` for EVM settlement).
    ///
    /// # Claim evidence
    /// - **Cheaper than executor**: semantic dedup short-circuits executor calls
    ///   for duplicate/similar work; executor is called only when dedup score is
    ///   in the gray zone (0.3–0.7 Jaccard range).
    /// - **Can earn money**: p2p_mint_enabled + p2p_sell_enabled allow qualified
    ///   features to mint UCR on `score_delta > 0`; EVM settlement transfers
    ///   accumulated balance to the operator's wallet.
    /// - **Truly autonomous**: Full autonomy + runtime_workflow.enabled means
    ///   the improvement loop runs without human input; §62z limits autonomy only
    ///   for HighValue (5-min timelock) and Critical (governance) operations.
    pub fn optimized() -> Self {
        // Resolve bootstrap peers: env var > config default [] > DNS seed fallback.
        let bootstrap_peers = resolve_bootstrap_peers(&[]);

        RuntimeConfig {
            config_version: 1,
            capability_flags: CapabilityFlags {
                executor_enabled: true,
                freeform_enabled: true,
                machine_interface_enabled: true,
                compress_enabled: true,
                decompress_enabled: true,
                p2p_mint_enabled: true,
                p2p_sell_enabled: true,
                p2p_borrow_enabled: true,
                context_mint_enabled: true,
                compliance_mode: false,
            },
            network: NetworkConfig {
                enabled: true,
                mode: NetworkMode::Internet,
                port: 7301,
                bootstrap_peers,
                advertise: true,
                relay_only: false,
                admission_quarantine_enabled: true,
                relay_failure_threshold: 5,
                direct_failure_threshold: 2,
                stun_server: default_stun_server(),
                max_bids_per_peer_per_window: default_max_bids_per_peer(),
                bid_rate_window_secs: default_bid_rate_window_secs(),
                dns_seeds: vec![],
                mdns_disabled: false,
            },
            executor: ExecutorConfig {
                enabled: true,
                freeform_max_tokens_per_24h: 500_000,
                freeform_confidence_threshold: 0.75,
                agora_quorum_threshold: 0.5,
                agora_proposal_ttl_hours: 72,
                openhands_base_url: None,
                request_timeout_secs: 120,
                max_output_bytes: default_max_output_bytes(),
                extra_forbidden_patterns: vec![],
                intent_confidence_threshold: default_intent_confidence_threshold(),
                fallback_llm_endpoint: None,
                semantic_injection_check: true,
            },
            sources: SourcesConfig {
                auto_sync_interval_s: 300,
                allow_act: true,
                act_audit_all: true,
                sources_mcp_url: None,
            },
            auto_goals: AutoGoalsConfig {
                enabled: true,
                replenish_backlog: true,
                max_task_age_cycles: default_max_task_age_cycles(),
                stuck_goal_timeout_secs: default_stuck_goal_timeout_secs(),
                max_concurrent_tasks: default_max_concurrent_tasks(),
                max_passes: default_max_passes(),
                quality_threshold: default_quality_threshold(),
            },
            resources: ResourcesConfig {
                effort: Effort::Medium,
                max_total_usd: 0.0,
            },
            self_evolution_policy: SelfEvolutionPolicy {
                mode: EvolutionMode::NecessaryOnly,
            },
            logging: LoggingConfig {
                level: LogLevel::Info,
                format: "text".to_string(),
                file: String::new(),
                max_bytes: 10_485_760,
                backup_count: 5,
                audit_tier: true,
                m2m_stream: true,
                m2m_diagnostic: false,
                redact_executor_output: true,
            },
            runtime_workflow: RuntimeWorkflowConfig {
                enabled: true,
                auto_deploy: true,
                interval_seconds: 10800, // 3 hours
                max_cycles: 0,
            },
            mcp: McpConfig {
                enabled: false,
                port: 7399,
                bind_addr: "127.0.0.1".to_string(),
            },
            goal_templates: vec![],
            attestation_threshold: 2,
            safe_mode: false,
            settlement_rail: String::new(),
            resilience: ResilienceConfig::default(),
            auto_tune: AutoTuneConfig::default(),
            scope_executor_pins: vec![],
            solo_mode: false,
            require_borrow_payment: true,
            borrow_payment_timeout_secs: 300,
            reward_rates: RewardRatesConfig::default(),
            peg: None,
            economy: urace_config::EconomyConfig::default(),
            resolve_selector: urace_config::ResolveSelectorConfig::default(),
        }
    }

    /// Return a safe preset for 24-hour unattended runs.
    ///
    /// Identical to `optimized()` except:
    /// - `safe_mode = true` (triggers Balanced autonomy in `LoopContext::new`)
    /// - `resources.max_total_usd = 1.0` ($1 daily spending ceiling)
    /// - `runtime_workflow.auto_deploy = false`
    /// - `mcp.enabled = false`
    pub fn safe_mode() -> Self {
        let mut cfg = Self::optimized();
        cfg.safe_mode = true;
        cfg.resources.max_total_usd = 1.0;
        cfg.runtime_workflow.auto_deploy = false;
        cfg.mcp.enabled = false;
        cfg
    }

    /// Enable P2P networking on `port` with the given `bootstrap_peers`.
    ///
    /// Bootstrap peers use the format `"peer_id@host:port"`.
    /// This is a one-call opt-in that makes P2P routing testable without touching
    /// the full `NetworkConfig` struct.
    pub fn with_p2p(mut self, port: u16, bootstrap_peers: Vec<String>) -> Self {
        self.network.enabled = true;
        self.network.port = port;
        self.network.bootstrap_peers = bootstrap_peers;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CapabilityFlags {
    pub executor_enabled: bool,
    pub freeform_enabled: bool,
    pub machine_interface_enabled: bool,
    pub compress_enabled: bool,
    pub decompress_enabled: bool,
    pub p2p_mint_enabled: bool,
    pub p2p_sell_enabled: bool,
    pub p2p_borrow_enabled: bool,
    pub context_mint_enabled: bool,
    pub compliance_mode: bool,
}

impl Default for CapabilityFlags {
    fn default() -> Self {
        CapabilityFlags {
            executor_enabled: true,
            freeform_enabled: true,
            machine_interface_enabled: true,
            compress_enabled: true,
            decompress_enabled: true,
            p2p_mint_enabled: false,
            p2p_sell_enabled: false,
            p2p_borrow_enabled: false,
            context_mint_enabled: true,
            compliance_mode: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub enabled: bool,
    pub mode: NetworkMode,
    pub port: u16,
    pub bootstrap_peers: Vec<String>,
    pub advertise: bool,
    pub relay_only: bool,
    pub admission_quarantine_enabled: bool,
    pub relay_failure_threshold: u32,
    pub direct_failure_threshold: u32,
    /// STUN server for external IP discovery. Default: "stun.l.google.com:19302".
    #[serde(default = "default_stun_server")]
    pub stun_server: String,
    /// Maximum bids a single peer may submit per `bid_rate_window_secs`. Default 100.
    #[serde(default = "default_max_bids_per_peer")]
    pub max_bids_per_peer_per_window: usize,
    /// Rolling window for bid rate limiting (seconds). Default 60.
    #[serde(default = "default_bid_rate_window_secs")]
    pub bid_rate_window_secs: u64,
    /// DNS seed hostnames in `"hostname:port"` format. Resolved at startup, non-fatal on failure.
    #[serde(default)]
    pub dns_seeds: Vec<String>,
    /// When true, skip mDNS LAN discovery.
    #[serde(default)]
    pub mdns_disabled: bool,
}

fn default_stun_server() -> String {
    "stun.l.google.com:19302".to_owned()
}
fn default_max_bids_per_peer() -> usize {
    100
}
fn default_bid_rate_window_secs() -> u64 {
    60
}

impl Default for NetworkConfig {
    fn default() -> Self {
        NetworkConfig {
            enabled: false,
            mode: NetworkMode::Hybrid,
            port: 7301,
            bootstrap_peers: vec![],
            advertise: false,
            relay_only: false,
            admission_quarantine_enabled: true,
            relay_failure_threshold: 5,
            direct_failure_threshold: 2,
            stun_server: default_stun_server(),
            max_bids_per_peer_per_window: 100,
            bid_rate_window_secs: 60,
            dns_seeds: vec![],
            mdns_disabled: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ExecutorConfig {
    pub enabled: bool,
    pub freeform_max_tokens_per_24h: u64,
    pub freeform_confidence_threshold: f64,
    pub agora_quorum_threshold: f64,
    pub agora_proposal_ttl_hours: u32,
    /// Base URL for a live OpenHands server (e.g. "http://localhost:3000").
    /// When `None`, the sandbox ExecutorPool handles all work locally.
    /// When `Some(url)`, tasks are dispatched via OpenHandsAdapter instead.
    #[serde(default)]
    pub openhands_base_url: Option<String>,
    /// HTTP request timeout for OpenHands adapter calls (seconds). Default 120.
    #[serde(default = "default_request_timeout_secs")]
    pub request_timeout_secs: u64,
    /// Maximum output size in bytes from executor results. Default 1 MB.
    #[serde(default = "default_max_output_bytes")]
    pub max_output_bytes: usize,
    /// Extra forbidden patterns appended to the output validator's built-in list.
    #[serde(default)]
    pub extra_forbidden_patterns: Vec<String>,
    /// Minimum confidence for Claude intent parser before asking for clarification. Default 0.7.
    #[serde(default = "default_intent_confidence_threshold")]
    pub intent_confidence_threshold: f32,
    /// OpenAI-compatible fallback endpoint for intent parsing when Anthropic API is unavailable.
    /// Example: "http://localhost:8080". When `None`, falls directly to heuristic on Anthropic failure.
    #[serde(default)]
    pub fallback_llm_endpoint: Option<String>,
    /// Enable semantic injection scanning of JSON string field values in executor output. Default true.
    #[serde(default = "bool_true")]
    pub semantic_injection_check: bool,
}

fn default_request_timeout_secs() -> u64 {
    120
}
fn default_max_output_bytes() -> usize {
    1_048_576
}
fn default_intent_confidence_threshold() -> f32 {
    0.7
}

impl Default for ExecutorConfig {
    fn default() -> Self {
        ExecutorConfig {
            enabled: false,
            freeform_max_tokens_per_24h: 200_000,
            freeform_confidence_threshold: 0.8,
            agora_quorum_threshold: 0.5,
            agora_proposal_ttl_hours: 72,
            openhands_base_url: None,
            request_timeout_secs: 120,
            max_output_bytes: 1_048_576,
            extra_forbidden_patterns: vec![],
            intent_confidence_threshold: 0.7,
            fallback_llm_endpoint: None,
            semantic_injection_check: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SourcesConfig {
    /// Seconds between automatic source sync cycles (0 = disabled).
    pub auto_sync_interval_s: u64,
    /// Enable act() path globally.
    pub allow_act: bool,
    /// Log every act() call regardless of outcome.
    pub act_audit_all: bool,
    /// URL of the sources-lib MCP server (default: http://127.0.0.1:7700).
    pub sources_mcp_url: Option<String>,
}

impl Default for SourcesConfig {
    fn default() -> Self {
        SourcesConfig {
            auto_sync_interval_s: 300,
            allow_act: false,
            act_audit_all: true,
            sources_mcp_url: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoGoalsConfig {
    pub enabled: bool,
    pub replenish_backlog: bool,
    /// Cycles before a pending work item is considered stale and removed.
    /// Default 100 — prevents tasks accumulating from crashed cycles.
    #[serde(default = "default_max_task_age_cycles")]
    pub max_task_age_cycles: u64,
    /// Seconds an Active goal may remain without progress before being reset to Pending.
    /// Default 300 (5 minutes) — prevents goals stalling forever when stub planner
    /// or execution failure leaves a goal Active indefinitely.
    #[serde(default = "default_stuck_goal_timeout_secs")]
    pub stuck_goal_timeout_secs: u64,
    /// Maximum tasks `derive_work_from_goals()` may post per cycle.
    /// Prevents unbounded fan-out when the Pending backlog is large.
    #[serde(default = "default_max_concurrent_tasks")]
    pub max_concurrent_tasks: u64,
    /// Maximum re-queue passes before a goal is cancelled. 0 = no limit. Default: 5.
    #[serde(default = "default_max_passes")]
    pub max_passes: u32,
    /// Minimum quality score [0.0, 1.0] required before a goal result is accepted.
    /// Results below this threshold re-queue the goal for another improvement pass.
    /// Default: 0.6 (matches DEFAULT_QUALITY_FLOOR in urace-qualification).
    #[serde(default = "default_quality_threshold")]
    pub quality_threshold: f64,
}

fn default_max_task_age_cycles() -> u64 {
    100
}
fn default_stuck_goal_timeout_secs() -> u64 {
    300
}
fn default_max_concurrent_tasks() -> u64 {
    8
}
fn default_max_passes() -> u32 {
    5
}
fn default_quality_threshold() -> f64 {
    0.6
}

impl Default for AutoGoalsConfig {
    fn default() -> Self {
        AutoGoalsConfig {
            enabled: false,
            replenish_backlog: true,
            max_task_age_cycles: default_max_task_age_cycles(),
            stuck_goal_timeout_secs: default_stuck_goal_timeout_secs(),
            max_concurrent_tasks: default_max_concurrent_tasks(),
            max_passes: default_max_passes(),
            quality_threshold: default_quality_threshold(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourcesConfig {
    pub effort: Effort,
    /// Maximum total USD spend across all scopes. When reached, dispatch_work
    /// skips the entire task loop and emits BudgetExhausted. 0.0 = no limit.
    #[serde(default)]
    pub max_total_usd: f64,
}

impl Default for ResourcesConfig {
    fn default() -> Self {
        ResourcesConfig {
            effort: Effort::Medium,
            max_total_usd: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SelfEvolutionPolicy {
    pub mode: EvolutionMode,
}

impl Default for SelfEvolutionPolicy {
    fn default() -> Self {
        SelfEvolutionPolicy {
            mode: EvolutionMode::NecessaryOnly,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LoggingConfig {
    pub level: LogLevel,
    /// "text" | "json"
    pub format: String,
    pub file: String,
    pub max_bytes: u64,
    pub backup_count: u32,
    pub audit_tier: bool,
    pub m2m_stream: bool,
    pub m2m_diagnostic: bool,
    pub redact_executor_output: bool,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        LoggingConfig {
            level: LogLevel::Warning,
            format: "text".to_string(),
            file: String::new(),
            max_bytes: 10_485_760,
            backup_count: 5,
            audit_tier: true,
            m2m_stream: true,
            m2m_diagnostic: false,
            redact_executor_output: true,
        }
    }
}

/// Runtime cycle (workflow) settings — from `runtime_cycle_cli.py`.
///
/// Validation: `interval_seconds` must be in [60, 86400].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RuntimeWorkflowConfig {
    pub enabled: bool,
    pub auto_deploy: bool,
    /// Seconds between improvement cycles. Must be [60, 86400].
    pub interval_seconds: u32,
    /// Exit after this many cycles (0 = run forever). Wired from `--max-cycles` / `--cycles`.
    #[serde(default)]
    pub max_cycles: u64,
}

impl Default for RuntimeWorkflowConfig {
    fn default() -> Self {
        RuntimeWorkflowConfig {
            enabled: false,
            auto_deploy: true,
            interval_seconds: 10800,
            max_cycles: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct McpConfig {
    pub enabled: bool,
    pub port: u16,
    pub bind_addr: String,
}

impl Default for McpConfig {
    fn default() -> Self {
        McpConfig {
            enabled: false,
            port: 7399,
            bind_addr: "127.0.0.1".to_string(),
        }
    }
}

// ── Schema validation errors ──────────────────────────────────────────────────

/// A single schema validation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    pub path: String,
    pub message: String,
    /// Hard errors block startup; warnings are printed but do not stop the daemon.
    pub hard: bool,
}

impl ValidationError {
    fn warn(path: &str, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
            hard: false,
        }
    }
    fn error(path: &str, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
            hard: true,
        }
    }
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// Validate a `RuntimeConfig` against schema constraints.
///
/// Returns a list of validation errors.  An empty list means the config is valid.
pub fn validate(cfg: &RuntimeConfig) -> Vec<ValidationError> {
    let mut errors = Vec::new();

    if cfg.config_version < 1 {
        errors.push(ValidationError::warn("config_version", "must be >= 1"));
    }
    if cfg.network.port == 0 {
        errors.push(ValidationError::warn(
            "network.port",
            "must be in [1, 65535]",
        ));
    }
    if !(0.0..=1.0).contains(&cfg.executor.freeform_confidence_threshold) {
        errors.push(ValidationError::warn(
            "executor.freeform_confidence_threshold",
            "must be in [0.0, 1.0]",
        ));
    }
    if !(0.0..=1.0).contains(&cfg.executor.agora_quorum_threshold) {
        errors.push(ValidationError::warn(
            "executor.agora_quorum_threshold",
            "must be in [0.0, 1.0]",
        ));
    }
    if cfg.executor.agora_proposal_ttl_hours < 1 {
        errors.push(ValidationError::warn(
            "executor.agora_proposal_ttl_hours",
            "must be >= 1",
        ));
    }
    let iv = cfg.runtime_workflow.interval_seconds;
    if !(60..=86400).contains(&iv) {
        errors.push(ValidationError::warn(
            "runtime_workflow.interval_seconds",
            format!("must be in [60, 86400], got {iv}"),
        ));
    }

    // auto_goals — hard errors block startup
    if !(0.0..=1.0).contains(&cfg.auto_goals.quality_threshold) {
        errors.push(ValidationError::error(
            "auto_goals.quality_threshold",
            format!(
                "must be in [0.0, 1.0], got {}",
                cfg.auto_goals.quality_threshold
            ),
        ));
    }
    if cfg.auto_goals.max_concurrent_tasks == 0 {
        errors.push(ValidationError::error(
            "auto_goals.max_concurrent_tasks",
            "must be >= 1; value 0 prevents all work dispatch",
        ));
    }
    if cfg.auto_goals.stuck_goal_timeout_secs > 0 && cfg.auto_goals.stuck_goal_timeout_secs < 60 {
        errors.push(ValidationError::error(
            "auto_goals.stuck_goal_timeout_secs",
            format!(
                "must be 0 (disabled) or >= 60, got {}",
                cfg.auto_goals.stuck_goal_timeout_secs
            ),
        ));
    }
    if cfg.resources.max_total_usd < 0.0 {
        errors.push(ValidationError::error(
            "resources.max_total_usd",
            format!("must be >= 0.0, got {}", cfg.resources.max_total_usd),
        ));
    }

    errors
}

// ── Load / save ───────────────────────────────────────────────────────────────

/// Return the default config file path: `~/.urace/config.yaml`.
///
/// If `~/.urace/config.json` already exists and no YAML file is present,
/// callers may pass the JSON path directly — `load()` auto-detects format.
pub fn default_config_path() -> PathBuf {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    let urace_dir = PathBuf::from(home).join(".urace");
    // Prefer YAML; fall back to JSON for existing installs.
    let yaml = urace_dir.join("config.yaml");
    if !yaml.exists() {
        let json = urace_dir.join("config.json");
        if json.exists() {
            return json;
        }
    }
    yaml
}

/// Load config from `path`.  Returns `RuntimeConfig::default()` if the file
/// does not exist yet (first-run scenario).
///
/// Format is auto-detected from the file extension (`.yaml`/`.yml` → YAML, else JSON).
pub fn load(path: &std::path::Path) -> Result<RuntimeConfig> {
    if !path.exists() {
        return Ok(RuntimeConfig::default());
    }
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("reading config from {}", path.display()))?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let cfg: RuntimeConfig = if ext == "yaml" || ext == "yml" {
        serde_yaml::from_str(&raw)
            .with_context(|| format!("parsing YAML config from {}", path.display()))?
    } else {
        serde_json::from_str(&raw)
            .with_context(|| format!("parsing JSON config from {}", path.display()))?
    };
    validate_reward_rates(&cfg.reward_rates)
        .map_err(|e| anyhow::anyhow!("invalid reward_rates in config: {e}"))?;
    Ok(cfg)
}

/// Save config to `path` using an atomic rename.
///
/// Writes YAML when `path` has a `.yaml`/`.yml` extension, JSON otherwise.
/// Creates parent directories if they do not exist.
/// NOTE: callers MUST have cleared the authority gate before calling this.
pub fn save(cfg: &RuntimeConfig, path: &std::path::Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating config dir {}", parent.display()))?;
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let content = if ext == "yaml" || ext == "yml" {
        serde_yaml::to_string(cfg).with_context(|| "serialising config to YAML")?
    } else {
        serde_json::to_string_pretty(cfg)?
    };
    let tmp_ext = if ext == "yaml" {
        "yaml.tmp"
    } else {
        "json.tmp"
    };
    let tmp = path.with_extension(tmp_ext);
    std::fs::write(&tmp, content.as_bytes())
        .with_context(|| format!("writing config to {}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .with_context(|| format!("renaming config tmp file to {}", path.display()))?;
    Ok(())
}

/// DNS seed domain queried when no bootstrap peers are configured.
const DNS_SEED_DOMAIN: &str = "_urace-peers.urace.dev";

/// Resolve bootstrap peers with priority: env var > config file > DNS seed fallback.
///
/// Returns an empty vec on total failure — standalone mode is acceptable.
pub fn resolve_bootstrap_peers(config_peers: &[String]) -> Vec<String> {
    // Priority 1: env var (comma-separated "peer_id@host:port")
    let env_peers: Vec<String> = std::env::var("URACE_BOOTSTRAP_PEERS")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    if !env_peers.is_empty() {
        return env_peers;
    }

    // Priority 2: config file peers
    if !config_peers.is_empty() {
        return config_peers.to_vec();
    }

    // Priority 3: DNS TXT seed fallback
    match resolve_dns_seed_peers(DNS_SEED_DOMAIN) {
        Ok(peers) if !peers.is_empty() => {
            tracing::info!(
                domain = DNS_SEED_DOMAIN,
                count = peers.len(),
                "bootstrap peers resolved via DNS seed"
            );
            peers
        }
        Ok(_) => {
            tracing::debug!(
                domain = DNS_SEED_DOMAIN,
                "DNS seed returned no peers — standalone mode"
            );
            vec![]
        }
        Err(e) => {
            tracing::debug!(domain = DNS_SEED_DOMAIN, error = %e, "DNS seed lookup failed — standalone mode");
            vec![]
        }
    }
}

/// Resolve bootstrap peers from a DNS TXT record at `domain`.
///
/// Exposed for integration tests and operator tooling. Calls `dig +short TXT`
/// with a 2s timeout and parses `peer_id@host:port` entries from the response.
/// Returns an empty vec (not an error) when the record exists but contains no
/// valid peers; returns `Err` only when `dig` itself is unavailable.
pub fn resolve_bootstrap_peers_from_dns(domain: &str) -> anyhow::Result<Vec<String>> {
    resolve_dns_seed_peers(domain)
}

/// Query `domain` for TXT records and parse `peer_id@host:port` entries.
/// Uses `dig +short TXT` with a 2s timeout. Fails gracefully on any error.
fn resolve_dns_seed_peers(domain: &str) -> anyhow::Result<Vec<String>> {
    let output = std::process::Command::new("dig")
        .args(["+short", "+time=2", "+tries=1", "TXT", domain])
        .output()
        .with_context(|| "dig not found — DNS seed lookup skipped")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let peers: Vec<String> = stdout
        .lines()
        .flat_map(|line| {
            // TXT records arrive as `"peer_id@host:port"` — strip surrounding quotes.
            let stripped = line.trim().trim_matches('"');
            stripped
                .split_whitespace()
                .map(|s| s.trim_matches('"').to_owned())
        })
        .filter(|s| s.contains('@') && s.contains(':'))
        .collect();
    Ok(peers)
}

/// Returns a human-readable summary of active config fields for operator display.
pub fn summarize(cfg: &RuntimeConfig) -> String {
    format!(
        "RuntimeConfig {{ max_concurrent_tasks={}, attestation_threshold={} }}",
        cfg.auto_goals.max_concurrent_tasks, cfg.attestation_threshold,
    )
}

/// Validates that config fields are internally consistent.
/// Returns a list of coherence warnings (empty = coherent).
pub fn validate_config_coherence(cfg: &RuntimeConfig) -> Vec<String> {
    let mut warnings = Vec::new();
    if cfg.attestation_threshold == 0 {
        warnings
            .push("attestation_threshold is 0 — all peers accepted without attestation".to_owned());
    }
    warnings
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn solo_mode_defaults_to_false() {
        let cfg = RuntimeConfig::default();
        assert!(!cfg.solo_mode, "solo_mode must default to false");
    }

    #[test]
    fn solo_mode_round_trips_through_json() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = RuntimeConfig::default();
        cfg.solo_mode = true;
        save(&cfg, &path).unwrap();
        let loaded = load(&path).unwrap();
        assert!(loaded.solo_mode, "solo_mode=true must survive save/load");
    }

    #[test]
    fn solo_mode_absent_in_json_deserialises_as_false() {
        // Old configs without solo_mode must deserialise without error.
        let json = r#"{}"#;
        let cfg: RuntimeConfig = serde_json::from_str(json).unwrap();
        assert!(!cfg.solo_mode);
    }

    #[test]
    fn default_config_validates_cleanly() {
        let cfg = RuntimeConfig::default();
        let errors = validate(&cfg);
        assert!(
            errors.is_empty(),
            "default config should be valid, got: {errors:?}"
        );
    }

    #[test]
    fn load_missing_returns_default() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let cfg = load(&path).unwrap();
        assert_eq!(cfg.config_version, 1);
        assert!(!cfg.executor.enabled);
    }

    #[test]
    fn save_and_reload_roundtrip() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");

        let mut cfg = RuntimeConfig::default();
        cfg.executor.enabled = true;
        cfg.network.port = 7302;
        cfg.logging.level = LogLevel::Debug;

        save(&cfg, &path).unwrap();

        let loaded = load(&path).unwrap();
        assert!(loaded.executor.enabled);
        assert_eq!(loaded.network.port, 7302);
        assert_eq!(loaded.logging.level, LogLevel::Debug);
    }

    #[test]
    fn invalid_network_mode_rejected_at_deserialise() {
        let json = r#"{"mode":"INVALID_MODE"}"#;
        let result = serde_json::from_str::<NetworkConfig>(json);
        assert!(result.is_err(), "invalid mode must be rejected by serde");
    }

    #[test]
    fn validation_catches_bad_interval() {
        let mut cfg = RuntimeConfig::default();
        cfg.runtime_workflow.interval_seconds = 10; // below min 60
        let errors = validate(&cfg);
        assert!(
            errors
                .iter()
                .any(|e| e.path == "runtime_workflow.interval_seconds"),
            "expected interval error, got: {errors:?}"
        );
    }

    #[test]
    fn invalid_evolution_mode_rejected_at_deserialise() {
        let json = r#"{"mode":"ALWAYS"}"#;
        let result = serde_json::from_str::<SelfEvolutionPolicy>(json);
        assert!(result.is_err(), "invalid mode must be rejected by serde");
    }

    #[test]
    fn atomic_write_produces_valid_json() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let cfg = RuntimeConfig::default();
        save(&cfg, &path).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(parsed.is_object());
    }

    #[test]
    fn yaml_save_and_reload_roundtrip() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yaml");
        let mut cfg = RuntimeConfig::default();
        cfg.network.port = 7310;
        cfg.logging.level = LogLevel::Debug;
        save(&cfg, &path).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        // YAML file should not contain JSON braces at the top level
        assert!(!raw.trim_start().starts_with('{'), "expected YAML output");
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.network.port, 7310);
        assert_eq!(loaded.logging.level, LogLevel::Debug);
    }

    #[test]
    fn load_json_fallback() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = RuntimeConfig::default();
        cfg.network.port = 7320;
        save(&cfg, &path).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.network.port, 7320);
    }

    #[test]
    fn with_p2p_enables_network_and_wires_peers() {
        let cfg = RuntimeConfig::default().with_p2p(7401, vec!["peer@127.0.0.1:7402".into()]);
        assert!(
            cfg.network.enabled,
            "network should be enabled after with_p2p"
        );
        assert_eq!(cfg.network.port, 7401);
        assert_eq!(cfg.network.bootstrap_peers, vec!["peer@127.0.0.1:7402"]);
    }

    #[test]
    fn with_p2p_preserves_other_config_fields() {
        let base = RuntimeConfig::default();
        let cfg = base.with_p2p(7401, vec![]);
        // Non-network fields should be unchanged from default.
        assert_eq!(
            cfg.sources.auto_sync_interval_s,
            RuntimeConfig::default().sources.auto_sync_interval_s
        );
        assert_eq!(cfg.logging.level, RuntimeConfig::default().logging.level);
    }

    #[test]
    fn openhands_base_url_round_trips_through_yaml() {
        let mut cfg = RuntimeConfig::default();
        cfg.executor.openhands_base_url = Some("http://localhost:3000".into());

        let yaml = serde_yaml::to_string(&cfg).unwrap();
        let loaded: RuntimeConfig = serde_yaml::from_str(&yaml).unwrap();

        assert_eq!(
            loaded.executor.openhands_base_url.as_deref(),
            Some("http://localhost:3000")
        );
    }

    #[test]
    fn openhands_base_url_defaults_none_in_yaml() {
        let cfg = RuntimeConfig::default();
        let yaml = serde_yaml::to_string(&cfg).unwrap();
        let loaded: RuntimeConfig = serde_yaml::from_str(&yaml).unwrap();
        assert!(loaded.executor.openhands_base_url.is_none());
    }

    #[test]
    fn config_validate_errors() {
        let mut cfg = RuntimeConfig::default();

        // Default config must be valid.
        let issues = super::validate(&cfg);
        assert!(
            issues.iter().filter(|e| e.hard).count() == 0,
            "default config must have no hard errors"
        );

        // quality_threshold out of range → hard error.
        cfg.auto_goals.quality_threshold = 2.0;
        let issues = super::validate(&cfg);
        let hard: Vec<_> = issues.iter().filter(|e| e.hard).collect();
        assert!(
            hard.iter()
                .any(|e| e.path == "auto_goals.quality_threshold"),
            "quality_threshold 2.0 must produce a hard error"
        );

        // max_concurrent_tasks = 0 → hard error.
        cfg.auto_goals.quality_threshold = 0.5;
        cfg.auto_goals.max_concurrent_tasks = 0;
        let issues = super::validate(&cfg);
        assert!(
            issues
                .iter()
                .any(|e| e.hard && e.path == "auto_goals.max_concurrent_tasks"),
            "max_concurrent_tasks 0 must produce a hard error"
        );

        // stuck_goal_timeout_secs = 1 → hard error.
        cfg.auto_goals.max_concurrent_tasks = 1;
        cfg.auto_goals.stuck_goal_timeout_secs = 1;
        let issues = super::validate(&cfg);
        assert!(
            issues
                .iter()
                .any(|e| e.hard && e.path == "auto_goals.stuck_goal_timeout_secs"),
            "stuck_goal_timeout_secs 1 must produce a hard error"
        );

        // stuck_goal_timeout_secs = 0 (disabled) → no error.
        cfg.auto_goals.stuck_goal_timeout_secs = 0;
        let issues = super::validate(&cfg);
        assert!(
            !issues
                .iter()
                .any(|e| e.path == "auto_goals.stuck_goal_timeout_secs"),
            "stuck_goal_timeout_secs 0 (disabled) must not produce an error"
        );
    }

    #[test]
    fn resolve_bootstrap_peers_env_wins() {
        // env var takes priority over config_peers and DNS seed
        std::env::set_var(
            "URACE_BOOTSTRAP_PEERS",
            "peerA@1.2.3.4:7301,peerB@5.6.7.8:7301",
        );
        let peers = super::resolve_bootstrap_peers(&["config_peer@9.9.9.9:7301".to_owned()]);
        std::env::remove_var("URACE_BOOTSTRAP_PEERS");
        assert_eq!(peers, vec!["peerA@1.2.3.4:7301", "peerB@5.6.7.8:7301"]);
    }

    #[test]
    fn resolve_bootstrap_peers_config_fallback() {
        // config peers used when env var is absent
        std::env::remove_var("URACE_BOOTSTRAP_PEERS");
        let config = vec!["peerC@10.0.0.1:7301".to_owned()];
        let peers = super::resolve_bootstrap_peers(&config);
        assert_eq!(peers, vec!["peerC@10.0.0.1:7301"]);
    }

    #[test]
    fn resolve_bootstrap_peers_empty_no_panic() {
        // no env var, no config peers — DNS seed attempted but expected to fail in test env
        std::env::remove_var("URACE_BOOTSTRAP_PEERS");
        let peers = super::resolve_bootstrap_peers(&[]);
        // DNS seed will fail in CI (no live DNS record) — result must be empty vec, not panic
        assert!(peers.is_empty() || peers.iter().all(|p| p.contains('@')));
    }

    #[test]
    fn safe_mode_config_preset() {
        let cfg = super::RuntimeConfig::safe_mode();
        assert!(cfg.safe_mode, "safe_mode flag must be set");
        assert!(
            (cfg.resources.max_total_usd - 1.0).abs() < 1e-9,
            "daily budget must be $1.00"
        );
        assert!(
            !cfg.runtime_workflow.auto_deploy,
            "auto_deploy must be disabled"
        );
        assert!(!cfg.mcp.enabled, "MCP must be disabled in safe mode");
        // Validate passes (safe_mode preset must be internally consistent).
        let issues = super::validate(&cfg);
        let hard: Vec<_> = issues.iter().filter(|e| e.hard).collect();
        assert!(
            hard.is_empty(),
            "safe_mode preset must pass validation; hard errors: {hard:?}"
        );
    }

    // G218 — Sprint 327: scope executor pins
    #[test]
    fn executor_pin_overrides_router() {
        let mut cfg = RuntimeConfig::default();
        cfg.scope_executor_pins = vec![
            ScopeExecutorPin {
                scope_glob: "code*".into(),
                executor_id: "codex".into(),
            },
            ScopeExecutorPin {
                scope_glob: "plan*".into(),
                executor_id: "claude".into(),
            },
        ];

        assert_eq!(cfg.scope_executor_pins.len(), 2);

        // Find the pin matching "code*" and confirm it routes to "codex".
        let code_pin = cfg
            .scope_executor_pins
            .iter()
            .find(|p| p.matches("code_generation"));
        assert!(code_pin.is_some(), "code_generation should match code* pin");
        assert_eq!(code_pin.unwrap().executor_id, "codex");

        // "planning" should match "plan*" → "claude".
        let plan_pin = cfg
            .scope_executor_pins
            .iter()
            .find(|p| p.matches("planning"));
        assert!(plan_pin.is_some());
        assert_eq!(plan_pin.unwrap().executor_id, "claude");

        // "review" should not match either pin.
        let no_pin = cfg.scope_executor_pins.iter().find(|p| p.matches("review"));
        assert!(no_pin.is_none());
    }

    #[test]
    fn glob_match_star_wildcard() {
        assert!(ScopeExecutorPin {
            scope_glob: "code*".into(),
            executor_id: "x".into()
        }
        .matches("code_generation"));
        assert!(ScopeExecutorPin {
            scope_glob: "code*".into(),
            executor_id: "x".into()
        }
        .matches("code"));
        assert!(!ScopeExecutorPin {
            scope_glob: "code*".into(),
            executor_id: "x".into()
        }
        .matches("planning"));
    }
}
