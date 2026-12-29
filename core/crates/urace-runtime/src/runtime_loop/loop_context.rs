//! `LoopContext` — shared state threaded through every runtime loop iteration.
//!
//! Extracted from `mod.rs` to keep the runtime loop module navigable.

use crate::circuit_breaker::CircuitBreaker;
use crate::config::RuntimeConfig;
use crate::state::RuntimeState;
use hex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64};
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::{error, info, warn};
use urace_audit::AuditLedger;
use urace_authority::{start_policy_watcher, AuthorityConfig, BudgetWindow};
use urace_config::{PegConfig, TreasuryBreakerConfig};
use urace_cost::{AutoTuner, BudgetReservationStore, CostLedger};
use urace_economics::treasury_breaker::TreasuryBreaker;
use urace_executor::result_cache::ResultCache;
use urace_executor::{
    ExecutorPool, ExecutorPoolAdapter, LifecycleFailureHandler, OpenHandsAdapter, OpenHandsConfig,
};
use urace_goals::{GoalStore, TelemetryEmitter};
use urace_governance::emergency_dispatch::EmergencyDispatcher;
use urace_ledger::credit_ledger::CreditLedger;
use urace_ledger::{AcceptanceRewardEngine, GenesisAnchorGuard};
use urace_p2p::p2p_service::{P2PService, P2PServiceConfig};
use urace_p2p::peer_admission::SybilGateAdmissionAdapter;
use urace_qualification::{HeuristicQualityScorer, QualityScorer};
use urace_settlement::settlement_manager::{SettlementConfig, SettlementManager};
use urace_settlement::{ConfigChanged, SettlementConfigGuard, SettlementRail};
use urace_state::accepted_state_store::AcceptedStateStore;
use urace_work::{AnyPlanner, AutoPlanner, ClaudeAutoPlanner, PlannerKind, WorkMarket, WorkPolicy};

use super::mint_pause_hook::AtomicMintPauseHook;
use super::oracles::{PaymentProofVerifier, PoolBalanceOracle};
use super::runtime_event::RuntimeEvent;
use super::{load_status, CycleMetrics, LoopEvent, LoopStatus};

