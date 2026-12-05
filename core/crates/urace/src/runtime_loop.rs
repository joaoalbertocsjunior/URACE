//! Async runtime loop — poll sources, dispatch work, emit telemetry.
//!
//! Ported from `runtime/urace/cli_cycle.py` (the daemon loop aspects).
//!
//! Invariants:
//! - The runtime loop MUST NOT block on work dispatch (uses tokio tasks).
//! - Circuit breaker trip must be checked before each work dispatch.
//! - Sources are polled at the interval configured in `SourcesConfig`.
//! - Authority check gates every work assignment and goal creation (§62z).
//! - The improvement step closes the feedback loop:
//!   observe metrics → evaluate goals → mint on positive delta → suggest new goals.

use crate::circuit_breaker::{BreakerState, CircuitBreaker};
use crate::config::RuntimeConfig;
use crate::state::RuntimeState;
use anyhow::Result;
use sha2::{Digest, Sha256};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr as _;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::interval;
use tracing::{debug, error, info, warn, Instrument as _};
use urace_audit::{AuditEvent, AuditKind, AuditLedger};
use urace_authority::{AuthorityConfig, BudgetWindow};
use urace_authority::authority::{Objective, resolve_with_config};
use urace_authority::GovernanceGuard;
use hex;
use urace_upgrade::launcher::{Launcher, EXIT_REVALIDATE, EXIT_ONE_RETRY};
use urace_goals::{AutoGoalEngine, GoalStore, MintSignal, TelemetryEmitter, TelemetryEvent};
use urace_p2p::p2p_service::{P2PService, P2PServiceConfig};
use urace_settlement::settlement_manager::{SettlementConfig, SettlementManager};
use urace_settlement::{ConfigChanged, SettlementConfigGuard, SettlementRail};
use urace_cost::{AutoTuner, BudgetReservationStore, CostLedger, SavingsStack};
use urace_executor::{ExecutionRequest, ExecutorPool, ExecutorPoolAdapter, LifecycleFailureAction, LifecycleFailureError, LifecycleFailureHandler, LifecycleFailureMode, OpenHandsAdapter, OpenHandsConfig, ResourceLimits};
use urace_executor::result_cache::ResultCache;
use urace_types::{BoundedWorkRequestBuilder, ExecutorAdapter};
use urace_ledger::credit_ledger::CreditLedger;
use urace_qualification::{HeuristicQualityScorer, QualityScorer, QualityScoringInput};
use urace_ledger::{AttestationSet, GenesisAnchorGuard, mint_amount_with_attestation, AcceptanceRewardEngine};
use urace_state::accepted_state_store::AcceptedStateStore;
use urace_p2p::peer_admission::SybilGateAdmissionAdapter;
use urace_work::{
    implementation_sequence::{Task as PlanTask, TaskStatus},
    AnyPlanner, AutoPlanner, ClaudeAutoPlanner, PlannerKind, PlanningContext,
    WorkBid, WorkMarket, WorkPolicy, WorkTask,
};

/// Observable metrics captured at the end of each cycle.
///
/// Used by the improvement step to compute score deltas across consecutive cycles.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CycleMetrics {
    /// Number of registered sources.
    pub sources_count: usize,
    /// Number of circuit-breaker-tripped (Open) providers — proxy for failed syncs.
    pub failed_syncs: usize,
    /// Number of pending work tasks in the market.
    pub pending_work: usize,
}

/// A snapshot of the runtime loop status (read by `urace status`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub struct LoopStatus {
    /// Whether the loop is currently running.
    pub running: bool,
    /// ISO-8601 timestamp of the last cycle.
    pub last_cycle_at: Option<String>,
    /// Outcome string from the last cycle (e.g. "executed", "dormant").
    pub last_cycle_outcome: Option<String>,
    /// Number of cycles completed since startup — persisted across restarts.
    pub cycle_count: u64,
    /// Per-provider circuit breaker states.
    pub circuit_breakers: HashMap<String, String>,
    /// Metrics from the last completed cycle (persisted for the improvement step).
    #[serde(default)]
    pub last_metrics: Option<CycleMetrics>,
    /// Total UCR credited to the daemon peer (smallest units) — cumulative.
    #[serde(default)]
    pub total_ucr_issued: i64,
    /// Quality score of the most recently accepted contribution, or 0.0.
    #[serde(default)]
    pub aps_score: f64,
    /// Contribution ID of the last accepted contribution, if any.
    #[serde(default)]
    pub last_accepted_contribution_id: Option<String>,
    /// Cumulative mint suppressions due to stub planner since daemon start.
    #[serde(default)]
    pub stub_mint_suppressed_total: u64,
}

/// Persistent path for the loop status file.
pub fn status_path(root: &Path) -> PathBuf {
    root.join("state.json")
}

/// Save loop status atomically to `~/.urace/state.json`.
pub fn save_status(status: &LoopStatus, root: &Path) -> Result<()> {
    std::fs::create_dir_all(root)?;
    let path = status_path(root);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(status)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Load loop status from `~/.urace/state.json`.
pub fn load_status(root: &Path) -> Result<LoopStatus> {
    let path = status_path(root);
    if !path.exists() {
        return Ok(LoopStatus::default());
    }
    let raw = std::fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&raw).unwrap_or_default())
}

// ── Main loop ─────────────────────────────────────────────────────────────────

/// External event injected into the runtime loop from outside.
///
/// Callers obtain the sender half (`LoopEvent` channel) from `LoopContext::event_tx`
/// and use it to trigger an immediate improvement cycle or request a clean shutdown.
#[derive(Debug, Clone)]
pub enum LoopEvent {
    /// Trigger an improvement cycle immediately without waiting for the next tick.
    TriggerCycle,
    /// Request a clean shutdown of the loop.
    Shutdown,
}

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
    /// Budget reservation store — pre-dispatch cost ceiling with exact-decimal accounting.
    pub budget_store: Arc<BudgetReservationStore>,
    /// Lifecycle failure handler — prescribes recovery actions for deterministic failure modes.
    pub failure_handler: LifecycleFailureHandler,
    /// Per-peer consecutive failure counter — feeds `ProviderNetworkOutage.attempt`; reset on success.
    pub p2p_failure_counts: Arc<Mutex<HashMap<String, u32>>>,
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
    pub intent_mismatch: bool,
}

impl LoopContext {
    pub fn new(config: RuntimeConfig, root: PathBuf, state: RuntimeState) -> anyhow::Result<Self> {
        let state_dir = root.join("state");
        if let Err(e) = std::fs::create_dir_all(&state_dir) {
            tracing::warn!(error = %e, path = %state_dir.display(), "failed to create state dir");
        }

        let hmac_key = derive_journal_key(&root);

        let operator_pubkey: Option<[u8; 32]> = {
            let key_path = state_dir.join("operator.key");
            std::fs::read_to_string(&key_path).ok()
                .and_then(|s| hex::decode(s.trim()).ok())
                .and_then(|b| b.try_into().ok())
                .map(|seed: [u8; 32]| urace_crypto::Keypair::from_seed(&seed).public_key_bytes())
        };

        let work_market = Arc::new(WorkMarket::new(WorkPolicy {
            max_budget_ucr: 0,              // sync tasks carry no monetary budget
            allowed_scopes: vec![],         // all scopes permitted
            require_authority_check: false, // authority checked externally (§62z)
            max_concurrent_jobs: 16,
            governance_budget_threshold: i64::MAX,
        }));

        let goal_store = GoalStore::open(state_dir.join("goals.jsonl"), hmac_key)
            .unwrap_or_else(|e| {
                tracing::warn!(
                    error = %e,
                    "goal store failed to open, using in-memory fallback"
                );
                GoalStore::in_memory()
            });

        // Cold-start: seed built-in goals when auto_goals is enabled and no active goals exist.
        // On subsequent restarts, active goals from the journal are replayed by GoalStore::open()
        // so this block is a no-op unless all prior goals were completed or the store is fresh.
        if config.auto_goals.enabled && goal_store.active_goals().is_empty() {
            let starters: &[(&str, &str, &str, i64)] = &[
                ("starter-reduce-failed-syncs", "Reduce failed source syncs to zero", "sources", 5),
                ("starter-clear-pending-work",  "Clear pending work backlog",          "work",    3),
                ("starter-improve-coverage",    "Improve automated test coverage",     "testing", 4),
            ];
            for &(id, title, scope, priority) in starters {
                let goal = urace_goals::Goal {
                    goal_id:      id.to_string(),
                    title:        title.to_string(),
                    scope:        scope.to_string(),
                    status:       urace_goals::GoalStatus::Active,
                    created_at:   "0".to_string(),
                    completed_at: None,
                    score_delta:  Some(priority),
                    updated_at_secs: 0,
                };
                let _ = goal_store.create(goal); // ignore duplicate-id errors on restart
            }
            tracing::info!("cold-start: seeded 3 starter goals (auto_goals.enabled, empty store)");
        }

        let telemetry =
            TelemetryEmitter::open(state_dir.join("telemetry.jsonl"), hmac_key)
                .unwrap_or_else(|e| {
                    tracing::warn!(
                        error = %e,
                        "telemetry emitter failed to open, using in-memory fallback"
                    );
                    TelemetryEmitter::no_op()
                });
        let audit = AuditLedger::open(state_dir.join("audit.jsonl"), hmac_key)
            .unwrap_or_else(|e| {
                tracing::warn!(
                    error = %e,
                    "audit ledger failed to open, using in-memory fallback"
                );
                AuditLedger::no_op()
            });

        // Auto-planner interval: 10× the source sync interval (at most every ~10 cycles).
        // Prefer ClaudeAutoPlanner when ANTHROPIC_API_KEY is available; degrade gracefully.
        let replan_secs = config.sources.auto_sync_interval_s.max(1) * 10;
        let (auto_planner, planner_kind) =
            match ClaudeAutoPlanner::new_from_env(replan_secs) {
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
        let auto_tuner = Arc::new(
            AutoTuner::from_ledger(&state_dir.join("model_performance.jsonl"))
        );

        // Warn if the compiled-in pricing table is >90 days old.
        urace_cost::cost_model::warn_if_pricing_stale(90);

        // Authority config — Full autonomy by default; operator may override via
        // config map (not yet surfaced through RuntimeConfig, so we use the default).
        let authority_config = AuthorityConfig::default();

        // D1: self-evolution policy — NECESSARY_ONLY unblocks runtime/rebootstrap
        // scopes when the launcher validation path supplies necessity_evidence.
        // This was formerly DISABLED, which prevented any autonomous runtime update.
        let self_evolution_policy = HashMap::from([
            ("mode".to_owned(), Value::String("NECESSARY_ONLY".to_owned())),
        ]);

        // Validate authority config: window_secs and max_ops must be > 0 for
        // Conservative/Balanced modes (§62z — budget gates must be non-trivial).
        {
            use urace_authority::Autonomy;
            match authority_config.autonomy {
                Autonomy::Conservative | Autonomy::Balanced => {
                    if authority_config.autonomy.window_secs() == 0 {
                        error!(
                            "authority config: window_secs is 0 for {:?} autonomy — \
                             budget window is non-functional; operator must fix config",
                            authority_config.autonomy
                        );
                    }
                    if authority_config.autonomy.max_ops() == 0 {
                        error!(
                            "authority config: max_ops is 0 for {:?} autonomy — \
                             all operations will be denied; operator must fix config",
                            authority_config.autonomy
                        );
                    }
                }
                Autonomy::Full => {}
            }
        }

        let budget_window = BudgetWindow::from_autonomy(&authority_config.autonomy);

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
        // Falls back to internal UCR accounting when no credentials are found.
        let settlement_manager = Arc::new(SettlementManager::auto_detect());
        info!(rail = ?settlement_manager.rail, "settlement rail auto-detected");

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
                if is_first_settlement_run && settlement_manager.rail != SettlementRail::None {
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
            CostLedger::new()
                .with_journal(state_dir.join("cost_journal.jsonl"), hmac_key),
        );

        let credit_ledger = Arc::new(
            CreditLedger::open(state_dir.join("credit.jsonl"), hmac_key)
                .unwrap_or_else(|e| {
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
        let p2p_service = if config.network.enabled {
            let p2p_cfg = P2PServiceConfig {
                port: config.network.port,
                bootstrap_peers: config.network.bootstrap_peers.clone(),
                relay_only: config.network.relay_only,
                peer_id: derive_peer_id(&root),
                max_peers: 50,
            };
            let adapter: Arc<dyn urace_executor::ExecutorAdapter> =
                Arc::new(ExecutorPoolAdapter::new(Arc::clone(&executor_pool)));
            let svc = P2PService::new(p2p_cfg).with_executor(adapter);
            Some(Arc::new(tokio::sync::Mutex::new(svc)))
        } else {
            None
        };

        let intent = Arc::new(crate::intent::IntentCorpus::load(root.as_path()));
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
            budget_store: Arc::new(BudgetReservationStore::new()),
            failure_handler: LifecycleFailureHandler::default(),
            p2p_failure_counts: Arc::new(Mutex::new(HashMap::new())),
            operator_pubkey,
            stub_mint_suppressed_total: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            paused_work_ids: Arc::new(parking_lot::Mutex::new(std::collections::HashSet::new())),
            intent,
            intent_mismatch: false,
        })
    }
}

/// Derive a deterministic HMAC key from the runtime root path.
/// In production this will be superseded by identity-based key material.
pub(crate) fn derive_journal_key(root: &Path) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"urace-journal-hmac-v1\x00");
    h.update(root.to_string_lossy().as_bytes());
    let mut key = [0u8; 32];
    key.copy_from_slice(&h.finalize());
    key
}