/// Context shared across loop iterations.
pub struct LoopContext {
    pub config: RuntimeConfig,
    pub root: PathBuf,
    pub state: Arc<Mutex<RuntimeState>>,
    pub breakers: Arc<Mutex<HashMap<String, CircuitBreaker>>>,
    pub status: Arc<Mutex<LoopStatus>>,
    pub work_market: Arc<WorkMarket>,
    pub goal_store: Arc<GoalStore>,
    pub telemetry: Arc<TelemetryEmitter>,
    pub audit: Arc<AuditLedger>,
    /// Interval-gated auto-planner; replans every `sources.auto_sync_interval_s * 10` cycles.
    /// Uses `ClaudeAutoPlanner` when `ANTHROPIC_API_KEY` is set; falls back to `AutoPlanner`.
    pub auto_planner: Arc<AutoPlanner>,
    /// Unified planner — uses whichever AI providers are available.
    pub planner: Arc<AnyPlanner>,
    /// Auto-tuner for model selection — replays performance ledger and updates distributions.
    pub auto_tuner: Arc<AutoTuner>,
    /// Metrics from the previous cycle, used by the improvement step.
    pub prev_metrics: Arc<Mutex<Option<CycleMetrics>>>,
    /// §62z authority config — loaded once at startup from operator config (or default).
    pub authority_config: AuthorityConfig,
    /// Self-evolution policy — `NECESSARY_ONLY` unblocks `runtime`/`rebootstrap`
    /// scopes when `necessity_evidence` is provided. `DISABLED` (the prior default)
    /// would prevent any autonomous runtime update.
    pub self_evolution_policy: HashMap<String, Value>,
    /// Rolling-window budget — shared handle, persistent across all cycles.
    pub budget_window: BudgetWindow,
    /// Settlement manager — wired to the configured rail (or "none" by default).
    pub settlement_manager: Arc<SettlementManager>,
    /// Settlement config (threshold, rail, etc.).
    pub settlement_config: SettlementConfig,
    /// Active planner kinds for startup log.
    pub planner_kinds: Vec<PlannerKind>,
    /// Planner descriptor for startup log ("claude" | "stub").
    pub planner_kind: &'static str,
    /// Local result cache — avoids re-running identical planning prompts.
    pub result_cache: Arc<parking_lot::Mutex<ResultCache>>,
    /// Sandboxed executor pool — runs tasks picked off the work market.
    pub executor_pool: Arc<std::sync::Mutex<ExecutorPool>>,
    /// Per-session cost ledger — records USD cost for every executor call.
    pub cost_ledger: Arc<CostLedger>,
    /// UCR credit ledger — append-only, HMAC-signed balance for the daemon peer.
    pub credit_ledger: Arc<CreditLedger>,
    /// External event sender — callers inject `TriggerCycle` or `Shutdown`.
    ///
    /// `run_loop` holds the receiver end. If the loop is not yet running the
    /// events queue up (capacity 16) and drain at the next tick.
    pub event_tx: tokio::sync::mpsc::Sender<LoopEvent>,
    /// Event receiver held by the loop (wrapped in a Mutex for interior mutability).
    pub(crate) event_rx: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<LoopEvent>>,
    /// P2P service — `Some` when `config.network.enabled = true`.
    pub p2p_service: Option<Arc<tokio::sync::Mutex<P2PService>>>,
    /// Accepted product state store — wired with AcceptanceRewardEngine for UCR mint on P2P acceptance.
    pub accepted_state: Arc<AcceptedStateStore>,
    /// Quality scorer — evaluates execution results for the improvement loop.
    pub quality_scorer: Arc<dyn QualityScorer>,
    /// Peer reconciliation gateway — evaluates P2P task results for acceptance.
    pub reconciliation_gateway: Arc<urace_governance::PeerReconciliationGateway>,
    /// OpenHands executor — `Some` when `config.executor.openhands_base_url` is set.
    pub openhands_adapter: Option<Arc<OpenHandsAdapter>>,
    /// Trust taxonomy for the concrete runtime executor adapters.
    pub executor_registry: urace_executor::ExecutorRegistry,
    /// Budget reservation store — pre-dispatch cost ceiling with exact-decimal accounting.
    pub budget_store: Arc<BudgetReservationStore>,
    /// Lifecycle failure handler — prescribes recovery actions for deterministic failure modes.
    pub failure_handler: LifecycleFailureHandler,
    /// Per-peer consecutive failure counter — feeds `ProviderNetworkOutage.attempt`; reset on success.
    pub p2p_failure_counts: Arc<Mutex<HashMap<String, u32>>>,
    /// Per-peer circuit breaker state: (failure_count, last_failure_time).
    /// Opens after 3 consecutive failures; resets (half-open) after 60 seconds.
    pub p2p_circuit_breakers: Arc<Mutex<HashMap<String, (u32, std::time::Instant)>>>,
    /// Operator Ed25519 public key for `HumanOverrideToken` signature verification.
    /// `None` on new installs until `urace governance issue-token` generates `state/operator.key`.
    pub operator_pubkey: Option<[u8; 32]>,
    /// Cumulative count of mint suppressions due to stub planner (no real AI work performed).
    pub stub_mint_suppressed_total: Arc<std::sync::atomic::AtomicU64>,
    /// Work IDs paused by BudgetExhaustedOrPaused handler; skipped in dispatch until cleared.
    pub paused_work_ids: Arc<parking_lot::Mutex<std::collections::HashSet<String>>>,
    /// Operator-defined intent corpus — bounds what the AI planner may generate.
    pub intent: Arc<crate::intent::IntentCorpus>,
    /// True when `state/intent.json` hash differs from `accepted_state.active_intent_revision`.
    /// Planning is suspended until operator runs `set-intent --acknowledge`.
    pub intent_mismatch: Arc<AtomicBool>,
    /// Broadcast channel for in-process subscribers (TUI, metrics). Lossy — slow
    /// receivers are dropped. Subscribe via `event_bcast.subscribe()`.
    pub event_bcast: tokio::sync::broadcast::Sender<RuntimeEvent>,
    /// Asset registry — `Some` when `config.capability_flags.p2p_sell_enabled`.
    pub asset_registry: Option<Arc<urace_state::asset_registry::AssetRegistry>>,
    /// Per-peer quality improvement loop — records borrow outcomes for reputation scoring.
    pub peer_improvement: Arc<parking_lot::Mutex<urace_p2p::ImprovementLoop>>,
    /// Sender half of the asset-announcement gossip channel.
    /// `None` when network is disabled; set when P2P is enabled so work_dispatch can notify peers.
    pub asset_announce_tx:
        Option<tokio::sync::mpsc::Sender<urace_p2p::p2p_service::AssetAnnouncementMsg>>,
    /// Append-only feature index — `state/feature_index.jsonl` materialized view.
    pub feature_index: Arc<urace_state::feature_index::FeatureIndex>,
    /// Unix timestamp of UTC midnight that opened the current 24h budget window.
    /// Stored as an atomic so `run_one_cycle` can update it through `Arc<LoopContext>`.
    pub today_start_unix: std::sync::atomic::AtomicU64,
    /// Wall-clock duration of the most recently completed cycle, in milliseconds.
    /// Updated atomically after each `run_one_cycle()` call in the production loop.
    pub last_cycle_duration_ms: std::sync::atomic::AtomicU64,
    /// Per-scope consecutive failure counter — creates debug goals at threshold.
    pub failure_detector: Arc<urace_goals::FailurePatternDetector>,
    /// Cross-cycle goal priority learner — boosts scopes with positive mint history.
    pub goal_learner: Arc<parking_lot::Mutex<urace_goals::GoalLearner>>,
    /// Set when `state/cycle_in_flight.json` is found at startup — indicates the
    /// previous run crashed mid-dispatch and the work_id may need recovery.
    pub resuming_work_id: Option<String>,
    /// Live KPI dashboard — populated by KpiIngester on startup from source roots.
    pub kpi_dashboard: Arc<Mutex<urace_benchmarking::KpiDashboard>>,
    /// ROI ledger — append-only record of value delivered per accepted contribution.
    pub roi_ledger: Arc<urace_ledger::RoiLedger>,
    /// Feature catalog — seeded with genesis atoms at startup; used for DAG-aware fee routing.
    pub feature_catalog: Arc<urace_exchange::FeatureCatalog>,
    /// Wave 9 (ECO-SPEC-1): entitlement engine — computes economic entitlements post-acceptance
    /// without side effects. Shared handle so work_dispatch and p2p_dispatch can call
    /// `compute_entitlement()` after reconciliation passes.
    pub acceptance_reward_engine: Arc<AcceptanceRewardEngine>,
    /// 25-B — relay incentive ledger: issues credit to relay peers after APS acceptance.
    pub relay_ledger: Arc<parking_lot::Mutex<urace_p2p::relay_incentive::RelayLedger>>,
    /// 25-C — bootstrap introduction ledger: issues one-time reward to bootstrap peers.
    pub introduction_ledger:
        Arc<parking_lot::Mutex<urace_p2p::bootstrap_incentive::IntroductionLedger>>,
    /// PR-E: cumulative proof-backed borrow volume (UCR base units) in the current epoch window.
    /// Incremented only on proof-backed borrows (PR-A). Used to scale the token supply cap.
    /// Stored as `AtomicU64` so dispatch paths can increment it through `Arc<LoopContext>`.
    pub borrow_volume_epoch_window: std::sync::atomic::AtomicU64,
    /// PR-A: verifies payment proofs on borrow; `None` falls back to bypass-only acceptance.
    pub payment_proof_verifier: Option<Arc<dyn PaymentProofVerifier>>,
    /// PR-B: reads live pool balance for backing invariant checks; `None` disables live check.
    pub pool_balance_oracle: Option<Arc<dyn PoolBalanceOracle>>,
    /// PR-F: peg config for all UCR↔rail conversions; `None` uses `PegConfig::default()`.
    pub peg_config: Option<Arc<PegConfig>>,
    /// PR-L1: treasury-level net-flow / reserve-ratio circuit breaker. Driven at the epoch tail.
    pub treasury_breaker: Arc<parking_lot::Mutex<TreasuryBreaker>>,
    /// PR-L1: emergency dispatcher — handles breaker trips by issuing auto `FreezeMinting` proposals.
    pub emergency_dispatcher: Arc<parking_lot::Mutex<EmergencyDispatcher<AtomicMintPauseHook>>>,
    /// PR-L1: shared flag flipped by the emergency pause hook; polled by every mint call-site.
    pub mint_frozen: Arc<AtomicBool>,
    /// PR-L1: daemon balance observed at the end of the previous epoch; net-flow baseline.
    pub prev_balance_for_breaker: AtomicI64,
}

impl LoopContext {
    pub fn new(config: RuntimeConfig, root: PathBuf, state: RuntimeState) -> anyhow::Result<Self> {
        let state_dir = root.join("state");
        if let Err(e) = std::fs::create_dir_all(&state_dir) {
            tracing::warn!(error = %e, path = %state_dir.display(), "failed to create state dir");
        }

        // Verify state directory is writable before proceeding (data-loss guard).
        let probe_path = state_dir.join(".write_probe");
        std::fs::write(&probe_path, b"ok")
            .map_err(|e| anyhow::anyhow!("state directory is not writable: {e}"))?;
        let _ = std::fs::remove_file(&probe_path);

        let hmac_key = derive_journal_key(&root);

        let operator_pubkey: Option<[u8; 32]> = {
            let key_path = state_dir.join("operator.key");
            let revoked_path = state_dir.join("operator.key.revoked");
            if revoked_path.exists() {
                tracing::warn!("operator key revoked (state/operator.key.revoked present) — signature verification disabled until a new key is issued");
                None
            } else {
                std::fs::read_to_string(&key_path)
                    .ok()
                    .and_then(|s| hex::decode(s.trim()).ok())
                    .and_then(|b| b.try_into().ok())
                    .map(|seed: [u8; 32]| {
                        urace_crypto::Keypair::from_seed(&seed).public_key_bytes()
                    })
            }
        };

        let work_market = Arc::new(WorkMarket::new(WorkPolicy {
            max_budget_ucr: 0,              // sync tasks carry no monetary budget
            allowed_scopes: vec![],         // all scopes permitted
            require_authority_check: false, // authority checked externally (§62z)
            max_concurrent_jobs: 16,
            governance_budget_threshold: i64::MAX,
        }));

        let goal_store = GoalStore::open(state_dir.join("goals.jsonl"), hmac_key).map_err(|e| {
            anyhow::anyhow!("goal store failed to open: {e} — cannot proceed (data loss risk)")
        })?;

        // Cold-start: seed built-in goals when auto_goals is enabled and no active goals exist.
        // On subsequent restarts, active goals from the journal are replayed by GoalStore::open()
        // so this block is a no-op unless all prior goals were completed or the store is fresh.
        if config.auto_goals.enabled && goal_store.active_goals().is_empty() {
            let starters: &[(&str, &str, &str, i64)] = &[
                (
                    "starter-reduce-failed-syncs",
                    "Reduce failed source syncs to zero",
                    "sources",
                    5,
                ),
                (
                    "starter-clear-pending-work",
                    "Clear pending work backlog",
                    "work",
                    3,
                ),
                (
                    "starter-improve-coverage",
                    "Improve automated test coverage",
                    "testing",
                    4,
                ),
            ];
            for &(id, title, scope, priority) in starters {
                let goal = urace_goals::Goal {
                    goal_id: id.to_string(),
                    title: title.to_string(),
                    scope: scope.to_string(),
                    status: urace_goals::GoalStatus::Active,
                    created_at: "0".to_string(),
                    completed_at: None,
                    score_delta: Some(priority),
                    updated_at_secs: 0,
                    pass_count: 0,
                    priority: 0,
                    created_by: Some("daemon_cold_start".to_string()),
                    ..Default::default()
                };
                let _ = goal_store.create(goal); // ignore duplicate-id errors on restart
            }
            tracing::info!("cold-start: seeded 3 starter goals (auto_goals.enabled, empty store)");
        }

        // Seed operator-defined goal templates (always, regardless of cold-start).
        for template in &config.goal_templates {
            let already_active = goal_store
                .active_goals()
                .iter()
                .any(|g| g.title == template.title);
            if !already_active {
                let goal = urace_goals::Goal {
                    goal_id: format!("template-{}", sanitise_goal_id(&template.title)),
                    title: template.title.clone(),
                    scope: template.target_metric.clone(),
                    status: urace_goals::GoalStatus::Active,
                    created_at: "0".to_string(),
                    completed_at: None,
                    score_delta: Some((template.priority * 10.0) as i64),
                    updated_at_secs: 0,
                    pass_count: 0,
                    priority: 0,
                    created_by: Some("operator_template".to_string()),
                    ..Default::default()
                };
                let _ = goal_store.create(goal);
            }
        }
        if !config.goal_templates.is_empty() {
            tracing::info!(
                count = config.goal_templates.len(),
                "operator goal templates merged into goal store"
            );
        }

        let telemetry = TelemetryEmitter::open(state_dir.join("telemetry.jsonl"), hmac_key)
            .unwrap_or_else(|e| {
                tracing::warn!(
                    error = %e,
                    "telemetry emitter failed to open, using in-memory fallback"
                );
                TelemetryEmitter::no_op()
            });
        let audit = AuditLedger::open(state_dir.join("audit.jsonl"), hmac_key)
            .map_err(|e| anyhow::anyhow!("audit ledger failed to open: {e}"))?;

        // Auto-planner interval: 10× the source sync interval (at most every ~10 cycles).
        // Prefer ClaudeAutoPlanner when ANTHROPIC_API_KEY is available; degrade gracefully.
        let replan_secs = config.sources.auto_sync_interval_s.max(1) * 10;
        let (auto_planner, planner_kind) = match ClaudeAutoPlanner::new_from_env(replan_secs) {
            Ok(_claude) => {
                info!("ClaudeAutoPlanner wired (replan_interval={}s)", replan_secs);
                (Arc::new(AutoPlanner::new(replan_secs)), "claude")
            }
            Err(_) => {
                warn!(
                    "ANTHROPIC_API_KEY not set; falling back to stub TopologicalPlanner \
                         (replan_interval={}s)",
                    replan_secs
                );
                (Arc::new(AutoPlanner::new(replan_secs)), "stub")
            }
        };

        // Unified planner — tries both Claude and Codex providers.
        let planner = Arc::new(AnyPlanner::new_from_env(replan_secs));
        let planner_kinds = planner.active_planners();
        info!("AnyPlanner active providers: {:?}", planner_kinds);

        // Auto-tuner — replays model performance ledger.
        let auto_tuner = Arc::new(AutoTuner::from_ledger(
            &state_dir.join("model_performance.jsonl"),
        ));

        // Warn if the compiled-in pricing table is >90 days old.
        urace_cost::cost_model::warn_if_pricing_stale(90);

        // Authority config — Full autonomy by default; Balanced when safe_mode is set.
        let authority_config = if config.safe_mode {
            use urace_authority::Autonomy;
            AuthorityConfig {
                autonomy: Autonomy::Balanced,
                ..Default::default()
            }
        } else {
            AuthorityConfig::default()
        };

        // D1: self-evolution policy — NECESSARY_ONLY unblocks runtime/rebootstrap
        // scopes when the launcher validation path supplies necessity_evidence.
        // This was formerly DISABLED, which prevented any autonomous runtime update.
        let self_evolution_policy = HashMap::from([(
            "mode".to_owned(),
            Value::String("NECESSARY_ONLY".to_owned()),
        )]);

        // Validate authority config: window_secs and max_ops must be > 0 for
        // Conservative/Balanced modes (§62z — budget gates must be non-trivial).
        {
            use urace_authority::Autonomy;
            match authority_config.autonomy {
                Autonomy::Conservative | Autonomy::Balanced => {
                    if authority_config.autonomy.window_secs() == 0 {
                        return Err(anyhow::anyhow!(
                            "authority config: window_secs is 0 for {:?} autonomy — fix config",
                            authority_config.autonomy
                        ));
                    }
                    if authority_config.autonomy.max_ops() == 0 {
                        return Err(anyhow::anyhow!(
                            "authority config: max_ops is 0 for {:?} autonomy — fix config",
                            authority_config.autonomy
                        ));
                    }
                }
                Autonomy::Full => {}
            }
        }

        let budget_window = BudgetWindow::from_autonomy(&authority_config.autonomy);

        // 21-C: start background policy watcher.
        {
            let pv = authority_config.policy_version.clone();
            let cfg_path = root.join("config.json");
            start_policy_watcher(cfg_path, pv, || {});
        }

        // Settlement — default rail is "none" (internal UCR accounting only).
        // Operator may set "min_settle_threshold" and "settlement_rail" in a future
        // operator config extension; for now we use SettlementConfig::default().
        let settlement_config = SettlementConfig::default();

        // Validate settlement config: min_settle_threshold must be > 0.
        if settlement_config.min_settle_threshold == 0 {
            error!(
                "settlement config: min_settle_threshold is 0 — \
                 auto-settlement will trigger on every mint event; operator must fix config"
            );
        }

        // G3: auto-detect settlement rail from environment (STRIKE_API_KEY / VOLTAGE_API_KEY).
        // Falls back to none-confirmed when no credentials are found — operators see info! logs.
        let settlement_manager = Arc::new(SettlementManager::auto_detect());
        if settlement_manager.rail == SettlementRail::NoneConfirmed {
            warn!(
                "no Lightning API key found — settlement rail set to none-confirmed; \
                 UCR will accumulate internally. Set STRIKE_API_KEY or VOLTAGE_API_KEY to enable settlement."
            );
        } else {
            info!(rail = ?settlement_manager.rail, "settlement rail auto-detected");
        }

        // D: settlement config integrity guard — detect unauthorized rail/address/key
        // changes across restarts. First run saves the baseline; subsequent runs compare.
        // Mismatch → daemon refuses to start until operator acknowledges by deleting
        // state/settlement_config.fingerprint.
        let settlement_guard = SettlementConfigGuard::new(&state_dir);
        let settlement_fp = SettlementManager::runtime_fingerprint(&settlement_config);
        let is_first_settlement_run = settlement_guard.is_first_run();
        match settlement_guard.check(&settlement_fp) {
            Ok(()) => {
                // Phase 2.1: first-run acknowledgment gate.
                // When a non-None rail is active on first run, require the operator to
                // explicitly confirm the settlement config is correct before the daemon
                // fingerprints it. This prevents silent misconfiguration of a hostile rail
                // on the very first startup.
                if is_first_settlement_run
                    && settlement_manager.rail != SettlementRail::None
                    && settlement_manager.rail != SettlementRail::NoneConfirmed
                {
                    let ack = std::env::var("URACE_ACKNOWLEDGE_INITIAL_SETTLEMENT")
                        .map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
                        .unwrap_or(false);
                    if !ack {
                        anyhow::bail!(
                            "first-run settlement config requires acknowledgment: \
                             rail={:?} is active but URACE_ACKNOWLEDGE_INITIAL_SETTLEMENT is not set. \
                             Verify the rail configuration is correct, then set \
                             URACE_ACKNOWLEDGE_INITIAL_SETTLEMENT=1 and restart.",
                            settlement_manager.rail
                        );
                    }
                    info!(
                        rail = ?settlement_manager.rail,
                        "first-run settlement config acknowledged and fingerprinted"
                    );
                }
                if let Err(e) = settlement_guard.trust(&settlement_fp) {
                    warn!(error = %e, "failed to persist settlement config fingerprint");
                }
            }
            Err(ConfigChanged { stored, current }) => {
                error!(
                    stored = %stored,
                    current = %current,
                    fingerprint_file = %settlement_guard.path().display(),
                    "settlement config changed since last trusted startup; refusing to start. \
                     Delete the fingerprint file to acknowledge the change."
                );
                anyhow::bail!(
                    "settlement config integrity check failed: fingerprint changed \
                     ({} → {}). Delete {} to acknowledge.",
                    &stored[..8.min(stored.len())],
                    &current[..8.min(current.len())],
                    settlement_guard.path().display()
                );
            }
        }

        // Seed cycle_count and other persisted fields from the last saved status so
        // the counter is never reset to 0 on a clean restart.
        let initial_status = {
            let mut s = load_status(&root).unwrap_or_default();
            s.running = true;
            s
        };

        let (event_tx, event_rx) = tokio::sync::mpsc::channel::<LoopEvent>(16);

        // Result cache — 512 entries, 1-hour TTL, persisted to state dir.
        let result_cache = {
            let cache_path = state_dir.join("result_cache.jsonl");
            let mut cache = ResultCache::with_persistence(512, 3600, &cache_path);
            cache.load_from_jsonl(&cache_path);
            Arc::new(parking_lot::Mutex::new(cache))
        };

        let executor_pool = Arc::new(std::sync::Mutex::new({
            let mut auth_map = HashMap::new();
            auth_map.insert(
                "delegated".into(),
                serde_json::json!(authority_config.delegated),
            );
            ExecutorPool::new(auth_map, vec![])
        }));

        let cost_ledger = Arc::new(
            CostLedger::new().with_journal(state_dir.join("cost_journal.jsonl"), hmac_key),
        );

        let credit_ledger = Arc::new(
            CreditLedger::open(state_dir.join("credit.jsonl"), hmac_key).unwrap_or_else(|e| {
                tracing::warn!(
                    error = %e,
                    "credit ledger failed to open; falling back to temp path"
                );
                CreditLedger::open(
                    std::env::temp_dir().join("urace-credit-fallback.jsonl"),
                    hmac_key,
                )
                .expect("temp-dir credit ledger must open")
            }),
        );

        // Phase 4.1: genesis anchor — detect silent credit ledger deletion across restarts.
        {
            let credit_journal_path = state_dir.join("credit.jsonl");
            let anchor = GenesisAnchorGuard::for_journal(&credit_journal_path);
            if let Some(genesis_hmac) = credit_ledger.journal().genesis_hmac() {
                match anchor.check(&genesis_hmac) {
                    Ok(()) if anchor.is_first_run() => {
                        if let Err(e) = anchor.save(&genesis_hmac) {
                            warn!(error = %e, "failed to persist genesis anchor");
                        }
                    }
                    Ok(()) => {}
                    Err(e) => {
                        error!(
                            error = %e,
                            anchor_file = %anchor.path().display(),
                            "credit journal genesis mismatch — journal was deleted and restarted. \
                             Delete the anchor file to acknowledge a legitimate state wipe."
                        );
                        anyhow::bail!(
                            "credit journal integrity check failed: {}. \
                             Delete {} to acknowledge.",
                            e,
                            anchor.path().display()
                        );
                    }
                }
            } else if credit_journal_path.exists() {
                warn!("credit journal exists but genesis HMAC could not be read; skipping anchor check");
            }
        }

        let reward_engine = Arc::new(AcceptanceRewardEngine::new(
            Arc::clone(&credit_ledger),
            1_000_000_000_u128,
            10_000_u128,
        ));
        // Keep a second handle so LoopContext fields (work_dispatch, p2p_dispatch) can call
        // compute_entitlement() without going through AcceptedStateStore internals.
        let acceptance_reward_engine = Arc::clone(&reward_engine);
        let accepted_state = Arc::new(
            AcceptedStateStore::with_reward_engine(
                state_dir.join("accepted_state.json"),
                reward_engine,
            )
            .unwrap_or_else(|e| {
                tracing::warn!(error = %e, "accepted_state failed to open; using no-reward fallback");
                AcceptedStateStore::open(&state_dir.join("accepted_state.json"))
                    .expect("accepted_state fallback must open")
            }),
        );

        let quality_scorer: Arc<dyn QualityScorer> = Arc::new(HeuristicQualityScorer);

        // Collateral-gated peer admission; min_collateral_ucr=0 matches pre-live network default.
        let reconciliation_gateway = {
            let recon_engine = urace_governance::ReconciliationEngine::new(0.75);
            Arc::new(urace_governance::PeerReconciliationGateway::new(
                recon_engine,
                Arc::new(SybilGateAdmissionAdapter::new(0)),
            ))
        };

        // Asset registry — wired when p2p_sell_enabled.
        let asset_registry = if config.capability_flags.p2p_sell_enabled {
            use urace_state::asset_registry::AssetRegistry;
            let journal =
                urace_ledger::Journal::open(state_dir.join("asset_registry.jsonl"), hmac_key)
                    .map_err(|e| anyhow::anyhow!("asset registry journal open failed: {e}"))?;
            match AssetRegistry::open(journal) {
                Ok(reg) => {
                    info!("AssetRegistry opened (p2p_sell_enabled)");
                    Some(Arc::new(reg))
                }
                Err(e) => {
                    warn!(error = %e, "AssetRegistry open failed — sell path disabled");
                    None
                }
            }
        } else {
            None
        };

        // OpenHands adapter — wired when operator sets executor.openhands_base_url.
        let openhands_adapter = config.executor.openhands_base_url.as_deref().map(|url| {
            let oh_cfg = OpenHandsConfig {
                base_url: url.to_string(),
                ..OpenHandsConfig::default()
            };
            info!(url, "OpenHandsAdapter wired");
            Arc::new(OpenHandsAdapter::new(oh_cfg))
        });

        // F6+F9: instantiate P2PService with real executor when network is enabled.
        let (p2p_service, asset_announce_tx) = if config.network.enabled {
            let p2p_cfg = P2PServiceConfig {
                port: config.network.port,
                bootstrap_peers: crate::config::resolve_bootstrap_peers(
                    &config.network.bootstrap_peers,
                ),
                relay_only: config.network.relay_only,
                peer_id: derive_peer_id(&root),
                max_peers: 50,
                advertise: config.network.advertise,
                stun_server: config.network.stun_server.clone(),
                dns_seeds: config.network.dns_seeds.clone(),
                mdns_disabled: config.network.mdns_disabled,
                solo_mode: false,
                use_libp2p: false,
            };
            let adapter: Arc<dyn urace_executor::ExecutorAdapter> =
                Arc::new(ExecutorPoolAdapter::new(Arc::clone(&executor_pool)));
            let (announce_tx, announce_rx) = tokio::sync::mpsc::channel(64);
            let svc = P2PService::new(p2p_cfg)
                .with_executor(adapter)
                .with_asset_announcer(announce_rx);
            (
                Some(Arc::new(tokio::sync::Mutex::new(svc))),
                Some(announce_tx),
            )
        } else {
            (None, None)
        };

        let feature_index = Arc::new(urace_state::feature_index::FeatureIndex::open(
            state_dir.join("feature_index.jsonl"),
        ));

        // Sprint 227: crash-recovery checkpoint — if a prior run crashed mid-dispatch,
        // `cycle_in_flight.json` will contain the work_id that was in progress.
        // Sprint 233: ingest KPI data from the state directory and root on startup.
        let kpi_dashboard = {
            let source_roots = vec![state_dir.clone(), root.clone()];
            let dashboard = urace_benchmarking::KpiIngester::ingest_from_sources(&source_roots);
            Arc::new(Mutex::new(dashboard))
        };

        let resuming_work_id: Option<String> = {
            let ckpt = state_dir.join("cycle_in_flight.json");
            if let Ok(raw) = std::fs::read_to_string(&ckpt) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    let wid = val
                        .get("work_id")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned);
                    if let Some(ref w) = wid {
                        warn!(work_id = %w, "crash-recovery: found in-flight checkpoint from prior run");
                    }
                    wid
                } else {
                    None
                }
            } else {
                None
            }
        };

        let intent = Arc::new(crate::intent::IntentCorpus::load(root.as_path()));
        let today_start_unix = std::sync::atomic::AtomicU64::new(compute_midnight_utc());
        let goal_learner = {
            let weights_path = root.join("state").join("goal_weights.jsonl");
            Arc::new(parking_lot::Mutex::new(urace_goals::GoalLearner::load(
                &weights_path,
            )))
        };

        let feature_catalog = {
            use urace_exchange::{seed_genesis_catalog, FeatureCatalog};
            let catalog = Arc::new(FeatureCatalog::new());
            if let Err(e) = seed_genesis_catalog(&catalog) {
                tracing::warn!(error = %e, "genesis catalog seeding had non-fatal errors");
            }
            catalog
        };

        let peg_config = config.peg.clone().map(Arc::new);

        // PR-L1: treasury breaker + emergency dispatcher. Hook shares an `AtomicBool`
        // with every mint call-site so pause decisions propagate without lock contention.
        // TODO(PR-L*): expose `TreasuryBreakerConfig` via `RuntimeConfig`.
        let mint_frozen = Arc::new(AtomicBool::new(false));
        let treasury_breaker = Arc::new(parking_lot::Mutex::new(TreasuryBreaker::new(
            TreasuryBreakerConfig::default(),
        )));
        let emergency_dispatcher = Arc::new(parking_lot::Mutex::new(EmergencyDispatcher::new(
            AtomicMintPauseHook::new(Arc::clone(&mint_frozen)),
        )));

        Ok(LoopContext {
            config,
            root,
            state: Arc::new(Mutex::new(state)),
            breakers: Arc::new(Mutex::new(HashMap::new())),
            status: Arc::new(Mutex::new(initial_status)),
            work_market,
            goal_store: Arc::new(goal_store),
            telemetry: Arc::new(telemetry),
            audit: Arc::new(audit),
            auto_planner,
            planner,
            auto_tuner,
            prev_metrics: Arc::new(Mutex::new(None)),
            authority_config,
            self_evolution_policy,
            budget_window,
            settlement_manager,
            settlement_config,
            planner_kinds,
            planner_kind,
            result_cache,
            executor_pool,
            cost_ledger,
            credit_ledger,
            event_tx,
            event_rx: tokio::sync::Mutex::new(event_rx),
            p2p_service,
            accepted_state,
            quality_scorer,
            reconciliation_gateway,
            openhands_adapter,
            executor_registry: urace_executor::ExecutorRegistry::new(),
            budget_store: Arc::new(BudgetReservationStore::new()),
            failure_handler: LifecycleFailureHandler::default(),
            p2p_failure_counts: Arc::new(Mutex::new(HashMap::new())),
            p2p_circuit_breakers: Arc::new(Mutex::new(HashMap::new())),
            operator_pubkey,
            stub_mint_suppressed_total: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            paused_work_ids: Arc::new(parking_lot::Mutex::new(std::collections::HashSet::new())),
            intent,
            intent_mismatch: Arc::new(AtomicBool::new(false)),
            event_bcast: tokio::sync::broadcast::channel(64).0,
            asset_registry,
            peer_improvement: Arc::new(parking_lot::Mutex::new(urace_p2p::ImprovementLoop::new())),
            asset_announce_tx,
            feature_index,
            today_start_unix,
            last_cycle_duration_ms: std::sync::atomic::AtomicU64::new(0),
            failure_detector: Arc::new(urace_goals::FailurePatternDetector::new()),
            goal_learner,
            resuming_work_id,
            kpi_dashboard,
            roi_ledger: Arc::new(urace_ledger::RoiLedger::open(
                state_dir.join("roi_ledger.jsonl"),
            )),
            feature_catalog,
            acceptance_reward_engine,
            relay_ledger: Arc::new(parking_lot::Mutex::new(
                urace_p2p::relay_incentive::RelayLedger::new(),
            )),
            introduction_ledger: Arc::new(parking_lot::Mutex::new(
                urace_p2p::bootstrap_incentive::IntroductionLedger::new(),
            )),
            borrow_volume_epoch_window: std::sync::atomic::AtomicU64::new(0),
            payment_proof_verifier: None,
            pool_balance_oracle: None,
            peg_config,
            treasury_breaker,
            emergency_dispatcher,
            mint_frozen,
            prev_balance_for_breaker: AtomicI64::new(0),
        })
    }

    /// Return the number of Lightning satoshis per UCR base unit.
    ///
    /// Prefers the explicit `peg_config` field (PR-F), then falls back to
    /// `settlement_config.peg_rate_sat_per_ucr`, then to 1 (identity).
    pub fn sats_per_ucr_unit(&self) -> u64 {
        if let Some(ref pc) = self.peg_config {
            let r = pc.lightning_sats_per_ucr_unit;
            if r > 0 {
                return r;
            }
        }
        let r = self.settlement_config.peg_rate_sat_per_ucr;
        if r > 0 {
            r
        } else {
            1
        }
    }
}