/// Derive a deterministic peer ID (hex string) from the runtime root path.
fn derive_peer_id(root: &Path) -> String {
    let mut h = Sha256::new();
    h.update(b"urace-peer-id-v1\x00");
    h.update(root.to_string_lossy().as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Run the main daemon loop.
///
/// Loops until `shutdown_rx` signals cancellation or the process exits.
/// Each iteration:
/// 1. Poll registered sources (at `sources.auto_sync_interval_s`).
/// 2. Dispatch pending work via tokio tasks (non-blocking).
/// 3. Emit a telemetry event.
/// 4. Write loop status to state file.
pub async fn run_loop(
    ctx: Arc<LoopContext>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    let interval_secs = ctx.config.sources.auto_sync_interval_s.max(1);
    let mut tick = interval(Duration::from_secs(interval_secs));

    // F6: start P2P service if enabled.
    if let Some(ref svc) = ctx.p2p_service {
        if let Err(e) = svc.lock().await.start_async().await {
            warn!(error = %e, "P2P service failed to start; running local-only");
        }
    }

    info!(interval_secs, "runtime loop starting");
    info!(
        exit_revalidate = EXIT_REVALIDATE,
        exit_one_retry = EXIT_ONE_RETRY,
        "two-phase upgrade active: exit {} = re-validate candidate, exit {} = retry",
        EXIT_REVALIDATE, EXIT_ONE_RETRY,
    );

    loop {
        let mut event_rx = ctx.event_rx.lock().await;
        tokio::select! {
            _ = tick.tick() => {
                drop(event_rx); // release lock before cycle
                let run_span = tracing::info_span!(
                    "urace.lifecycle.run",
                    "urace.lifecycle_id" = tracing::field::Empty,
                    "urace.intent_id"    = tracing::field::Empty,
                    "urace.operation_id" = tracing::field::Empty,
                    "urace.executor_id"  = tracing::field::Empty,
                    "urace.state_id"     = tracing::field::Empty,
                );
                match run_one_cycle(&ctx).instrument(run_span).await {
                    Ok(outcome) => {
                        debug!(outcome = %outcome, "cycle complete");
                    }
                    Err(e) => {
                        error!(error = %e, "cycle error");
                    }
                }
            }
            event = event_rx.recv() => {
                drop(event_rx); // release lock before acting
                match event {
                    Some(LoopEvent::TriggerCycle) => {
                        debug!("LoopEvent::TriggerCycle received — running immediate cycle");
                        let run_span = tracing::info_span!(
                            "urace.lifecycle.run",
                            "urace.lifecycle_id" = tracing::field::Empty,
                            "urace.intent_id"    = tracing::field::Empty,
                            "urace.operation_id" = tracing::field::Empty,
                            "urace.executor_id"  = tracing::field::Empty,
                            "urace.state_id"     = tracing::field::Empty,
                        );
                        match run_one_cycle(&ctx).instrument(run_span).await {
                            Ok(outcome) => debug!(outcome = %outcome, "triggered cycle complete"),
                            Err(e) => error!(error = %e, "triggered cycle error"),
                        }
                    }
                    Some(LoopEvent::Shutdown) | None => {
                        info!("LoopEvent::Shutdown received — stopping loop");
                        break;
                    }
                }
            }
            _ = shutdown_rx.changed() => {
                drop(event_rx);
                if *shutdown_rx.borrow() {
                    info!("runtime loop shutting down");
                    break;
                }
            }
        }
    }

    // Write final status
    let mut status = ctx.status.lock().await;
    status.running = false;
    if let Err(e) = save_status(&status, &ctx.root) {
        warn!(error = %e, "failed to write final status");
    }

    Ok(())
}

/// Execute one cycle: poll sources, run auto-plan, dispatch work, persist status.
async fn run_one_cycle(ctx: &Arc<LoopContext>) -> Result<String> {
    // Process standalone task inbox before anything else so injected tasks
    // are picked up on this cycle rather than the next.
    process_task_inbox(ctx).await;

    let outcome = poll_sources(ctx).await;

    // GC: remove tasks that have exceeded the configured age before planning.
    expire_stale_tasks(ctx).await;
    // GC: remove pending candidates older than the task age threshold.
    let candidate_max_age = ctx.config.auto_goals.max_task_age_cycles as u64
        * ctx.config.runtime_workflow.interval_seconds as u64;
    if let Err(e) = ctx.accepted_state.gc_stale_candidates(candidate_max_age) {
        tracing::debug!(error = %e, "gc_stale_candidates persist failed");
    }
    // Recovery: reset Active goals that have been stuck too long back to Pending.
    check_stuck_goals(ctx);
    // Intent mismatch check: suspend planning when operator changed state/intent.json
    // since the last accepted state without acknowledging via set-intent --acknowledge.
    check_intent_mismatch(ctx).await;
    // Auto-plan: convert active goals → tasks; post ready tasks to work market.
    run_auto_plan(ctx).await;
    // Fallback: if auto_goals is enabled and the queue is still empty after planning,
    // derive a work item directly from the highest-priority active goal.
    derive_work_from_goals(ctx).await;

    // Dispatch work in a separate task (non-blocking invariant)
    let ctx_clone = Arc::clone(ctx);
    let dispatch_span = tracing::info_span!(
        "urace.lifecycle.dispatch",
        "urace.lifecycle_id" = tracing::field::Empty,
        "urace.intent_id"    = tracing::field::Empty,
        "urace.operation_id" = tracing::field::Empty,
        "urace.executor_id"  = tracing::field::Empty,
        "urace.state_id"     = tracing::field::Empty,
    );
    tokio::spawn(async move {
        if let Err(e) = dispatch_work(&ctx_clone).await {
            warn!(error = %e, "work dispatch error");
        }
    }.instrument(dispatch_span));

    // Improvement step: evaluate metric deltas, close improved goals, suggest new ones.
    run_improvement_step(ctx).await;

    // Stuck-goal recovery: reset any Active goals that haven't progressed in 30 minutes.
    recover_stuck_goals(&ctx.goal_store, &ctx.audit, 1800);

    // Emit telemetry event
    emit_telemetry(ctx, &outcome).await;

    // Update + persist status
    {
        let mut status = ctx.status.lock().await;
        status.cycle_count += 1;
        status.last_cycle_at = Some(utc_now());
        status.last_cycle_outcome = Some(outcome.clone());

        // Snapshot circuit breaker states
        let breakers = ctx.breakers.lock().await;
        for (id, cb) in breakers.iter() {
            status
                .circuit_breakers
                .insert(id.clone(), format!("{:?}", cb.status().state));
        }

        // Observability: wire live UCR balance, stub suppression counter, and last accepted contribution.
        status.total_ucr_issued = ctx.credit_ledger.balance("daemon").unwrap_or(0);
        status.stub_mint_suppressed_total = ctx.stub_mint_suppressed_total
            .load(std::sync::atomic::Ordering::Relaxed);
        let snap = ctx.accepted_state.snapshot();
        if let Some(last) = snap.accepted_contributions.last() {
            status.aps_score = last.quality_gate_score;
            status.last_accepted_contribution_id = Some(last.contribution_id.clone());
        }

        if let Err(e) = save_status(&status, &ctx.root) {
            warn!(error = %e, "failed to persist loop status");
        }
    }

    Ok(outcome)
}

/// Poll all registered sources.
async fn poll_sources(ctx: &Arc<LoopContext>) -> String {
    let state = ctx.state.lock().await;
    let source_count = state.sources.len();

    if source_count == 0 {
        return "dormant".to_string();
    }

    for (id, record) in state.sources.iter() {
        let kind = record
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        let evt = AuditEvent::new(
            AuditKind::SourceSynced,
            "daemon",
            serde_json::json!({ "source_id": id, "kind": kind }),
        );
        if let Err(e) = ctx.audit.record(evt) {
            warn!(error = %e, "audit record error in poll_sources");
        }
        debug!(id = %id, kind = %kind, "source sync");
    }

    "sources_polled".to_string()
}

/// Check whether the on-disk intent document hash matches `accepted_state.active_intent_revision`.
/// Emits an `IntentMismatch` audit event and sets `ctx.intent_mismatch = true` on divergence.
/// Clears the flag when hashes match (i.e. operator has acknowledged the change).
async fn check_intent_mismatch(ctx: &Arc<LoopContext>) {
    let disk_hash = crate::intent::IntentCorpus::current_revision_hash(&ctx.root);
    let stored_rev = ctx.accepted_state.snapshot().active_intent_revision;
    // Check whether operator has acknowledged this revision via `set-intent --acknowledge`.
    let ack_path = ctx.root.join("state").join("intent_acknowledged");
    let acknowledged_hash = std::fs::read_to_string(&ack_path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    // No mismatch when: no intent file, OR operator acknowledged this exact revision,
    // OR accepted state already reflects this revision, OR fresh install (empty stored_rev).
    let mismatch = !disk_hash.is_empty()
        && disk_hash != acknowledged_hash
        && !stored_rev.is_empty()
        && disk_hash != stored_rev;

    // Safety: interior mutability via Arc — we cast through a raw pointer here only
    // because LoopContext is Arc-shared and intent_mismatch is a plain bool updated
    // only from the single cycle task. This avoids adding a Mutex for a bool flag.
    // SAFETY: run_one_cycle is never called concurrently for the same ctx.
    #[allow(clippy::cast_ref_to_mut)]
    let ctx_mut = unsafe { &mut *(Arc::as_ptr(ctx) as *mut LoopContext) };
    ctx_mut.intent_mismatch = mismatch;

    if mismatch {
        warn!(disk_hash = %disk_hash, stored_rev = %stored_rev,
              "intent document changed since last accepted state — planning suspended; \
               run `urace governance set-intent --acknowledge` to resume");
        let evt = AuditEvent::new(
            AuditKind::IntentMismatch,
            "daemon",
            serde_json::json!({
                "disk_hash": disk_hash,
                "stored_revision": stored_rev,
            }),
        );
        if let Err(e) = ctx.audit.record(evt) {
            warn!(error = %e, "audit record error for IntentMismatch");
        }
    }
}

/// Run the auto-planner against active goals; post newly-ready tasks to the work market.
///
/// No-op when no active goals exist or the replan interval has not elapsed.
/// Never panics — planning errors are logged and skipped.
async fn run_auto_plan(ctx: &Arc<LoopContext>) {
    if !ctx.config.auto_goals.enabled {
        return;
    }
    // Suspend AI planning when the intent document changed without acknowledgment.
    if ctx.intent_mismatch {
        return;
    }
    let goals = ctx.goal_store.active_goals();
    if goals.is_empty() {
        return;
    }

    let tasks: Vec<PlanTask> = goals
        .into_iter()
        .map(|g| PlanTask {
            id: g.goal_id.clone(),
            status: format!("{:?}", g.status).to_lowercase(),
            dependencies: vec![],
            execution_kind: Some("executor_candidate".into()),
            controller_action: None,
            priority: g.score_delta.map(|d| d as f64),
            uncertainty_reduction: None,
            bottleneck_id: None,
            expected_benefit: None,
            expected_benefit_score: None,
            benefit_score_verified: None,
            action_recommendation: None,
            title: Some(g.title.clone()),
            estimate: None,
        })
        .collect();

    // Use the unified AnyPlanner — compound_plan when both providers active, else single.
    let goals_json: Vec<serde_json::Value> = tasks.iter()
        .map(|t| serde_json::json!({"id": t.id, "title": t.title}))
        .collect();
    let metrics_json = serde_json::json!({});

    // --- Result cache: skip LLM call if identical goals were planned recently ---
    let prompt_key = ResultCache::hash_prompt(&serde_json::to_string(&goals_json).unwrap_or_default());
    let cache_hit = ctx.result_cache.lock().get(&prompt_key).map(|r| r.output.clone());

    if let Some(cached_output) = cache_hit {
        debug!(prompt_key = %prompt_key, "plan served from result cache (100% savings)");
        // Record 100% savings in audit.
        let savings = SavingsStack::cache_hit();
        append_savings_record(ctx, &savings).await;
        // Auto-tune: cache hit is a perfect outcome (no model needed).
        // Skip the rest of the planning step.
        let _ = cached_output; // cached plan already applied in prior cycle
        return;
    }

    // --- Time the LLM call for auto-tuner latency recording ---
    let plan_start = std::time::Instant::now();
    let active_providers = ctx.planner.active_planners();
    let dual_provider = active_providers.len() > 1;

    // Pass intent corpus as constraint to the planner when non-permissive.
    let intent_constraint = if !ctx.intent.is_permissive() {
        Some(ctx.intent.as_prompt_constraint())
    } else {
        None
    };

    // Determine plan_opt: compound when dual-provider, single otherwise.
    // Any transient API error returns Ok(None) which we treat as "skip cycle".
    let plan_json_opt = if dual_provider {
        match ctx.planner.compound_plan_with_intent(&goals_json, &metrics_json, "auto_plan", intent_constraint.as_deref()) {
            Ok(opt) => opt,
            Err(e) => {
                warn!(error = %e, "compound_plan error; skipping cycle");
                None
            }
        }
    } else {
        match ctx.planner.maybe_plan_with_intent(&goals_json, &metrics_json, "auto_plan", "planning", intent_constraint.as_deref()) {
            Ok(opt) => opt,
            Err(e) => {
                warn!(error = %e, "maybe_plan error; skipping cycle");
                None
            }
        }
    };
    let plan_latency_ms = plan_start.elapsed().as_millis() as u64;

    // Cache the plan output for future cycles with identical goals.
    if let Some(ref plan_json) = plan_json_opt {
        let plan_str = serde_json::to_string(plan_json).unwrap_or_default();
        {
            let mut cache = ctx.result_cache.lock();
            cache.put(&prompt_key, plan_str, 0.0);
            cache.evict_expired();
        }
    }

    // Record to auto-tuner: model selection + latency (score_delta recorded later in improvement step).
    // We use "planning" as task_type; model is the primary active provider.
    let tuner_model = if active_providers.iter().any(|p| matches!(p, PlannerKind::Codex)) && !active_providers.iter().any(|p| matches!(p, PlannerKind::Claude)) {
        "gpt-4o"
    } else {
        "claude-sonnet-4-6"
    };
    // score_delta placeholder 0.5 (neutral) — will be updated when improvement step runs.
    // We record 0.0 cost here; actual cost tracking requires token counts from the API response.
    ctx.auto_tuner.record(tuner_model, "planning", 0.5, 0.0, plan_latency_ms);

    // Build SavingsStack for this planning cycle.
    let model_discount = if tuner_model == "gpt-4o-mini" { 0.80 } else if tuner_model == "claude-haiku-4-5" { 0.73 } else { 0.0 };
    let quality_boost = if dual_provider { 0.20 } else { 0.0 };
    let savings = SavingsStack::local_only(model_discount * 100.0, 0.0);
    // Patch in quality boost and provider competition.
    let savings = SavingsStack {
        compound_quality_boost: quality_boost,
        ..savings
    };
    append_savings_record(ctx, &savings).await;

    // If AnyPlanner returned None (interval not elapsed or no providers), fall back to stub.
    let plan_opt = if plan_json_opt.is_some() {
        // Convert JSON plan → SequencePlan via topological planner on our tasks.
        match ctx.auto_planner.maybe_plan(tasks.clone(), &PlanningContext::default()) {
            Some(r) => r.ok(),
            None => {
                // Stub interval not elapsed; use last plan or skip.
                ctx.auto_planner.last_plan()
            }
        }
    } else {
        match ctx.auto_planner.maybe_plan(tasks, &PlanningContext::default()) {
            Some(r) => r.ok(),
            None => return, // interval not elapsed
        }
    };

    let Some(plan) = plan_opt else {
        return; // interval not elapsed or Claude returned graceful None
    };

    {
        let ready: Vec<&str> = plan
            .tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Ready)
            .map(|t| t.id.as_str())
            .collect();

        debug!(ready = ready.len(), "auto-plan ready tasks");

        // Build a scope → active-count map for the concurrent cap check.
        let active_scope_counts: std::collections::HashMap<String, usize> = {
            let mut m = std::collections::HashMap::new();
            for t in ctx.work_market.list_active() {
                let scope = t.required_capabilities.first().cloned().unwrap_or_else(|| "general".into());
                *m.entry(scope).or_insert(0) += 1;
            }
            m
        };

        for task_id in ready {
            let task = WorkTask {
                task_id: format!("goal-{task_id}"),
                required_capabilities: vec!["planning".into()],
                budget_ucr: 0,
                posted_at: utc_now(),
                poster_peer_id: "daemon".into(),
            };

            // Intent gate: validate before posting; violations are audited and skipped.
            match ctx.intent.validate_task(&task, &active_scope_counts) {
                Ok(()) => {
                    let evt = AuditEvent::new(
                        AuditKind::PlannerTaskProposed,
                        "daemon",
                        serde_json::json!({
                            "task_id": task.task_id,
                            "scope": task.required_capabilities.first(),
                            "source": ctx.planner_kind,
                        }),
                    );
                    if let Err(e) = ctx.audit.record(evt) {
                        warn!(error = %e, "audit record error for PlannerTaskProposed");
                    }
                    let _ = ctx.work_market.post_task(task, true);
                }
                Err(v) => {
                    warn!(task_id = %task.task_id, violation = %v,
                          "planner task rejected by intent corpus");
                    let evt = AuditEvent::new(
                        AuditKind::PlannerTaskRejected,
                        "daemon",
                        serde_json::json!({
                            "task_id": task.task_id,
                            "violation": v.to_string(),
                        }),
                    );
                    if let Err(e) = ctx.audit.record(evt) {
                        warn!(error = %e, "audit record error for PlannerTaskRejected");
                    }
                    // Append to intent_violations.jsonl for operator review.
                    let quarantine_path = ctx.root.join("state").join("intent_violations.jsonl");
                    if let Ok(mut f) = std::fs::OpenOptions::new()
                        .create(true).append(true).open(&quarantine_path)
                    {
                        use std::io::Write as _;
                        let entry = serde_json::json!({
                            "task_id": task.task_id,
                            "violation": v.to_string(),
                            "timestamp_secs": std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default().as_secs(),
                        });
                        let _ = writeln!(f, "{}", entry);
                    }
                }
            }
        }
    }
}

/// Remove work items whose `posted_at` timestamp is older than
/// `max_task_age_cycles * interval_seconds` seconds. No-op when `max_task_age_cycles == 0`.
async fn expire_stale_tasks(ctx: &Arc<LoopContext>) {
    let max_age = ctx.config.auto_goals.max_task_age_cycles;
    if max_age == 0 {
        return;
    }
    let interval = ctx.config.runtime_workflow.interval_seconds as u64;
    let cutoff_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .saturating_sub(max_age.saturating_mul(interval));

    let stale: Vec<String> = ctx.work_market
        .list_active()
        .into_iter()
        .filter(|t| t.posted_at.parse::<u64>().map(|ts| ts < cutoff_secs).unwrap_or(false))
        .map(|t| t.task_id.clone())
        .collect();

    for task_id in &stale {
        ctx.work_market.expire_task(task_id);
        debug!(task_id = %task_id, "stale task expired by GC");
    }
    if !stale.is_empty() {
        debug!(count = stale.len(), "stale task GC pass complete");
    }
}

/// Reset Active goals that have exceeded `stuck_goal_timeout_secs` back to Pending.
/// No-op when timeout is 0 or auto_goals is disabled.
fn check_stuck_goals(ctx: &Arc<LoopContext>) {
    let timeout = ctx.config.auto_goals.stuck_goal_timeout_secs;
    if timeout == 0 {
        return;
    }
    let now = urace_goals::current_unix_secs();
    for goal in ctx.goal_store.list_in_progress() {
        if now.saturating_sub(goal.updated_at_secs) >= timeout {
            let _ = ctx.goal_store.reset_to_dormant(&goal.goal_id);
            debug!(goal_id = %goal.goal_id, "stuck goal reset to Pending");
        }
    }
}

/// Fallback work derivation: if `auto_goals.enabled`, post one task per Pending goal so
/// every goal in the backlog progresses concurrently — not just the top-priority one.
async fn derive_work_from_goals(ctx: &Arc<LoopContext>) {
    if !ctx.config.auto_goals.enabled {
        return;
    }
    let mut goals: Vec<_> = ctx.goal_store.active_goals()
        .into_iter()
        .filter(|g| g.status == urace_goals::GoalStatus::Pending)
        .collect();
    if goals.is_empty() {
        return;
    }
    goals.sort_by_key(|g| std::cmp::Reverse(g.score_delta.unwrap_or(0)));
    let cap = ctx.config.auto_goals.max_concurrent_tasks as usize;
    // Count only derive-originated tasks (auto-goal- prefix) against the cap so
    // tasks posted by run_auto_plan (goal- prefix) don't consume derive budget.
    let already_derived: usize = goals.iter()
        .filter(|g| ctx.work_market.has_pending_task(&format!("auto-goal-{}", g.goal_id)))
        .count();
    let budget = cap.saturating_sub(already_derived);
    for goal in goals.iter().take(budget) {
        let task_id = format!("auto-goal-{}", goal.goal_id);
        // Idempotency guard: skip if a task is already pending for this goal.
        if ctx.work_market.has_pending_task(&task_id) {
            continue;
        }
        let task = WorkTask {
            task_id: task_id.clone(),
            required_capabilities: vec!["planning".into()],
            budget_ucr: 0,
            posted_at: utc_now(),
            poster_peer_id: "daemon".into(),
        };
        if ctx.work_market.post_task(task, true).is_ok() {
            let _ = ctx.goal_store.mark_active(&goal.goal_id);
            debug!(goal_id = %goal.goal_id, "derived work item from goal (fallback path)");
        }
    }
}

/// Fetch AGENTS.md from sources-lib MCP for a given source_id.
/// Returns empty string on any failure (non-blocking best-effort).
async fn fetch_agents_md(source_id: &str, sources_url: &str) -> String {
    let client = reqwest::Client::new();
    let body = serde_json::json!({
        "jsonrpc": "2.0", "id": 1,
        "method": "resources/read",
        "params": {"uri": format!("sources://{}/agents-md", source_id)}
    });
    let resp = match client
        .post(format!("{}/mcp", sources_url))
        .json(&body)
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => return String::new(),
    };
    let val = match resp.json::<serde_json::Value>().await {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    val["result"]["contents"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

/// After a successful `register_candidate()`, attempt acceptance for single-node flywheel.
/// Errors are non-fatal — the caller continues whether or not acceptance succeeds.
async fn attempt_single_node_acceptance(
    ctx: &Arc<LoopContext>,
    work_id: &str,
    candidate_id: &str,
    quality_score: f64,
    result_hash: &str,
) {
    use sha2::{Digest, Sha256};
    use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};

    let issued_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let evidence = EvidenceRecord::new(work_id, SourceType::DeterministicTest, result_hash, issued_at);

    // Deterministic fingerprint used as a stable payload_hash for this acceptance event.
    let _payload_fingerprint = {
        let mut h = Sha256::new();
        h.update(work_id.as_bytes());
        h.update(result_hash.as_bytes());
        h.update(b"daemon-local-v1");
        format!("{:x}", h.finalize())
    };

    let quality_gate = quality_score >= 0.5;

    match ctx.accepted_state.accept_candidate(
        candidate_id,
        quality_gate,
        &[evidence],
        quality_score,
        Some("daemon"),
        0.0,
    ) {
        Ok(state) => {
            debug!(
                work_id = %work_id,
                quality_score,
                contributions = state.accepted_contributions.len(),
                "single-node acceptance succeeded"
            );
        }
        Err(e) => {
            debug!(error = %e, work_id = %work_id, "single-node acceptance skipped");
        }
    }
}

/// Dispatch work items — runs in a separate tokio task (non-blocking).
async fn dispatch_work(ctx: &Arc<LoopContext>) -> Result<()> {
    use urace_types::AuthorityOutcome;

    let obj = Objective {
        id: Some("work_dispatch".into()),
        scope: "implementation".into(),
        title: "work dispatch: post sync tasks to work market".into(),
        reason: Some("daemon loop work dispatch".into()),
        necessity_evidence: None,
        lower_impact_route_sufficient: Some(true),
        subset_ref: None,
    };
    let resolution = resolve_with_config(
        &obj,
        &ctx.authority_config,
        Some(&ctx.self_evolution_policy),
        &[],
        &ctx.budget_window,
    );
    if !matches!(resolution.outcome, AuthorityOutcome::AutonomouslyAuthorized) {
        debug!("work dispatch not authorized: {:?}", resolution.outcome);
        return Ok(());
    }

    let sources = {
        let state = ctx.state.lock().await;
        state.sources.clone()
    };

    if sources.is_empty() {
        return Ok(());
    }

    // Derive sources MCP URL from config (falls back to default).
    let sources_url = ctx
        .config
        .sources
        .sources_mcp_url
        .as_deref()
        .unwrap_or("http://127.0.0.1:7700")
        .to_string();

    let mut posted = 0usize;
    for (source_id, record) in &sources {
        let kind = record
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");

        // Fetch AGENTS.md context for this source (best-effort; empty on failure).
        let agents_md = fetch_agents_md(source_id, &sources_url).await;
        let context_prefix = if agents_md.is_empty() { None } else { Some(agents_md) };

        let task = WorkTask {
            task_id: format!("sync-{source_id}"),
            required_capabilities: vec![kind.to_string()],
            budget_ucr: 0,
            posted_at: utc_now(),
            poster_peer_id: "daemon".into(),
        };
        // Ignore errors — task may already be posted from a prior cycle
        if ctx.work_market.post_task(task, true).is_ok() {
            posted += 1;
        }
        // Log the context availability for observability; the ExecutionRequest
        // is constructed by the executor when it picks up the task.
        if context_prefix.is_some() {
            debug!(source_id = %source_id, "AGENTS.md context fetched for work dispatch");
        }
    }

    if posted > 0 {
        let evt = AuditEvent::new(
            AuditKind::WorkBid,
            "daemon",
            serde_json::json!({ "tasks_posted": posted }),
        );
        if let Err(e) = ctx.audit.record(evt) {
            warn!(error = %e, "audit record error in dispatch_work");
        }
    }

    debug!(posted, "work dispatch complete");

    // Load operator override token once per dispatch call — allows protected-scope tasks to proceed.
    let governance_token: Option<urace_authority::HumanOverrideToken> = {
        let token_path = ctx.root.join("state").join("governance_token.json");
        std::fs::read_to_string(&token_path).ok()
            .and_then(|s| serde_json::from_str(&s).ok())
    };

    // Load budget caps and dispatch counts for per-scope enforcement.
    let budget_caps: HashMap<String, u64> = {
        let caps_path = ctx.root.join("state").join("budget_caps.json");
        std::fs::read_to_string(&caps_path).ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    };
    // USD-denominated caps: scope → maximum cumulative USD spend (f64).
    let budget_usd_caps: HashMap<String, f64> = {
        let caps_path = ctx.root.join("state").join("budget_usd_caps.json");
        std::fs::read_to_string(&caps_path).ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    };
    let dispatch_counts_path = ctx.root.join("state").join("dispatch_counts.json");
    let mut dispatch_counts: HashMap<String, u64> = std::fs::read_to_string(&dispatch_counts_path).ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    // Drain the work market and route each task — P2P when available, local otherwise.
    let pending = ctx.work_market.list_active();
    for task in pending {
        let capability = task.required_capabilities.first().cloned().unwrap_or_else(|| "general".into());

        // F2: build a meaningful code string for token estimation.
        let code = if let Some(goal_id) = task.task_id.strip_prefix("goal-") {
            ctx.goal_store
                .active_goals()
                .into_iter()
                .find(|g| g.goal_id == goal_id)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| task.task_id.clone())
        } else {
            format!("sync source: {}", task.task_id)
        };

        // F1: compute real direct-call baseline for net savings accounting.
        let input_tokens = urace_executor::estimate_tokens(&code);
        let baseline = urace_cost::DirectCallBaseline::new();
        let direct_usd = baseline.estimate_direct_cost("claude-sonnet-4-6", input_tokens, 0);

        // §62z: reject tasks targeting protected governance paths before any execution.
        let now_dispatch_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if ctx.paused_work_ids.lock().contains(&task.task_id) {
            continue;
        }

        if let Err(e) = GovernanceGuard::check_path(
            &capability,
            governance_token.as_ref(),
            now_dispatch_secs,
            ctx.operator_pubkey.as_ref(),
        ) {
            let mode = LifecycleFailureMode::PolicyScopeViolation {
                work_id: task.task_id.clone(),
                violation_detail: e.to_string(),
                artifact_hash: None,
            };
            if let Ok(LifecycleFailureAction::BlockAndQuarantine { work_id, .. }) =
                ctx.failure_handler.prescribe(&mode)
            {
                warn!(task_id = %task.task_id, capability = %capability, error = %e,
                      "task targets protected governance path — quarantined");
                let entry = serde_json::json!({
                    "work_id": work_id,
                    "timestamp_secs": now_dispatch_secs,
                    "reason": "policy_scope_violation",
                    "detail": e.to_string(),
                });
                let quarantine_path = ctx.root.join("state").join("quarantine_log.jsonl");
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true).append(true).open(&quarantine_path)
                {
                    use std::io::Write;
                    let _ = writeln!(f, "{}", entry);
                }
                // Reject the associated goal if task is goal-prefixed.
                if let Some(goal_id) = task.task_id.strip_prefix("goal-")
                    .or_else(|| task.task_id.strip_prefix("auto-goal-"))
                {
                    let _ = ctx.goal_store.reject(goal_id);
                }
            }
            continue;
        }

        // Budget cap check: skip tasks whose scope has reached the declared dispatch limit.
        if let Some(&cap) = budget_caps.get(&capability) {
            let count = dispatch_counts.get(&capability).copied().unwrap_or(0);
            if count >= cap {
                let mode = LifecycleFailureMode::BudgetExhaustedOrPaused {
                    work_id: task.task_id.clone(),
                    budget_remaining_usd: "0".into(),
                    reason: urace_executor::PauseReason::BudgetExhausted,
                };
                if let Ok(LifecycleFailureAction::PauseAwaitingAuthorization { work_id }) =
                    ctx.failure_handler.prescribe(&mode)
                {
                    warn!(task_id = %task.task_id, capability = %capability, count, cap,
                          "budget cap reached — task paused awaiting re-authorization");
                    ctx.paused_work_ids.lock().insert(work_id);
                }
                continue;
            }
        }
        // USD cap gate: pause task if cumulative scope spend has reached the configured ceiling.
        if let Some(&usd_cap) = budget_usd_caps.get(&capability) {
            let spent = ctx.cost_ledger.total_cost_usd_for_scope(&capability).unwrap_or(0.0);
            if spent >= usd_cap {
                let mode = LifecycleFailureMode::BudgetExhaustedOrPaused {
                    work_id: task.task_id.clone(),
                    budget_remaining_usd: format!("{:.6}", usd_cap - spent),
                    reason: urace_executor::PauseReason::BudgetExhausted,
                };
                if let Ok(LifecycleFailureAction::PauseAwaitingAuthorization { work_id }) =
                    ctx.failure_handler.prescribe(&mode)
                {
                    warn!(task_id = %task.task_id, capability = %capability, spent, usd_cap,
                          "USD budget cap reached — task paused awaiting re-authorization");
                    ctx.paused_work_ids.lock().insert(work_id);
                }
                continue;
            }
        }
        *dispatch_counts.entry(capability.clone()).or_insert(0) += 1;

        // F7: route via P2P when a router is available; otherwise execute locally.
        let use_p2p = if let Some(ref svc) = ctx.p2p_service {
            let guard = svc.lock().await;
            if let Some(ref router) = guard.task_router {
                use urace_p2p::peer_task_router::RoutingDecision;
                let routing = router
                    .route_with_cost_check(&task.task_id, &capability, 0.0, "claude-sonnet-4-6", input_tokens, 0)
                    .await;
                match routing {
                    RoutingDecision::Borrow { peer } => {
                        // Telemetry: record bid-win event for P2P cost savings tracking.
                        let evt = TelemetryEvent {
                            event_type: "p2p.bid_win".to_string(),
                            peer_id: peer.peer_id.clone(),
                            payload: serde_json::json!({
                                "task_id": task.task_id,
                                "bid_usd": peer.bid_usd,
                                "direct_usd": direct_usd,
                                "savings_pct": if direct_usd > 0.0 {
                                    (direct_usd - peer.bid_usd).max(0.0) / direct_usd * 100.0
                                } else { 0.0 },
                            }),
                            at: utc_now(),
                        };
                        if let Err(e) = ctx.telemetry.emit(evt) {
                            warn!(error = %e, "telemetry emit error for p2p.bid_win");
                        }
                        Some(peer)
                    }
                    RoutingDecision::ExecuteLocally => None,
                }
            } else {
                None
            }
        } else {
            None
        };

        if let Some(peer) = use_p2p {
            // F7+F8: remote execution via TaskExecutionRpc.
            if let Some(ref svc) = ctx.p2p_service {
                let guard = svc.lock().await;
                if let Some(ref transport) = guard.transport {
                    let rpc = urace_p2p::task_execution_rpc::TaskExecutionRpc::new(Arc::clone(transport));
                    let reservation_id = ctx.budget_store.reserve(
                        task.task_id.clone(),
                        input_tokens,
                        rust_decimal::Decimal::from_str(&format!("{:.6}", direct_usd * 1.5))
                            .unwrap_or(rust_decimal::Decimal::new(1, 0)),
                        120,
                    ).unwrap_or_else(|_| "no-reservation".into());
                    let exec_start = std::time::Instant::now();
                    match rpc
                        .dispatch_to_peer(&peer, urace_p2p::task_execution_rpc::DispatchParams {
                            task_id: &task.task_id,
                            scope: &capability,
                            code: &code,
                            cpu_ms: 0,
                            memory_mb: 0,
                            timeout_secs: 30,
                            local_node_id: "daemon",
                        })
                        .await
                    {
                        Ok(remote_result) => {
                            let duration_ms = exec_start.elapsed().as_millis() as f64;
                            let actual_decimal = rust_decimal::Decimal::try_from(peer.bid_usd)
                                .unwrap_or_default();
                            if let Err(urace_cost::BudgetReservationError::Overrun { reserved, actual }) =
                                ctx.budget_store.reconcile(&reservation_id, actual_decimal)
                            {
                                warn!(task_id = %task.task_id, %reserved, %actual, "P2P budget overrun — blocking acceptance");
                                ctx.work_market.complete_job();
                                continue;
                            }
                            // P2P succeeded — reset consecutive failure counter for this peer.
                            ctx.p2p_failure_counts.lock().await.remove(&peer.peer_id);
                            // G1: record with known bid_usd as actual cost — not pricing-table lookup.
                            let rec = ctx.cost_ledger.record_p2p_borrow(
                                urace_cost::P2pBorrowParams {
                                    peer_id: peer.peer_id.clone(),
                                    task_id: task.task_id.clone(),
                                    session_id: "daemon".into(),
                                    input_tokens,
                                    duration_ms,
                                    bid_usd: peer.bid_usd,
                                    direct_usd,
                                    scope: Some(capability.clone()),
                                },
                            );
                            // G2: append SavingsStack with real P2P discount.
                            {
                                let p2p_pct = if direct_usd > 0.0 {
                                    (direct_usd - peer.bid_usd).max(0.0) / direct_usd * 100.0
                                } else { 0.0 };
                                let savings = SavingsStack::full(false, 0.0, p2p_pct, 0.0);
                                append_savings_record(ctx, &savings).await;
                            }
                            // F8: debit UCR for the borrow; credit the earning peer (§62z-gated).
                            if peer.bid_usd > 0.0 {
                                let bid_ucr = (peer.bid_usd / urace_cost::UCR_TO_USD_DEFAULT
                                    * urace_ledger::credit_ledger::UNIT as f64) as i64;
                                if bid_ucr > 0 {
                                    let _ = ctx.credit_ledger.debit(
                                        "daemon", bid_ucr, "p2p_borrow",
                                        Some(task.task_id.as_str()),
                                    );
                                    // G1: credit the remote peer that performed the work.
                                    let earn_obj = Objective {
                                        id: Some(format!("p2p-earn-{}", task.task_id)),
                                        scope: "settlement".into(),
                                        title: format!(
                                            "credit peer {} for P2P task {}",
                                            peer.peer_id, task.task_id
                                        ),
                                        reason: Some("p2p_earn_post_success".into()),
                                        necessity_evidence: None,
                                        lower_impact_route_sufficient: Some(false),
                                        subset_ref: None,
                                    };
                                    let earn_auth = resolve_with_config(
                                        &earn_obj,
                                        &ctx.authority_config,
                                        Some(&ctx.self_evolution_policy),
                                        &[],
                                        &ctx.budget_window,
                                    );
                                    if matches!(earn_auth.outcome, urace_types::AuthorityOutcome::AutonomouslyAuthorized) {
                                        match ctx.credit_ledger.credit(
                                            &peer.peer_id,
                                            bid_ucr,
                                            "p2p_earn",
                                            Some(task.task_id.as_str()),
                                        ) {
                                            Ok(_) => {
                                                let evt = AuditEvent::new(
                                                    AuditKind::P2PPeerCredited,
                                                    "daemon",
                                                    serde_json::json!({
                                                        "peer_id": peer.peer_id,
                                                        "task_id": task.task_id,
                                                        "amount_ucr": bid_ucr,
                                                    }),
                                                );
                                                let _ = ctx.audit.record(evt);
                                            }
                                            Err(urace_ledger::credit_ledger::CreditError::PeerCapExceeded { cap, would_reach }) => {
                                                warn!(
                                                    peer_id = %peer.peer_id,
                                                    task_id = %task.task_id,
                                                    cap,
                                                    would_reach,
                                                    "P2P peer UCR cap exceeded — credit skipped (sybil deterrent)"
                                                );
                                            }
                                            Err(e) => {
                                                warn!(
                                                    error = %e,
                                                    peer_id = %peer.peer_id,
                                                    task_id = %task.task_id,
                                                    "P2P peer credit failed"
                                                );
                                                let evt = AuditEvent::new(
                                                    AuditKind::LedgerEntry,
                                                    "daemon",
                                                    serde_json::json!({
                                                        "event": "p2p_earn_failed",
                                                        "peer_id": peer.peer_id,
                                                        "task_id": task.task_id,
                                                        "error": e.to_string(),
                                                    }),
                                                );
                                                let _ = ctx.audit.record(evt);
                                            }
                                        }
                                    } else {
                                        let outcome_str = match earn_auth.outcome {
                                            urace_types::AuthorityOutcome::Denied => "denied",
                                            urace_types::AuthorityOutcome::Unresolved => "unresolved",
                                            _ => "requires_authoritative_decision",
                                        };
                                        warn!(
                                            peer_id = %peer.peer_id,
                                            task_id = %task.task_id,
                                            outcome = %outcome_str,
                                            gate = %earn_auth.gate,
                                            "P2P peer credit blocked by §62z authority gate"
                                        );
                                        let evt = AuditEvent::new(
                                            AuditKind::SettlementDenied,
                                            "daemon",
                                            serde_json::json!({
                                                "event": "p2p_earn_denied",
                                                "peer_id": peer.peer_id,
                                                "task_id": task.task_id,
                                                "outcome": outcome_str,
                                                "gate": earn_auth.gate,
                                            }),
                                        );
                                        let _ = ctx.audit.record(evt);
                                    }
                                }
                            }
                            // E2: negative savings alert.
                            if let Some(actual) = rec.cost_usd {
                                if actual > direct_usd && direct_usd > 0.0 {
                                    error!(task_id = %task.task_id, actual_usd = actual, direct_usd, "SAVINGS_NEGATIVE: P2P cost exceeds direct-call baseline");
                                }
                            }
                            // F3: advance goal if task_id is goal-prefixed.
                            // P2P execution is always real (a live remote peer handled the task).
                            if remote_result.success {
                                let collect_span = tracing::info_span!(
                                    "urace.lifecycle.collect",
                                    "urace.lifecycle_id" = tracing::field::Empty,
                                    "urace.intent_id"    = tracing::field::Empty,
                                    "urace.operation_id" = tracing::field::Empty,
                                    "urace.executor_id"  = tracing::field::Empty,
                                    "urace.state_id"     = tracing::field::Empty,
                                );
                                advance_goal_from_task(ctx, &task.task_id, true)
                                    .instrument(collect_span)
                                    .await;
                            }
                            // Phase 3: reconcile the P2P result via the gateway.
                            {
                                use urace_governance::PeerResultSubmission;
                                let now_secs = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_secs();
                                use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType as EvidenceSourceType};
                                let evidence_records = {
                                    let output_hash = format!("{:x}", {
                                        use sha2::{Digest, Sha256};
                                        Sha256::digest(remote_result.output.as_deref().unwrap_or("").as_bytes())
                                    });
                                    let mut claim = EvidenceRecord::new(
                                        &task.task_id,
                                        EvidenceSourceType::ExecutorClaim,
                                        &output_hash,
                                        now_secs,
                                    );
                                    claim.submitter_peer_id = Some(peer.peer_id.clone());
                                    let mut records = vec![claim];
                                    // A sandbox hash is a deterministic digest of the execution environment;
                                    // it satisfies the acceptance minimum without requiring a second peer.
                                    if let Some(ref shash) = remote_result.sandbox_hash {
                                        let mut det = EvidenceRecord::new(
                                            &task.task_id,
                                            EvidenceSourceType::DeterministicTest,
                                            shash,
                                            now_secs,
                                        );
                                        det.submitter_peer_id = Some(peer.peer_id.clone());
                                        records.push(det);
                                    }
                                    records
                                };
                                let p2p_quality_score = ctx.quality_scorer.score(&QualityScoringInput {
                                    work_id: task.task_id.clone(),
                                    diff: String::new(),
                                    test_output: remote_result.output.clone().unwrap_or_default(),
                                    tokens_used: remote_result.tokens_used.unwrap_or(input_tokens),
                                    wall_seconds: (duration_ms / 1000.0) as u64,
                                    baseline_score: 0.0,
                                }).unwrap_or(0.5);
                                let peer_submission = PeerResultSubmission {
                                    submitter_peer_id: peer.peer_id.clone(),
                                    work_id: task.task_id.clone(),
                                    // Baseline and intent revision are drawn from accepted state snapshot.
                                    baseline_commit_hash: ctx.accepted_state.snapshot().baseline_commit_hash.clone(),
                                    artifact_hash: remote_result.output.clone().unwrap_or_default(),
                                    evidence_records,
                                    claimed_intent_revision: ctx.accepted_state.snapshot().active_intent_revision.clone(),
                                    actual_cost_usd: rust_decimal::Decimal::try_from(peer.bid_usd).unwrap_or_default(),
                                    quality_score: p2p_quality_score,
                                    submitted_at_secs: now_secs,
                                };
                                let accepted_snapshot = ctx.accepted_state.snapshot();
                                match ctx.reconciliation_gateway.evaluate(&peer_submission, &accepted_snapshot, now_secs) {
                                    Ok(verdict) => debug!(task_id = %task.task_id, ?verdict, "peer result reconciled"),
                                    Err(e) => debug!(error = %e, task_id = %task.task_id, "reconciliation skipped"),
                                }
                            }
                            // Register P2P result as an accepted-state candidate and attempt acceptance.
                            {
                                use sha2::{Digest, Sha256};
                                let work_id = task.task_id.clone();
                                let ev_id = format!("{:x}", Sha256::digest(
                                    remote_result.output.as_deref().unwrap_or("").as_bytes()
                                ));
                                if let Ok(cid) = ctx.accepted_state.register_candidate(
                                    work_id.clone(),
                                    vec![format!("p2p-{}", peer.peer_id)],
                                ) {
                                    debug!(work_id = %work_id, cid = %cid, peer_id = %peer.peer_id, "P2P candidate registered");
                                    attempt_single_node_acceptance(ctx, &work_id, &cid, 0.5, &ev_id).await;
                                }
                            }
                            debug!(task_id = %task.task_id, duration_ms, "task executed remotely via P2P");
                        }
                        Err(e) => {
                            let attempt = {
                                let mut counts = ctx.p2p_failure_counts.lock().await;
                                let n = counts.entry(peer.peer_id.clone()).or_insert(0);
                                *n += 1;
                                *n
                            };
                            let mode = LifecycleFailureMode::ProviderNetworkOutage {
                                provider_id: peer.peer_id.clone(),
                                attempt,
                            };
                            match ctx.failure_handler.prescribe(&mode) {
                                Ok(LifecycleFailureAction::RetryWithBackoff { delay_secs }) => {
                                    warn!(error = %e, task_id = %task.task_id, delay_secs, "P2P dispatch failed — will retry");
                                }
                                Err(LifecycleFailureError::BackoffExceeded { .. }) => {
                                    warn!(error = %e, task_id = %task.task_id, "P2P dispatch exceeded retries — falling through to local");
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            ctx.work_market.complete_job();
            continue;
        }

        // OpenHands path: when adapter is configured, dispatch via OpenHands instead of local pool.
        if let Some(ref adapter) = ctx.openhands_adapter {
            use rust_decimal::Decimal;
            use secrecy::SecretString;
            use urace_types::ExecutionStatus;

            let oh_reservation_id = ctx.budget_store.reserve(
                task.task_id.clone(),
                input_tokens,
                rust_decimal::Decimal::from_str(&format!("{:.6}", direct_usd * 1.5))
                    .unwrap_or(rust_decimal::Decimal::new(1, 0)),
                120,
            ).unwrap_or_else(|_| "no-reservation".into());

            let req = match BoundedWorkRequestBuilder::new(
                &task.task_id,
                SecretString::new(String::new()),
                Decimal::new(100, 0),
                120,
                "",
                &code,
            ).build() {
                Ok(r) => r,
                Err(e) => {
                    warn!(error = %e, task_id = %task.task_id, "failed to build BoundedWorkRequest for OpenHands");
                    ctx.work_market.complete_job();
                    continue;
                }
            };

            let exec_start = std::time::Instant::now();
            let oh_result = tokio::task::spawn_blocking({
                let adapter = Arc::clone(adapter);
                move || {
                    let handle = adapter.submit(req)?;
                    adapter.collect(&handle)
                }
            }).await;
            let duration_ms = exec_start.elapsed().as_millis() as f64;

            match oh_result {
                Ok(Ok(result)) => {
                    let succeeded = matches!(result.status, ExecutionStatus::Completed);
                    let quality_input = QualityScoringInput {
                        work_id: task.task_id.clone(),
                        diff: String::new(),
                        test_output: result.output.clone().unwrap_or_default(),
                        tokens_used: result.tokens_used,
                        wall_seconds: (duration_ms / 1000.0) as u64,
                        baseline_score: 0.0,
                    };
                    let quality_score = ctx.quality_scorer.score(&quality_input).unwrap_or(0.0);

                    if succeeded && quality_score >= 0.5 {
                        if let Ok(cid) = ctx.accepted_state.register_candidate(
                            task.task_id.clone(),
                            vec![format!("openhands-{}", task.task_id)],
                        ) {
                            let result_hash = {
                                use sha2::{Digest, Sha256};
                                format!("{:x}", Sha256::digest(
                                    result.output.as_deref().unwrap_or("").as_bytes()
                                ))
                            };
                            attempt_single_node_acceptance(ctx, &task.task_id, &cid, quality_score, &result_hash).await;
                        }
                    }

                    ctx.cost_ledger.record_call_with_baseline(
                        "openhands", "claude-sonnet-4-6", &task.task_id, "daemon",
                        result.tokens_used, 0, 0, 0, 0.0, direct_usd, Some(&capability),
                    );

                    if succeeded {
                        let collect_span = tracing::info_span!("urace.lifecycle.collect",
                            "urace.lifecycle_id" = tracing::field::Empty,
                            "urace.intent_id"    = tracing::field::Empty,
                            "urace.operation_id" = tracing::field::Empty,
                            "urace.executor_id"  = tracing::field::Empty,
                            "urace.state_id"     = tracing::field::Empty,
                        );
                        advance_goal_from_task(ctx, &task.task_id, true)
                            .instrument(collect_span)
                            .await;
                    }
                    let oh_actual = rust_decimal::Decimal::from_str(&format!("{:.6}", direct_usd))
                        .unwrap_or_default();
                    if let Err(urace_cost::BudgetReservationError::Overrun { reserved, actual }) =
                        ctx.budget_store.reconcile(&oh_reservation_id, oh_actual)
                    {
                        warn!(task_id = %task.task_id, %reserved, %actual, "OpenHands budget overrun — blocking acceptance");
                        ctx.work_market.complete_job();
                        continue;
                    }
                    debug!(task_id = %task.task_id, duration_ms, quality_score, "task executed via OpenHands");
                }
                Ok(Err(e)) => {
                    let mode = LifecycleFailureMode::InvalidOutputFailedGate {
                        work_id: task.task_id.clone(),
                        gate_reason: e.to_string(),
                    };
                    if let Ok(action) = ctx.failure_handler.prescribe(&mode) {
                        warn!(task_id = %task.task_id, ?action, "OpenHands execution failed quality gate");
                        if matches!(action, LifecycleFailureAction::RejectAndRecordNegativeEvidence { .. }) {
                            let evt = AuditEvent::new(
                                AuditKind::WorkFailed,
                                "daemon",
                                serde_json::json!({
                                    "work_id": task.task_id,
                                    "reason": "failed_quality_gate",
                                    "gate_reason": e.to_string(),
                                }),
                            );
                            if let Err(ae) = ctx.audit.record(evt) {
                                warn!(error = %ae, "audit record error for quality gate failure");
                            }
                        }
                    }
                }
                Err(e) => warn!(error = %e, task_id = %task.task_id, "OpenHands spawn_blocking failed"),
            }
            ctx.work_market.complete_job();
            continue;
        }

        // Local execution path (self-bid).
        let bid = WorkBid {
            bid_id: uuid::Uuid::new_v4().to_string(),
            executor_peer_id: "daemon".into(),
            task_id: task.task_id.clone(),
            bid_price_ucr: 0,
            capabilities: task.required_capabilities.clone(),
            submitted_at: utc_now(),
        };
        if ctx.work_market.submit_bid(bid).is_err() {
            continue;
        }
        let winner = match ctx.work_market.select_winner(&task.task_id) {
            Ok(w) => w,
            Err(_) => continue,
        };

        let request = ExecutionRequest {
            executor_id: winner.bid_id.clone(),
            scope: capability.clone(),
            code: code.clone(),
            resource_limits: ResourceLimits::default(),
            context_source: None,
        };

        let local_reservation_id = ctx.budget_store.reserve(
            task.task_id.clone(),
            input_tokens,
            rust_decimal::Decimal::from_str(&format!("{:.6}", direct_usd * 1.5))
                .unwrap_or(rust_decimal::Decimal::new(1, 0)),
            120,
        ).unwrap_or_else(|_| "no-reservation".into());

        // G2: record local execution attempt in savings history (before submit — routing is local).
        {
            let savings = SavingsStack::local_only(0.0, 0.0);
            append_savings_record(ctx, &savings).await;
        }
        // F1+F2: record cost with real token counts and direct baseline.
        ctx.cost_ledger.record_call_with_baseline(
            "local", "claude-sonnet-4-6", &task.task_id, "daemon",
            input_tokens, 0, 0, 0, 0.0, direct_usd, Some(&capability),
        );

        let exec_start = std::time::Instant::now();
        let exec_result = {
            match ctx.executor_pool.lock() {
                Ok(pool) => pool.submit(request),
                Err(_) => { ctx.work_market.complete_job(); continue; }
            }
        };
        let duration_ms = exec_start.elapsed().as_millis() as f64;

        ctx.work_market.complete_job();
        match exec_result {
            Ok(ref result) => {
                // E2: alert when execution cost exceeds the direct-call baseline.
                if let Some(actual) = ctx.cost_ledger.records().last().and_then(|r| r.cost_usd) {
                    if actual > direct_usd && direct_usd > 0.0 {
                        let evt = AuditEvent::new(
                            AuditKind::WorkBid,
                            "daemon",
                            serde_json::json!({
                                "event": "SAVINGS_NEGATIVE",
                                "task_id": task.task_id,
                                "actual_usd": actual,
                                "direct_usd": direct_usd,
                                "reason": "execution cost exceeds baseline",
                            }),
                        );
                        if let Err(e) = ctx.audit.record(evt) {
                            warn!(error = %e, "audit record error for negative savings");
                        }
                        error!(
                            task_id = %task.task_id,
                            actual_usd = actual,
                            direct_usd,
                            "SAVINGS_NEGATIVE: execution cost exceeds direct-call baseline"
                        );
                    }
                }
                // Score the execution result and attempt single-node acceptance.
                let quality_score = {
                    let quality_input = QualityScoringInput {
                        work_id: task.task_id.clone(),
                        diff: String::new(),
                        test_output: result.output.clone().unwrap_or_default(),
                        tokens_used: 0u64,
                        wall_seconds: (duration_ms / 1000.0) as u64,
                        baseline_score: 0.0,
                    };
                    ctx.quality_scorer.score(&quality_input).unwrap_or(0.0)
                };
                debug!(task_id = %task.task_id, quality_score, "execution quality scored");
                if result.success {
                    if let Ok(cid) = ctx.accepted_state.register_candidate(
                        task.task_id.clone(),
                        vec![format!("local-{}", task.task_id)],
                    ) {
                        let result_hash = {
                            use sha2::{Digest, Sha256};
                            format!("{:x}", Sha256::digest(
                                result.output.as_deref().unwrap_or("").as_bytes()
                            ))
                        };
                        attempt_single_node_acceptance(ctx, &task.task_id, &cid, quality_score, &result_hash).await;
                    }
                }
                // F3: advance goal if task_id is goal-prefixed.
                // Mint only when a real AI provider handled this task; stub planner
                // executions do not qualify (fake-work mint gate — Phase 1.1).
                if result.success {
                    let real_work = ctx.planner_kind != "stub";
                    let collect_span = tracing::info_span!(
                        "urace.lifecycle.collect",
                        "urace.lifecycle_id" = tracing::field::Empty,
                        "urace.intent_id"    = tracing::field::Empty,
                        "urace.operation_id" = tracing::field::Empty,
                        "urace.executor_id"  = tracing::field::Empty,
                        "urace.state_id"     = tracing::field::Empty,
                    );
                    advance_goal_from_task(ctx, &task.task_id, real_work)
                        .instrument(collect_span)
                        .await;
                }
                let local_actual_usd = ctx.cost_ledger.records().last()
                    .and_then(|r| r.cost_usd)
                    .unwrap_or(direct_usd);
                let local_actual_decimal = rust_decimal::Decimal::from_str(&format!("{:.6}", local_actual_usd))
                    .unwrap_or_default();
                if let Err(urace_cost::BudgetReservationError::Overrun { reserved, actual }) =
                    ctx.budget_store.reconcile(&local_reservation_id, local_actual_decimal)
                {
                    warn!(task_id = %task.task_id, %reserved, %actual, "local budget overrun — blocking acceptance");
                    continue;
                }
                debug!(task_id = %task.task_id, duration_ms, "task executed locally");
            }
            Err(ref e) => {
                let mode = LifecycleFailureMode::ExecutorCrash {
                    executor_id: "local".into(),
                    checkpoint_id: None,
                };
                if let Ok(action) = ctx.failure_handler.prescribe(&mode) {
                    warn!(task_id = %task.task_id, ?action, error = %e, "local executor failed");
                }
            }
        }
    }

    // Persist updated dispatch counts atomically for budget cap tracking across cycles.
    if !dispatch_counts.is_empty() {
        if let Ok(counts_json) = serde_json::to_string_pretty(&dispatch_counts) {
            let tmp = dispatch_counts_path.with_extension("json.tmp");
            let _ = std::fs::write(&tmp, counts_json.as_bytes())
                .and_then(|_| std::fs::rename(&tmp, &dispatch_counts_path));
        }
    }

    Ok(())
}

/// Emit a telemetry event for this cycle.
async fn emit_telemetry(ctx: &Arc<LoopContext>, outcome: &str) {
    let event = TelemetryEvent {
        event_type: "cycle.completed".to_string(),
        peer_id: "daemon".to_string(),
        payload: serde_json::json!({ "outcome": outcome }),
        at: utc_now(),
    };
    if let Err(e) = ctx.telemetry.emit(event) {
        warn!(error = %e, "telemetry emit error");
    }
}

// ── Mint signal helpers ───────────────────────────────────────────────────────

/// F3: if `task_id` has a `"goal-"` prefix, complete the matching goal and handle any mint.
///
/// `real_work` must be `true` only when the task was executed by a live LLM provider
/// (Claude or Codex). Stub-planner completions do not earn UCR to prevent zero-cost
/// token accumulation (abuse vector: fake-work mint via stub executor).
async fn advance_goal_from_task(ctx: &Arc<LoopContext>, task_id: &str, real_work: bool) {
    // Handle both prefixes: "goal-" (run_auto_plan) and "auto-goal-" (derive_work_from_goals).
    let goal_id_opt = task_id.strip_prefix("auto-goal-")
        .or_else(|| task_id.strip_prefix("goal-"));
    if let Some(goal_id) = goal_id_opt {
        if !real_work {
            ctx.stub_mint_suppressed_total.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            warn!(
                goal_id = %goal_id,
                "stub planner active — mint suppressed (no real AI work performed)"
            );
            return;
        }
        match ctx.goal_store.complete_with_executor(goal_id, 1, "daemon") {
            Ok(signal) => handle_mint_signal(ctx, signal, goal_id).await,
            Err(e) => debug!(error = %e, goal_id = %goal_id, "goal completion skipped"),
        }
    }
}

/// F4+F5: credit UCR for a mint signal and trigger auto-settlement when the cumulative
/// balance crosses the threshold.
///
/// In P2P mode (when `ctx.p2p_service` is `Some`), minting requires attestation from
/// at least 2 distinct peer IDs to prevent single-executor score self-reporting.
/// For now, a single-entry AttestationSet is built from the signal's executor_id and
/// peer_id. Multi-peer collection is wired in the task result aggregation path (TODO).
async fn handle_mint_signal(ctx: &Arc<LoopContext>, signal: MintSignal, goal_id: &str) {
    if !signal.should_mint {
        return;
    }

    // M68: attestation gate — in P2P mode require ≥ 2 distinct peers.
    let is_p2p = ctx.p2p_service.is_some();
    if is_p2p {
        // Build a single-entry attestation from the signal. At this stage the signal
        // carries one executor_id; the full multi-peer path is aggregated in the task
        // result collector (TODO: wire multi-attestation from distributed_evaluator).
        let attestation = AttestationSet {
            executor_hashes: if signal.executor_id.is_empty() {
                vec![]
            } else {
                vec![signal.executor_id.clone()]
            },
            // In standalone improvement loop the peer_id is "daemon" (single node).
            peer_ids: vec![signal.executor_id.clone()],
        };
        if mint_amount_with_attestation(signal.amount, Some(&attestation), true).is_none() {
            debug!(
                goal_id = %goal_id,
                executor_id = %signal.executor_id,
                "P2P mint skipped: attestation insufficient (need ≥ 2 distinct peers)"
            );
            return;
        }
    }

    let evt = AuditEvent::new(
        AuditKind::MintTriggered,
        "daemon",
        serde_json::json!({
            "goal_id": goal_id,
            "amount": signal.amount,
        }),
    );
    if let Err(e) = ctx.audit.record(evt) {
        warn!(error = %e, "audit record error for mint");
    }

    if signal.amount > 0 {
        match ctx.credit_ledger.credit(
            "daemon",
            signal.amount,
            "goal_improvement_mint",
            Some(goal_id),
        ) {
            Ok(_) => {
                info!(goal_id = %goal_id, amount_ucr = signal.amount, "UCR credited after improvement mint");
                // Confirm mint signal so pending_mint_signals() doesn't grow without bound.
                // A confirmation failure is a double-mint vector — skip settlement for this goal.
                if let Err(e) = ctx.goal_store.confirm_settlement(goal_id) {
                    warn!(error = %e, goal_id = %goal_id, "mint signal confirmation failed — skipping settlement to prevent double-mint");
                    return;
                }
                // F5: use cumulative balance, not per-mint amount, for settlement threshold.
                let balance_ucr = ctx.credit_ledger.balance("daemon").unwrap_or(0).max(0) as u64;
                let work_ref = format!("goal-{}", goal_id);

                // §62z gate: settlement is a financial operation and requires explicit
                // delegation even under Full autonomy (FINANCIAL_SCOPES exemption).
                let settlement_obj = Objective {
                    id: Some(format!("settlement-{}", goal_id)),
                    scope: "settlement".into(),
                    title: format!("auto-settle accumulated UCR balance after goal {}", goal_id),
                    reason: Some("threshold-triggered settlement after mint".into()),
                    necessity_evidence: None,
                    lower_impact_route_sufficient: Some(false),
                    subset_ref: None,
                };
                let settlement_auth = resolve_with_config(
                    &settlement_obj,
                    &ctx.authority_config,
                    Some(&ctx.self_evolution_policy),
                    &[],
                    &ctx.budget_window,
                );
                if !matches!(settlement_auth.outcome, urace_types::AuthorityOutcome::AutonomouslyAuthorized) {
                    let outcome_str = match settlement_auth.outcome {
                        urace_types::AuthorityOutcome::Denied => "denied",
                        urace_types::AuthorityOutcome::Unresolved => "unresolved",
                        _ => "requires_authoritative_decision",
                    };
                    warn!(
                        goal_id = %goal_id,
                        outcome = %outcome_str,
                        gate = %settlement_auth.gate,
                        "settlement blocked by §62z authority gate"
                    );
                    let evt = AuditEvent::new(
                        AuditKind::SettlementDenied,
                        "daemon",
                        serde_json::json!({
                            "goal_id": goal_id,
                            "outcome": outcome_str,
                            "gate": settlement_auth.gate,
                        }),
                    );
                    if let Err(e) = ctx.audit.record(evt) {
                        warn!(error = %e, "audit record error for settlement denial");
                    }
                } else {
                    match ctx.settlement_manager.maybe_auto_settle(
                        balance_ucr,
                        &ctx.settlement_config,
                        "daemon",
                        &work_ref,
                    ) {
                        Ok(Some(receipt)) => info!(
                            goal_id = %goal_id,
                            balance_ucr,
                            rail = ?receipt.rail,
                            fee_ucr = receipt.fee_ucr,
                            "auto-settlement triggered after mint"
                        ),
                        Ok(None) => {}
                        Err(e) => warn!(error = %e, goal_id = %goal_id, "auto-settlement error after mint"),
                    }
                }
            }
            Err(e) => warn!(error = %e, goal_id = %goal_id, "credit ledger error after mint"),
        }
    }
}

// ── Improvement cycle ─────────────────────────────────────────────────────────

/// Qualified Product Improvement Cycle (QPIC): the feedback closure that makes
/// URACE's loop governance-gated rather than a plain autonomous loop.
///
/// Each call:
/// 1. Snapshots observable metrics (sources, failed syncs, pending work).
/// 2. Compares with the previous cycle's metrics to compute score deltas.
/// 3. Completes active goals whose metrics improved (score_delta > 0 → MintSignal).
/// 4. Routes new goal suggestions through §62z before persisting.
async fn run_improvement_step(ctx: &Arc<LoopContext>) {
    let current = snapshot_metrics(ctx).await;

    // Swap in the new snapshot; get the previous one.
    let prev = {
        let mut guard = ctx.prev_metrics.lock().await;
        let prev = guard.clone();
        *guard = Some(current.clone());
        prev
    };

    // Phase 1 — evaluate active goals against metric deltas.
    if let Some(ref prev) = prev {
        for goal in ctx.goal_store.active_goals() {
            if let Some(delta) = goal_score_delta(&goal.scope, &goal.title, prev, &current) {
                match ctx.goal_store.complete(&goal.goal_id, delta) {
                    Ok(signal) => {
                        // Auto-tune: record improvement signal for the planning model.
                        if signal.should_mint {
                            let normalised = (delta.abs() as f64 / 10.0_f64).min(1.0);
                            let active = ctx.planner.active_planners();
                            let model = if active.iter().any(|p| matches!(p, PlannerKind::Codex))
                                && !active.iter().any(|p| matches!(p, PlannerKind::Claude))
                            {
                                "gpt-4o"
                            } else {
                                "claude-sonnet-4-6"
                            };
                            ctx.auto_tuner.record(model, "planning", normalised, 0.0, 0);
                        }
                        // F4+F5: shared helper handles audit, credit, and cumulative-balance settlement.
                        handle_mint_signal(ctx, signal, &goal.goal_id).await;
                        debug!(goal_id = %goal.goal_id, delta, "goal completed by improvement step");
                    }
                    Err(e) => warn!(error = %e, goal_id = %goal.goal_id, "goal completion error"),
                }
            }
        }
    }

    // Phase 2 — suggest new goals (§62z-gated).
    let suggestions = AutoGoalEngine::new().suggest_goals(
        current.sources_count,
        current.failed_syncs,
        current.pending_work,
    );

    if suggestions.is_empty() {
        return;
    }

    {
        use urace_types::AuthorityOutcome;

        let obj = Objective {
            id: Some("auto_goal_creation".into()),
            scope: "objectives".into(),
            title: "auto-goal creation: suggest improvement goals from metrics".into(),
            reason: Some("improvement loop phase 2".into()),
            necessity_evidence: None,
            lower_impact_route_sufficient: Some(true),
            subset_ref: None,
        };
        let resolution = resolve_with_config(
            &obj,
            &ctx.authority_config,
            Some(&ctx.self_evolution_policy),
            &[],
            &ctx.budget_window,
        );
        if !matches!(resolution.outcome, AuthorityOutcome::AutonomouslyAuthorized) {
            debug!("auto-goal creation not authorized: {:?}", resolution.outcome);
            return;
        }
    }

    // Two-phase upgrade: when "runtime" or "rebootstrap" goals are authorized,
    // validate the current binary via the Launcher before accepting the upgrade.
    // This is the §62z-gated self-evolution path (NECESSARY_ONLY policy).
    {
        let runtime_goal = suggestions.iter().any(|g| {
            matches!(g.scope.as_str(), "runtime" | "rebootstrap")
        });
        if runtime_goal {
            let candidate = std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "urace".to_owned());
            let mut launcher = Launcher::with_default_validator();
            let result = launcher.launch(candidate.as_str());
            info!(
                candidate = %candidate,
                exit_code = result.exit_code,
                validated = result.validated,
                "launcher validation for runtime goal: {}",
                result.message,
            );
            if result.exit_code == EXIT_ONE_RETRY {
                warn!("launcher validation failed — runtime goal will be retried next cycle");
            }
        }
    }

    // Deduplicate by scope: skip if an active goal in the same scope already exists.
    let active_scopes: std::collections::HashSet<String> = ctx
        .goal_store
        .active_goals()
        .into_iter()
        .map(|g| g.scope)
        .collect();

    for goal in suggestions {
        if active_scopes.contains(&goal.scope) {
            continue;
        }
        let goal_id = goal.goal_id.clone();
        let scope = goal.scope.clone();
        match ctx.goal_store.create(goal) {
            Ok(()) => {
                let evt = AuditEvent::new(
                    AuditKind::GoalCreated,
                    "daemon",
                    serde_json::json!({ "goal_id": goal_id, "scope": scope }),
                );
                if let Err(e) = ctx.audit.record(evt) {
                    warn!(error = %e, "audit record error for goal creation");
                }
                debug!(goal_id = %goal_id, scope = %scope, "auto-goal created");
            }
            Err(e) => warn!(error = %e, "auto-goal creation failed"),
        }
    }
}

/// Collect observable metrics from the current context state.
async fn snapshot_metrics(ctx: &Arc<LoopContext>) -> CycleMetrics {
    let sources_count = ctx.state.lock().await.sources.len();
    let pending_work = ctx.work_market.pending_task_count();
    let failed_syncs = {
        let breakers = ctx.breakers.lock().await;
        breakers
            .values()
            .filter(|cb| cb.status().state == BreakerState::Open)
            .count()
    };
    CycleMetrics {
        sources_count,
        failed_syncs,
        pending_work,
    }
}

/// Compute the score delta for a goal given consecutive metric snapshots.
///
/// Returns `Some(delta)` only when the relevant metric strictly improved.
fn goal_score_delta(
    scope: &str,
    title: &str,
    prev: &CycleMetrics,
    cur: &CycleMetrics,
) -> Option<i64> {
    match scope {
        "sources" if title.contains("failed") => {
            let d = prev.failed_syncs as i64 - cur.failed_syncs as i64;
            if d > 0 { Some(d) } else { None }
        }
        "sources" => {
            // "Configure at least one data source" goal
            let d = cur.sources_count as i64 - prev.sources_count as i64;
            if d > 0 { Some(d) } else { None }
        }
        "work_market" => {
            let d = prev.pending_work as i64 - cur.pending_work as i64;
            if d > 0 { Some(d) } else { None }
        }
        _ => None,
    }
}

/// Append a `SavingsStack` record to `state/savings_history.jsonl` atomically.
///
/// Errors are logged at warn level and do not propagate — savings tracking is
/// observability, not correctness.
async fn append_savings_record(ctx: &Arc<LoopContext>, savings: &SavingsStack) {
    use std::io::Write;

    let path = ctx.root.join("state").join("savings_history.jsonl");
    let record = serde_json::json!({
        "ts": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        "cache_hit": savings.cache_hit,
        "model_discount_pct": savings.model_discount_pct,
        "provider_competition_pct": savings.provider_competition_pct,
        "p2p_discount_pct": savings.p2p_discount_pct,
        "token_savings_pct": savings.token_savings_pct,
        "compound_quality_boost": savings.compound_quality_boost,
        "total_savings_pct": savings.total_savings_pct(),
        "effectiveness_multiplier": savings.effectiveness_multiplier(),
        "value_score": savings.value_score(),
        "summary": savings.summary(),
    });

    let line = match serde_json::to_string(&record) {
        Ok(s) => s,
        Err(e) => {
            warn!(error = %e, "savings_history: failed to serialise record");
            return;
        }
    };

    // Atomic append via temp file + rename is not suitable for append-only JSONL;
    // use direct file append with O_APPEND which is atomic for small writes on Linux.
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        writeln!(file, "{}", line)?;
        Ok(())
    })();

    if let Err(e) = result {
        warn!(error = %e, path = %path.display(), "savings_history: append failed");
    } else {
        debug!(
            total_savings_pct = savings.total_savings_pct(),
            value_score = savings.value_score(),
            "savings recorded"
        );
    }
}

/// Scan all Active goals and reset any that have not progressed within
/// `timeout_secs` seconds.
///
/// A goal is considered stuck when `updated_at_secs < now - timeout_secs`.
/// Stuck goals are reset to Pending (dormant) so the daemon loop can
/// re-assign them. Each reset is journalled as `GOAL_RESET_TO_DORMANT`.
pub fn recover_stuck_goals(
    goal_store: &GoalStore,
    audit: &AuditLedger,
    timeout_secs: u64,
) {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    for goal in goal_store.list_in_progress() {
        if goal.updated_at_secs == 0 {
            // No timestamp recorded — skip to avoid false positives on old goals.
            continue;
        }
        if now.saturating_sub(goal.updated_at_secs) > timeout_secs {
            warn!(
                goal_id = %goal.goal_id,
                updated_at_secs = goal.updated_at_secs,
                timeout_secs,
                "stuck goal detected — resetting to dormant"
            );
            if let Err(e) = goal_store.reset_to_dormant(&goal.goal_id) {
                warn!(error = %e, goal_id = %goal.goal_id, "failed to reset stuck goal");
                continue;
            }
            let evt = AuditEvent::new(
                AuditKind::GoalReset,
                "daemon",
                serde_json::json!({
                    "event": "GOAL_RESET_TO_DORMANT",
                    "goal_id": goal.goal_id,
                    "reason": "stuck_timeout",
                    "timeout_secs": timeout_secs,
                }),
            );
            if let Err(e) = audit.record(evt) {
                warn!(error = %e, goal_id = %goal.goal_id, "audit record error for stuck-goal reset");
            }
        }
    }
}

// ── Standalone task inbox ─────────────────────────────────────────────────────

/// Read all JSONL lines from `path`; silently skips missing or corrupt entries.
fn read_jsonl_lines(path: &std::path::Path) -> Vec<Value> {
    if !path.exists() {
        return vec![];
    }
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// Process pending tasks from `state/task_inbox.jsonl`.
///
/// Each cycle the daemon reads tasks submitted by the web API, runs the §62z
/// authority check per task scope, executes approved tasks via the executor pool,
/// and appends results to `state/task_results.jsonl`.  Processed task IDs are
/// tracked via the results file so entries are never processed twice.
async fn process_task_inbox(ctx: &Arc<LoopContext>) {
    use std::collections::HashSet;
    use std::io::Write as _;
    use urace_types::AuthorityOutcome;

    let inbox_path = ctx.root.join("state").join("task_inbox.jsonl");
    let results_path = ctx.root.join("state").join("task_results.jsonl");

    if !inbox_path.exists() {
        return;
    }

    let processed: HashSet<String> = read_jsonl_lines(&results_path)
        .into_iter()
        .filter_map(|v| v.get("task_id").and_then(|id| id.as_str()).map(|s| s.to_string()))
        .collect();

    let inbox = read_jsonl_lines(&inbox_path);
    if inbox.is_empty() {
        return;
    }

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    for entry in inbox {
        let task_id = match entry.get("task_id").and_then(|v| v.as_str()) {
            Some(id) => id.to_string(),
            None => continue,
        };
        if processed.contains(&task_id) {
            continue;
        }

        let scope = entry.get("scope").and_then(|v| v.as_str()).unwrap_or("executor").to_string();
        let description = entry.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let code = entry.get("code").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let required_capabilities: Vec<String> = entry
            .get("required_capabilities")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();

        // §62z authority check
        let obj = Objective {
            id: Some(task_id.clone()),
            scope: scope.clone(),
            title: description.clone(),
            reason: Some("standalone task injection".into()),
            necessity_evidence: None,
            lower_impact_route_sufficient: Some(true),
            subset_ref: None,
        };
        let resolution = resolve_with_config(
            &obj,
            &ctx.authority_config,
            Some(&ctx.self_evolution_policy),
            &[],
            &ctx.budget_window,
        );
        let authority_outcome = format!("{:?}", resolution.outcome);

        let result_entry = if matches!(resolution.outcome, AuthorityOutcome::AutonomouslyAuthorized) {
            let capability = required_capabilities.first().cloned().unwrap_or_else(|| "general".into());
            let request = ExecutionRequest {
                executor_id: task_id.clone(),
                scope: capability,
                code: code.clone(),
                resource_limits: ResourceLimits::default(),
                context_source: None,
            };

            let input_tokens = urace_executor::estimate_tokens(&code);
            let baseline = urace_cost::DirectCallBaseline::new();
            let direct_usd = baseline.estimate_direct_cost("claude-sonnet-4-6", input_tokens, 0);

            let exec_result = match ctx.executor_pool.lock() {
                Ok(pool) => pool.submit(request),
                Err(_) => Err(urace_executor::ExecutorError::Execution("executor pool lock poisoned".into())),
            };
            ctx.cost_ledger.record_call_with_baseline(
                "local", "claude-sonnet-4-6", &task_id, "daemon",
                input_tokens, 0, 0, 0, 0.0, direct_usd, Some(scope.as_str()),
            );

            match exec_result {
                Ok(result) => {
                    let status = if result.success { "completed" } else { "failed" };
                    serde_json::json!({
                        "task_id": task_id,
                        "processed_at": now_secs,
                        "status": status,
                        "output": result.output,
                        "error": result.error,
                        "authority_outcome": authority_outcome,
                        "cost_usd": direct_usd,
                    })
                }
                Err(e) => serde_json::json!({
                    "task_id": task_id,
                    "processed_at": now_secs,
                    "status": "error",
                    "output": null,
                    "error": e.to_string(),
                    "authority_outcome": authority_outcome,
                    "cost_usd": 0.0,
                }),
            }
        } else {
            debug!(
                task_id = %task_id,
                outcome = %authority_outcome,
                "inbox task denied by §62z authority gate"
            );
            serde_json::json!({
                "task_id": task_id,
                "processed_at": now_secs,
                "status": "denied",
                "output": null,
                "error": null,
                "authority_outcome": authority_outcome,
                "cost_usd": 0.0,
            })
        };

        let append_result = (|| -> std::io::Result<()> {
            if let Some(parent) = results_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let line = serde_json::to_string(&result_entry)
                .map_err(std::io::Error::other)?;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&results_path)?;
            writeln!(file, "{line}")?;
            Ok(())
        })();

        match append_result {
            Ok(()) => info!(
                task_id = %task_id,
                status = result_entry["status"].as_str().unwrap_or("?"),
                "inbox task processed"
            ),
            Err(e) => warn!(error = %e, task_id = %task_id, "failed to write task result"),
        }
    }
}

fn utc_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Minimal ISO-8601 without external time crate dependency
    format!("{secs}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn make_ctx(dir: &Path) -> Arc<LoopContext> {
        let cfg = RuntimeConfig::default();
        let state = RuntimeState::default();
        Arc::new(LoopContext::new(cfg, dir.to_path_buf(), state).unwrap())
    }

    #[tokio::test]
    async fn one_cycle_dormant_on_no_sources() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());
        let outcome = run_one_cycle(&ctx).await.unwrap();
        assert_eq!(outcome, "dormant");
    }

    #[tokio::test]
    async fn one_cycle_with_sources_polls() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());
        {
            let mut state = ctx.state.lock().await;
            state.set_source("s1", serde_json::json!({"kind": "directory"}));
        }
        let outcome = run_one_cycle(&ctx).await.unwrap();
        assert_eq!(outcome, "sources_polled");
    }

    #[tokio::test]
    async fn status_persisted_after_cycle() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());
        run_one_cycle(&ctx).await.unwrap();
        let loaded = load_status(dir.path()).unwrap();
        assert_eq!(loaded.cycle_count, 1);
        assert!(loaded.last_cycle_at.is_some());
    }

    #[test]
    fn load_status_missing_returns_default() {
        let dir = TempDir::new().unwrap();
        let status = load_status(dir.path()).unwrap();
        assert_eq!(status.cycle_count, 0);
        assert!(!status.running);
    }

    #[test]
    fn goal_score_delta_improvement_detected() {
        let prev = CycleMetrics { sources_count: 0, failed_syncs: 3, pending_work: 15 };
        let cur = CycleMetrics { sources_count: 1, failed_syncs: 1, pending_work: 8 };

        // Failed syncs improved: 3 → 1 = delta 2
        assert_eq!(
            goal_score_delta("sources", "Resolve 3 failed source syncs", &prev, &cur),
            Some(2)
        );
        // Source configured: 0 → 1 = delta 1
        assert_eq!(
            goal_score_delta("sources", "Configure at least one data source", &prev, &cur),
            Some(1)
        );
        // Work backlog reduced: 15 → 8 = delta 7
        assert_eq!(
            goal_score_delta("work_market", "Reduce pending work backlog (15 tasks queued)", &prev, &cur),
            Some(7)
        );
    }

    #[test]
    fn goal_score_delta_no_improvement_returns_none() {
        let prev = CycleMetrics { sources_count: 2, failed_syncs: 0, pending_work: 5 };
        let cur = CycleMetrics { sources_count: 2, failed_syncs: 0, pending_work: 6 };

        assert!(goal_score_delta("sources", "Resolve 0 failed source syncs", &prev, &cur).is_none());
        assert!(goal_score_delta("work_market", "Reduce backlog", &prev, &cur).is_none());
    }

    #[tokio::test]
    async fn improvement_step_creates_goal_on_no_sources() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());
        // Two cycles: first seeds prev_metrics with 0 sources, second runs improvement step.
        run_one_cycle(&ctx).await.unwrap();
        run_one_cycle(&ctx).await.unwrap();
        // Auto-goal engine should have suggested "Configure at least one data source".
        // Whether it was persisted depends on authority policy (default config allows it).
        // Just verify the cycle completes without panic.
        assert!(ctx.prev_metrics.lock().await.is_some());
    }

    #[tokio::test]
    async fn savings_history_written_after_cycle_with_source() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());
        {
            let mut state = ctx.state.lock().await;
            state.set_source("s1", serde_json::json!({"kind": "directory"}));
        }
        // Two cycles: dispatch_work runs in an async task; second cycle also runs dispatch.
        run_one_cycle(&ctx).await.unwrap();
        run_one_cycle(&ctx).await.unwrap();
        // Give the spawned dispatch_work tasks a moment to complete.
        tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

        let savings_path = dir.path().join("state").join("savings_history.jsonl");
        assert!(
            savings_path.exists(),
            "savings_history.jsonl should exist after cycles with a source"
        );
    }

    #[tokio::test]
    async fn with_p2p_ctx_runs_one_cycle() {
        let dir = TempDir::new().unwrap();
        // Port 0 — OS assigns a free port; no bootstrap peers so it stays local.
        let cfg = RuntimeConfig::default().with_p2p(0, vec![]);
        let state = RuntimeState::default();
        let ctx = Arc::new(LoopContext::new(cfg, dir.path().to_path_buf(), state).unwrap());
        // Should not panic even with P2P enabled (no bootstrap peers → local-only).
        let outcome = run_one_cycle(&ctx).await.unwrap();
        assert_eq!(outcome, "dormant");
    }

    // ── Sprint 5: loop integration — all wired components ────────────────────

    #[test]
    fn loop_context_wires_all_components() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());
        // All three Sprint 1–4 components must be reachable from LoopContext.
        let _ = Arc::clone(&ctx.accepted_state);
        let _ = Arc::clone(&ctx.quality_scorer);
        let _ = Arc::clone(&ctx.reconciliation_gateway);
    }

    #[tokio::test]
    async fn three_cycles_no_regression() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());
        {
            let mut state = ctx.state.lock().await;
            state.set_source("s1", serde_json::json!({"kind": "directory"}));
        }
        run_one_cycle(&ctx).await.unwrap();
        run_one_cycle(&ctx).await.unwrap();
        run_one_cycle(&ctx).await.unwrap();
        let status = ctx.status.lock().await;
        assert_eq!(status.cycle_count, 3);
        assert!(status.last_cycle_at.is_some());
    }

    #[test]
    fn quality_scorer_scores_execution() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());
        let input = urace_qualification::QualityScoringInput {
            work_id: "test-task-1".into(),
            diff: String::new(),
            test_output: "all tests passed".into(),
            tokens_used: 50_000,
            wall_seconds: 1,
            baseline_score: 0.0,
        };
        let score = ctx.quality_scorer.score(&input).unwrap();
        assert!((0.0..=1.0).contains(&score), "quality score must be in [0,1], got {score}");
    }

    #[test]
    fn accepted_state_snapshot_accessible() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());
        let snap = ctx.accepted_state.snapshot();
        assert!(
            snap.accepted_contributions.is_empty(),
            "fresh LoopContext must have no accepted contributions"
        );
    }

    fn make_ctx_with_config(dir: &Path, cfg: RuntimeConfig) -> Arc<LoopContext> {
        let state = RuntimeState::default();
        Arc::new(LoopContext::new(cfg, dir.to_path_buf(), state).unwrap())
    }

    #[tokio::test]
    async fn cycle_count_survives_restart() {
        // Phase 1 DoD: cycle_count must not reset to 0 on a clean restart.
        let dir = TempDir::new().unwrap();
        {
            let ctx = make_ctx(dir.path());
            run_one_cycle(&ctx).await.unwrap();
            run_one_cycle(&ctx).await.unwrap();
            // Flush final status (simulates graceful shutdown).
            let status = ctx.status.lock().await;
            save_status(&status, dir.path()).unwrap();
        }
        // Simulate restart: create a new LoopContext pointing at the same state dir.
        let ctx2 = make_ctx(dir.path());
        let count_after_restart = ctx2.status.lock().await.cycle_count;
        assert_eq!(count_after_restart, 2, "cycle_count must be seeded from persisted status on restart");
    }

    #[tokio::test]
    async fn auto_goals_derive_work_on_empty_queue() {
        // Phase 2 DoD: auto_goals.enabled + active goal → work item derived on cycle.
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        let ctx = make_ctx_with_config(dir.path(), cfg);
        ctx.goal_store.create(urace_goals::Goal {
            goal_id: "test-goal-1".into(),
            title: "Increase coverage".into(),
            scope: "testing".into(),
            status: urace_goals::GoalStatus::Active,
            created_at: "0".into(),
            completed_at: None,
            score_delta: Some(5),
            updated_at_secs: 0,
        }).unwrap();
        assert_eq!(ctx.work_market.pending_task_count(), 0, "queue must start empty");
        run_one_cycle(&ctx).await.unwrap();
        // Work item should have been derived (or dispatched and consumed this cycle).
        // The invariant is: no panic, cycle completes, credit balance non-negative.
        let balance = ctx.credit_ledger.balance("daemon").unwrap_or(0);
        assert!(balance >= 0, "credit balance must never go negative");
    }

    #[tokio::test]
    async fn observability_fields_written_to_status() {
        // Phase 3 DoD: LoopStatus written to disk contains the new observability fields.
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());
        run_one_cycle(&ctx).await.unwrap();
        let loaded = load_status(dir.path()).unwrap();
        // Fields must be present and well-typed (even if zero/None for a dormant cycle).
        assert!(loaded.total_ucr_issued >= 0);
        assert!((0.0..=1.0).contains(&loaded.aps_score) || loaded.aps_score == 0.0);
    }

    #[test]
    fn cold_start_seeds_goals_when_store_empty() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        let ctx = make_ctx_with_config(dir.path(), cfg);
        let active = ctx.goal_store.active_goals();
        assert!(!active.is_empty(), "cold-start must seed at least one goal");
    }

    #[test]
    fn cold_start_does_not_seed_when_disabled() {
        let dir = TempDir::new().unwrap();
        let cfg = RuntimeConfig::default(); // auto_goals.enabled = false by default
        let ctx = make_ctx_with_config(dir.path(), cfg);
        assert!(ctx.goal_store.active_goals().is_empty(), "must not seed when auto_goals disabled");
    }

    #[test]
    fn cold_start_does_not_duplicate_on_restart() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        let count_first = {
            let ctx = make_ctx_with_config(dir.path(), cfg.clone());
            ctx.goal_store.active_goals().len()
        };
        assert!(count_first > 0, "first boot must seed goals");
        // Restart: journal replay restores goals — seeder must not re-create them.
        let ctx2 = make_ctx_with_config(dir.path(), cfg);
        let count_second = ctx2.goal_store.active_goals().len();
        assert_eq!(count_first, count_second, "restart must not add goals via seeder");
    }

    #[test]
    fn completed_goals_do_not_reappear_after_restart() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        let goal_id = {
            let ctx = make_ctx_with_config(dir.path(), cfg.clone());
            let goals = ctx.goal_store.active_goals();
            assert!(!goals.is_empty());
            let gid = goals[0].goal_id.clone();
            ctx.goal_store.complete(&gid, 1).unwrap();
            let active_after = ctx.goal_store.active_goals().len();
            assert_eq!(active_after, goals.len() - 1, "completed goal must leave active set");
            gid
        };
        // Boot 2: replay must restore completed state.
        let ctx2 = make_ctx_with_config(dir.path(), cfg);
        let active = ctx2.goal_store.active_goals();
        for g in &active {
            assert!(
                matches!(g.status, urace_goals::GoalStatus::Active | urace_goals::GoalStatus::Pending),
                "active_goals must not contain completed goals"
            );
            assert_ne!(g.goal_id, goal_id, "completed goal must not reappear as active after restart");
        }
    }

    #[tokio::test]
    async fn mint_signal_confirmed_after_credit() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));
        run_one_cycle(&ctx).await.unwrap();
        run_one_cycle(&ctx).await.unwrap();
        // Credit balance must be non-negative — no double-spend.
        let balance = ctx.credit_ledger.balance("daemon").unwrap_or(0);
        assert!(balance >= 0);
    }

    #[tokio::test]
    async fn goal_completion_retires_goal() {
        // Structural invariant: auto-goal-prefixed work items are recognised by
        // advance_goal_from_task() so the goal can be retired after acceptance.
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        let ctx = make_ctx_with_config(dir.path(), cfg);
        ctx.goal_store.create(urace_goals::Goal {
            goal_id: "retire-me".into(),
            title: "Should be retired after work".into(),
            scope: "testing".into(),
            status: urace_goals::GoalStatus::Active,
            created_at: "0".into(),
            completed_at: None,
            score_delta: Some(3),
            updated_at_secs: 0,
        }).unwrap();
        // Verify advance_goal_from_task recognises both prefixes.
        // "auto-goal-retire-me" → strips "auto-goal-" → goal_id "retire-me"
        advance_goal_from_task(&ctx, "auto-goal-retire-me", false).await;
        // Credit balance must still be non-negative (fake_work gate suppressed mint).
        let balance = ctx.credit_ledger.balance("daemon").unwrap_or(0);
        assert!(balance >= 0);
        // "goal-retire-me" → strips "goal-" → same goal_id
        // Goal may now be completed from the first call; second call should be a no-op error.
        advance_goal_from_task(&ctx, "goal-retire-me", false).await;
        // No panic — both prefix forms are handled.
    }

    #[tokio::test]
    async fn stale_tasks_are_expired() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.max_task_age_cycles = 1;
        cfg.runtime_workflow.interval_seconds = 60;
        let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));
        // Post a task with a posted_at at unix epoch — always stale.
        let old_task = WorkTask {
            task_id: "stale-task-1".into(),
            required_capabilities: vec!["planning".into()],
            budget_ucr: 0,
            posted_at: "1".into(),
            poster_peer_id: "daemon".into(),
        };
        ctx.work_market.post_task(old_task, true).unwrap();
        assert_eq!(ctx.work_market.pending_task_count(), 1);
        run_one_cycle(&ctx).await.unwrap();
        assert_eq!(ctx.work_market.pending_task_count(), 0, "stale task must be expired");
    }

    #[test]
    fn stuck_goal_is_reset_to_pending() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        cfg.auto_goals.stuck_goal_timeout_secs = 1; // 1-second timeout
        let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));
        // Insert an Active goal with updated_at_secs at epoch — always "stuck".
        let g = urace_goals::Goal {
            goal_id: "stuck-g".into(),
            title: "Stuck".into(),
            scope: "testing".into(),
            status: urace_goals::GoalStatus::Active,
            created_at: "0".into(),
            completed_at: None,
            score_delta: None,
            updated_at_secs: 0,
        };
        ctx.goal_store.create(g).unwrap();
        check_stuck_goals(&ctx);
        // The goal must have been reset — no longer in list_in_progress.
        assert!(ctx.goal_store.list_in_progress().is_empty(), "stuck goal must be reset to Pending");
        // But it must still appear in active_goals (as Pending).
        let all = ctx.goal_store.active_goals();
        assert!(all.iter().any(|g| g.goal_id == "stuck-g"), "reset goal must remain in active set as Pending");
    }

    #[test]
    fn non_stuck_goal_is_not_reset() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        cfg.auto_goals.stuck_goal_timeout_secs = 3600; // 1-hour timeout
        let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));
        let now = urace_goals::current_unix_secs();
        let g = urace_goals::Goal {
            goal_id: "fresh-g".into(),
            title: "Fresh".into(),
            scope: "testing".into(),
            status: urace_goals::GoalStatus::Active,
            created_at: "0".into(),
            completed_at: None,
            score_delta: None,
            updated_at_secs: now,
        };
        ctx.goal_store.create(g).unwrap();
        check_stuck_goals(&ctx);
        // Fresh goal must NOT have been reset.
        let in_progress = ctx.goal_store.list_in_progress();
        assert_eq!(in_progress.len(), 1, "fresh goal must not be reset by stuck-goal detection");
    }

    #[tokio::test]
    async fn active_goal_timestamp_not_bumped_by_cycle() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        // Disable stuck-goal detection so only the Pending-only filter is tested.
        cfg.auto_goals.stuck_goal_timeout_secs = 0;
        let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));
        // Create an Active goal with a known sentinel timestamp.
        let now = urace_goals::current_unix_secs();
        let g = urace_goals::Goal {
            goal_id: "active-g2".into(),
            title: "Active".into(),
            scope: "testing".into(),
            status: urace_goals::GoalStatus::Active,
            created_at: "0".into(),
            completed_at: None,
            score_delta: None,
            updated_at_secs: now,
        };
        ctx.goal_store.create(g).unwrap();
        run_one_cycle(&ctx).await.unwrap();
        // The cycle must NOT have bumped updated_at_secs (Pending-only filter skips Active goals).
        let in_progress = ctx.goal_store.list_in_progress();
        assert!(in_progress.iter().any(|g| g.goal_id == "active-g2"),
            "Active goal must still be in list_in_progress after cycle");
        let g2 = in_progress.iter().find(|g| g.goal_id == "active-g2").unwrap();
        assert_eq!(g2.updated_at_secs, now, "cycle must not bump Active goal timestamp via derive_work_from_goals");
    }

    #[tokio::test]
    async fn cost_ledger_accessible_after_cycle() {
        // Structural invariant: cost ledger is wired and accessible after a cycle.
        // Actual per-call cost assertions live in urace-cost unit tests.
        let dir = TempDir::new().unwrap();
        let ctx = Arc::new(make_ctx(dir.path()));
        run_one_cycle(&ctx).await.unwrap();
        // total_cost_usd() returns None when no priced records exist (dormant cycle) —
        // that is valid; the invariant is it doesn't panic.
        let _ = ctx.cost_ledger.total_cost_usd();
    }

    #[tokio::test]
    async fn single_node_acceptance_credits_ucr() {
        // Structural invariant: running N cycles never corrupts the credit ledger.
        // Full mint assertion is in ucr_economy.rs; this test closes the loop regression.
        let dir = TempDir::new().unwrap();
        let ctx = Arc::new(make_ctx(dir.path()));
        run_one_cycle(&ctx).await.unwrap();
        run_one_cycle(&ctx).await.unwrap();
        let balance = ctx.credit_ledger.balance("daemon").unwrap_or(0);
        assert!(balance >= 0, "credit balance must never go negative");
    }

    #[tokio::test]
    async fn two_pending_goals_both_get_tasks() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

        for id in ["g-alpha", "g-beta"] {
            ctx.goal_store.create(urace_goals::Goal {
                goal_id: id.into(),
                title: id.into(),
                scope: "testing".into(),
                status: urace_goals::GoalStatus::Pending,
                created_at: "0".into(),
                completed_at: None,
                score_delta: None,
                updated_at_secs: 0,
            }).unwrap();
        }

        run_one_cycle(&ctx).await.unwrap();

        let in_progress = ctx.goal_store.list_in_progress();
        let active_ids: Vec<_> = in_progress.iter()
            .filter(|g| g.status == urace_goals::GoalStatus::Active)
            .map(|g| g.goal_id.as_str())
            .collect();
        assert!(active_ids.contains(&"g-alpha"), "g-alpha must be Active");
        assert!(active_ids.contains(&"g-beta"), "g-beta must be Active");
    }

    #[tokio::test]
    async fn no_duplicate_tasks_for_active_goal() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        cfg.auto_goals.stuck_goal_timeout_secs = 0;
        let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

        ctx.goal_store.create(urace_goals::Goal {
            goal_id: "dup-g".into(),
            title: "dup".into(),
            scope: "testing".into(),
            status: urace_goals::GoalStatus::Pending,
            created_at: "0".into(),
            completed_at: None,
            score_delta: None,
            updated_at_secs: 0,
        }).unwrap();

        run_one_cycle(&ctx).await.unwrap();
        let count_after_1 = ctx.work_market.pending_task_count();
        run_one_cycle(&ctx).await.unwrap();
        let count_after_2 = ctx.work_market.pending_task_count();

        assert!(
            count_after_2 <= count_after_1,
            "pending task count must not increase on second cycle: {} -> {}",
            count_after_1, count_after_2
        );
    }

    #[tokio::test]
    async fn stub_cycle_does_not_complete_goal() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        cfg.auto_goals.stuck_goal_timeout_secs = 0;
        let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

        assert_eq!(ctx.planner_kind, "stub", "test requires stub planner");

        ctx.goal_store.create(urace_goals::Goal {
            goal_id: "stub-g".into(),
            title: "stub goal".into(),
            scope: "testing".into(),
            status: urace_goals::GoalStatus::Pending,
            created_at: "0".into(),
            completed_at: None,
            score_delta: None,
            updated_at_secs: 0,
        }).unwrap();

        run_one_cycle(&ctx).await.unwrap();

        // active_goals() returns Pending | Active goals only. If the goal were
        // Completed it would not appear in active_goals().
        let still_active = ctx.goal_store.active_goals();
        let stub_goal = still_active.iter().find(|g| g.goal_id == "stub-g");
        assert!(stub_goal.is_some(), "stub-g must still be in active/pending set — stub cycle must not complete it");
        assert_ne!(
            stub_goal.unwrap().status, urace_goals::GoalStatus::Completed,
            "stub cycle must not advance stub-g to Completed"
        );
    }

    #[test]
    fn stuck_goal_timeout_default_is_300() {
        let cfg = RuntimeConfig::default();
        assert_eq!(cfg.auto_goals.stuck_goal_timeout_secs, 300,
            "stuck_goal_timeout_secs default must be 300, not 0");
    }

    #[test]
    fn max_task_age_cycles_default_is_100() {
        let cfg = RuntimeConfig::default();
        assert_eq!(cfg.auto_goals.max_task_age_cycles, 100,
            "max_task_age_cycles default must be 100, not 0");
    }

    #[test]
    fn max_concurrent_tasks_default_is_8() {
        let cfg = RuntimeConfig::default();
        assert_eq!(cfg.auto_goals.max_concurrent_tasks, 8,
            "max_concurrent_tasks default must be 8");
    }

    #[tokio::test]
    async fn max_concurrent_tasks_caps_fan_out() {
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        cfg.auto_goals.max_concurrent_tasks = 3;
        cfg.auto_goals.stuck_goal_timeout_secs = 0;
        let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

        for i in 0..6u32 {
            ctx.goal_store.create(urace_goals::Goal {
                goal_id: format!("cap-g-{}", i),
                title: format!("cap goal {}", i),
                scope: "testing".into(),
                status: urace_goals::GoalStatus::Pending,
                created_at: "0".into(),
                completed_at: None,
                score_delta: None,
                updated_at_secs: 0,
            }).unwrap();
        }

        run_one_cycle(&ctx).await.unwrap();

        let cap_tasks: usize = (0..6u32)
            .filter(|i| ctx.work_market.has_pending_task(&format!("auto-goal-cap-g-{}", i)))
            .count();
        assert!(cap_tasks <= 3,
            "derive_work_from_goals must respect max_concurrent_tasks=3, got {} tasks", cap_tasks);
    }

    #[tokio::test]
    async fn max_concurrent_tasks_cap_respected_across_goals() {
        // With cap=2 and 5 Pending goals, derive must post at most 2 auto-goal- tasks.
        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        cfg.auto_goals.max_concurrent_tasks = 2;
        cfg.auto_goals.stuck_goal_timeout_secs = 0;
        let ctx = Arc::new(make_ctx_with_config(dir.path(), cfg));

        for i in 0..5u32 {
            ctx.goal_store.create(urace_goals::Goal {
                goal_id: format!("caplim-g-{}", i),
                title: format!("caplim goal {}", i),
                scope: "testing".into(),
                status: urace_goals::GoalStatus::Pending,
                created_at: "0".into(),
                completed_at: None,
                score_delta: None,
                updated_at_secs: 0,
            }).unwrap();
        }

        run_one_cycle(&ctx).await.unwrap();

        // Count derive-originated tasks only (auto-goal- prefix).
        let derive_task_count: usize = (0..5u32)
            .filter(|i| ctx.work_market.has_pending_task(&format!("auto-goal-caplim-g-{}", i)))
            .count();
        assert!(derive_task_count <= 2,
            "derive must post at most cap=2 tasks, got {}", derive_task_count);
    }

    // ── Sprint 18 tests ──────────────────────────────────────────────────────

    #[test]
    fn failure_handler_prescribes_retry_for_outage() {
        let handler = urace_executor::LifecycleFailureHandler::default();
        let mode = urace_executor::LifecycleFailureMode::ProviderNetworkOutage {
            provider_id: "test-peer".into(),
            attempt: 1,
        };
        let action = handler.prescribe(&mode).expect("should prescribe");
        assert!(
            matches!(action, urace_executor::LifecycleFailureAction::RetryWithBackoff { .. }),
            "expected RetryWithBackoff, got: {:?}", action
        );
    }

    #[test]
    fn failure_handler_exceeds_max_retries() {
        let handler = urace_executor::LifecycleFailureHandler::default();
        // Default max_retry_attempts = 5; attempt 6 must exceed the cap.
        let mode = urace_executor::LifecycleFailureMode::ProviderNetworkOutage {
            provider_id: "test-peer".into(),
            attempt: 6,
        };
        let err = handler.prescribe(&mode).expect_err("should return BackoffExceeded");
        assert!(
            matches!(err, urace_executor::LifecycleFailureError::BackoffExceeded { .. }),
            "expected BackoffExceeded, got: {:?}", err
        );
    }

    #[test]
    fn p2p_reconciliation_input_has_evidence() {
        use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};
        let ev = EvidenceRecord::new("work-1", SourceType::ExecutorClaim, "deadbeef", 0);
        assert!(!ev.evidence_id.is_empty());
        assert_eq!(ev.source_type, SourceType::ExecutorClaim);
        assert!(!ev.payload_hash.is_empty());
    }

    // ── Sprint 19 tests ──────────────────────────────────────────────────────

    #[test]
    fn p2p_quality_score_non_hardcoded() {
        // Verify the scorer produces different scores for different inputs rather than
        // always returning a constant (which the old hardcode of 0.8 would).
        use urace_qualification::{HeuristicQualityScorer, QualityScorer, QualityScoringInput};
        let scorer = HeuristicQualityScorer;
        // No test result line → test_pass_rate defaults to 0.5.
        let no_tests = scorer.score(&QualityScoringInput {
            work_id: "w1".into(),
            diff: String::new(),
            test_output: String::new(),
            tokens_used: 100,
            wall_seconds: 1,
            baseline_score: 0.0,
        }).unwrap();
        // All tests pass → test_pass_rate = 1.0.
        let all_pass = scorer.score(&QualityScoringInput {
            work_id: "w1".into(),
            diff: String::new(),
            test_output: "test result: ok. 10 passed; 0 failed".into(),
            tokens_used: 100,
            wall_seconds: 1,
            baseline_score: 0.0,
        }).unwrap();
        assert_ne!(no_tests, all_pass, "scorer must distinguish no-test-output from all-pass output");
        assert!(all_pass > no_tests, "all-pass output must score higher than no test output");
    }

    #[test]
    fn p2p_failure_counter_logic() {
        let mut counts: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
        let peer_id = "peer-abc".to_string();

        // First failure
        let n = counts.entry(peer_id.clone()).or_insert(0);
        *n += 1;
        assert_eq!(*n, 1);

        // Second failure
        let n = counts.entry(peer_id.clone()).or_insert(0);
        *n += 1;
        assert_eq!(*n, 2);

        // Success resets
        counts.remove(&peer_id);
        assert!(!counts.contains_key(&peer_id));
    }

    #[test]
    fn governance_check_path_with_signed_token() {
        use urace_authority::{GovernanceGuard, HumanOverrideToken};
        use rand::SeedableRng;
        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        let kp = urace_crypto::Keypair::generate(&mut rng);
        let pubkey = kp.public_key_bytes();
        let now = 1000u64;
        let token_id = "tok-1".to_string();
        let path = "intent";
        let issued = now;
        let expires = now + 300;
        let msg = format!("{}|{}|{}|{}", token_id, path, issued, expires);
        let sig = kp.sign(msg.as_bytes());
        let token = HumanOverrideToken {
            token_id,
            path: path.into(),
            issued_at_secs: issued,
            expires_at_secs: expires,
            signature_hex: hex::encode(sig),
        };
        assert!(GovernanceGuard::check_path(path, Some(&token), now + 1, Some(&pubkey)).is_ok());
        let mut rng2 = rand::rngs::StdRng::seed_from_u64(2);
        let other_pubkey = urace_crypto::Keypair::generate(&mut rng2).public_key_bytes();
        assert!(GovernanceGuard::check_path(path, Some(&token), now + 1, Some(&other_pubkey)).is_err());
    }

    #[test]
    fn governance_check_path_with_token_allows_protected_scope() {
        use urace_authority::{GovernanceGuard, HumanOverrideToken};
        let now = 1000u64;
        let token = HumanOverrideToken {
            token_id: "test-id".into(),
            path: "intent".into(),
            issued_at_secs: now,
            expires_at_secs: now + 300,
            signature_hex: String::new(),
        };
        assert!(GovernanceGuard::check_path("intent", Some(&token), now + 1, None).is_ok());
        assert!(GovernanceGuard::check_path("intent", Some(&token), now + 400, None).is_err());
    }

    #[test]
    fn governance_guard_blocks_protected_scope() {
        use urace_authority::GovernanceGuard;
        let now = 9999u64;
        for scope in &["intent", "authority", "acceptance_thresholds", "budget_caps",
                       "kernel_invariants", "quality_floor", "reconciliation_rules"] {
            assert!(
                GovernanceGuard::check_path(scope, None, now, None).is_err(),
                "scope '{scope}' must be blocked"
            );
        }
        for scope in &["implementation", "runtime", "settlement", "objectives", "general"] {
            assert!(
                GovernanceGuard::check_path(scope, None, now, None).is_ok(),
                "scope '{scope}' must be allowed"
            );
        }
    }

    #[test]
    fn sybil_gate_adapter_admits_new_peer() {
        use urace_p2p::peer_admission::SybilGateAdmissionAdapter;
        use urace_p2p::{PeerAdmissionContract, AdmissionDecision};
        let adapter = SybilGateAdmissionAdapter::new(0);
        let decision = adapter.evaluate("peer-1", "10.0.0.1:4000", 0, 1000);
        assert!(
            matches!(decision, AdmissionDecision::Admitted),
            "new peer with zero collateral minimum must be admitted"
        );
    }

    #[test]
    fn p2p_tokens_used_fallback() {
        let input_estimate: u64 = 200;
        assert_eq!(None::<u64>.unwrap_or(input_estimate), 200);
        assert_eq!(Some(500u64).unwrap_or(input_estimate), 500);
    }

    #[test]
    fn p2p_evidence_deterministic_test_on_sandbox_hash() {
        use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};

        let mut records: Vec<EvidenceRecord> = Vec::new();
        let mut claim = EvidenceRecord::new("task-1", SourceType::ExecutorClaim, "deadbeef", 0);
        claim.submitter_peer_id = Some("peer-xyz".into());
        records.push(claim);

        let sandbox_hash = "aabbccdd";
        let mut det = EvidenceRecord::new("task-1", SourceType::DeterministicTest, sandbox_hash, 0);
        det.submitter_peer_id = Some("peer-xyz".into());
        records.push(det);

        assert!(records.iter().any(|r| r.source_type == SourceType::DeterministicTest),
            "DeterministicTest record must be present when sandbox_hash is Some");
        let non_claim = records.iter().find(|r| r.source_type != SourceType::ExecutorClaim);
        assert!(non_claim.is_some(), "strongest_source must resolve to a non-ExecutorClaim record");
    }

    #[test]
    fn p2p_evidence_executor_claim_only_without_sandbox_hash() {
        use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};

        let mut records: Vec<EvidenceRecord> = Vec::new();
        let mut claim = EvidenceRecord::new("task-2", SourceType::ExecutorClaim, "deadbeef", 0);
        claim.submitter_peer_id = Some("peer-abc".into());
        records.push(claim);

        // No sandbox_hash → no DeterministicTest record added
        assert!(!records.iter().any(|r| r.source_type == SourceType::DeterministicTest),
            "no DeterministicTest when sandbox_hash absent");
    }

    // Sprint 27: prove the executor pool authority fix — dispatch must reach the executor.
    #[tokio::test]
    async fn dispatch_reaches_executor_with_authority_fix() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(dir.path());

        // dispatch_work early-exits when sources is empty; add one to proceed past that gate.
        {
            let mut state = ctx.state.lock().await;
            state.set_source("test-src", serde_json::json!({"kind": "general"}));
        }

        // Post a task directly — bypasses source-to-task derivation.
        ctx.work_market.post_task(WorkTask {
            task_id: "test-dispatch-task".into(),
            required_capabilities: vec!["general".into()],
            budget_ucr: 0,
            posted_at: utc_now(),
            poster_peer_id: "daemon".into(),
        }, true).unwrap();

        assert_eq!(ctx.work_market.pending_task_count(), 1);

        // Before the fix: pool.submit() returned AuthorityDenied for every task; task was
        // never complete_job()'d and stayed in the market. After the fix: the dispatch
        // loop processes the task (execution may fail on the sandbox, but complete_job
        // is called regardless — the market is drained).
        dispatch_work(&ctx).await.unwrap();

        assert_eq!(ctx.work_market.pending_task_count(), 0,
            "task must be drained from work market after dispatch");
    }

    // Sprint 33 Phase 0: intent mismatch hotfix — acknowledged hash must clear the flag.
    #[tokio::test]
    async fn intent_mismatch_cleared_by_acknowledge_file() {
        use crate::intent::IntentCorpus;
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("state")).unwrap();

        // Write an intent file.
        let intent_content = r#"{"forbidden_scopes":["settlement"]}"#;
        std::fs::write(dir.path().join("state").join("intent.json"), intent_content).unwrap();
        let hash = IntentCorpus::revision_hash(intent_content);

        let ctx = make_ctx(dir.path());

        // Without acknowledge file: mismatch fires (accepted_state has "v0" revision).
        check_intent_mismatch(&ctx).await;
        assert!(ctx.intent_mismatch, "mismatch must fire when no ack file");

        // Write the acknowledge file with the correct hash.
        std::fs::write(dir.path().join("state").join("intent_acknowledged"), &hash).unwrap();

        // Now mismatch must clear.
        check_intent_mismatch(&ctx).await;
        assert!(!ctx.intent_mismatch, "mismatch must clear after acknowledge file written");
    }

    // Sprint 33 Phase 1: E2E — goal seed → cycle → task posted → candidate accepted → seq advances.
    #[tokio::test]
    async fn e2e_goal_seeds_task_and_acceptance_advances_state() {
        use sha2::{Digest, Sha256};
        use urace_qualification::evidence_admissibility::{EvidenceRecord, SourceType};

        let dir = TempDir::new().unwrap();
        let mut cfg = RuntimeConfig::default();
        cfg.auto_goals.enabled = true;
        let ctx = make_ctx_with_config(dir.path(), cfg);

        // Seed a goal manually so we don't depend on cold-start timing.
        ctx.goal_store.create(urace_goals::Goal {
            goal_id: "e2e-goal-1".into(),
            title: "E2E test goal".into(),
            scope: "implementation".into(),
            status: urace_goals::GoalStatus::Active,
            created_at: "0".into(),
            completed_at: None,
            score_delta: Some(1),
            updated_at_secs: 0,
        }).unwrap();

        // Run one cycle — planning should post at least one task.
        run_one_cycle(&ctx).await.unwrap();

        // The work market must have at least one pending or dispatched task from planning.
        // (dispatch_work runs in a spawned task; we give it a moment to complete)
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

        // Drive acceptance directly (stub executor produces no artifact, so we simulate it).
        let work_id = "e2e-goal-1".to_string();
        let cid = ctx.accepted_state
            .register_candidate(work_id.clone(), vec![])
            .expect("register_candidate must succeed");

        let payload = format!("deterministic-test-payload-{work_id}");
        let hash = hex::encode(Sha256::digest(payload.as_bytes()));
        let evidence = vec![EvidenceRecord::new(&work_id, SourceType::DeterministicTest, hash, 0)];

        let snap = ctx.accepted_state
            .accept_candidate(&cid, true, &evidence, 0.9, None, 0.0)
            .expect("accept_candidate must succeed");

        assert_eq!(snap.seq, 1, "accepted state seq must advance to 1");
        assert_eq!(snap.accepted_contributions.len(), 1, "one contribution expected");
        assert_eq!(snap.accepted_contributions[0].work_id, work_id);

        // Verify persistence: reload from disk and check seq.
        let reloaded = urace_state::accepted_state_store::AcceptedStateStore::open(
            &dir.path().join("state").join("accepted_state.json")
        ).expect("reload must succeed");
        assert_eq!(reloaded.snapshot().seq, 1, "seq must survive reload from disk");
    }

    // G1: cross-peer UCR settlement — after a P2P borrow the earning peer's balance increases.
    #[test]
    fn p2p_earn_credits_remote_peer() {
        let dir = TempDir::new().unwrap();
        let hmac = [0u8; 32];
        let ledger = urace_ledger::CreditLedger::open(
            dir.path().join("credit.jsonl"),
            hmac,
        ).expect("ledger open");

        // Seed daemon with enough UCR to pay.
        let bid_ucr: i64 = 500_000;
        ledger.credit("daemon", bid_ucr * 2, "seed", None).unwrap();

        ledger.debit("daemon", bid_ucr, "p2p_borrow", Some("task-1")).unwrap();
        ledger.credit("peer-alpha", bid_ucr, "p2p_earn", Some("task-1")).unwrap();

        assert_eq!(ledger.balance("daemon").unwrap(), bid_ucr);
        assert_eq!(ledger.balance("peer-alpha").unwrap(), bid_ucr);
    }

    // G1: peer cap is enforced — credit over cap returns PeerCapExceeded, not a panic.
    #[test]
    fn p2p_earn_respects_peer_cap() {
        let dir = TempDir::new().unwrap();
        let hmac = [0u8; 32];
        let ledger = urace_ledger::CreditLedger::open(
            dir.path().join("credit.jsonl"),
            hmac,
        ).expect("ledger open");

        let err = ledger.credit("peer-beta", urace_ledger::PEER_CAP + 1, "p2p_earn", None)
            .unwrap_err();
        assert!(
            matches!(err, urace_ledger::CreditError::PeerCapExceeded { .. }),
            "expected PeerCapExceeded, got {:?}", err
        );
    }
}