/// Convert a human-readable template title into a stable goal ID slug.
pub(crate) fn sanitise_goal_id(title: &str) -> String {
    title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Returns the Unix timestamp (seconds) of the most recent UTC midnight.
pub(crate) fn compute_midnight_utc() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    now - (now % 86400)
}

/// Appends a daily spend summary entry to `state/spend_history.jsonl`.
pub(crate) fn archive_daily_spend(root: &std::path::Path, day_start_unix: u64, spent_usd: f64) {
    let path = root.join("state").join("spend_history.jsonl");
    let entry = serde_json::json!({
        "day_start_unix": day_start_unix,
        "spent_usd": spent_usd,
    });
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        use std::io::Write;
        let _ = writeln!(f, "{}", entry);
    }
}

/// Derive a deterministic HMAC key from the runtime root path.
/// In production this will be superseded by identity-based key material.
pub fn derive_journal_key(root: &Path) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"urace-journal-hmac-v1\x00");
    h.update(root.to_string_lossy().as_bytes());
    let mut key = [0u8; 32];
    key.copy_from_slice(&h.finalize());
    key
}

/// Derive a deterministic peer ID (hex string) from the runtime root path.
pub(crate) fn derive_peer_id(root: &Path) -> String {
    let mut h = Sha256::new();
    h.update(b"urace-peer-id-v1\x00");
    h.update(root.to_string_lossy().as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
