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

use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::interval;
use tracing::{debug, error, info, warn, Instrument as _};
use urace_audit::{AuditEvent, AuditKind, AuditLedger};
use urace_cost::SavingsStack;
use urace_goals::GoalStore;
use urace_upgrade::launcher::{EXIT_ONE_RETRY, EXIT_REVALIDATE};
use urace_work::WorkTask;
// Re-exported for tests in this module that use `use super::*`.
#[allow(unused_imports)]
use crate::config::RuntimeConfig;
#[allow(unused_imports)]
use crate::state::RuntimeState;

mod cycle;
pub mod mint_pause_hook;
mod openhands_dispatch;
pub mod oracles;
mod p2p_dispatch;
mod p2p_routing;
pub mod panic_shield;
pub mod runtime_event;
mod settlement_trigger;
pub mod unattended_loop;
mod work_dispatch;
use cycle::{check_intent_mismatch, check_stuck_goals, goal_score_delta, run_one_cycle};
pub use oracles::{
    ConstantPoolBalanceOracle, NoopPaymentProofVerifier, PaymentProofVerifier, PoolBalanceOracle,
};
use runtime_event::RuntimeEvent;
use settlement_trigger::handle_mint_signal;
pub use unattended_loop::{
    AlwaysEpochZero, AuthorityResolver, CapabilityDetector, CapabilityGap, EpochSource,
    UnattendedLoop, UnattendedLoopConfig,
};
use work_dispatch::dispatch_work;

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
    /// Number of goals in Completed status this cycle.
    pub completed_goals: usize,
    /// Number of goals in Active status this cycle.
    pub active_goals: usize,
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
    /// True when the last cycle produced a real AI plan (not stub).
    #[serde(default)]
    pub last_cycle_had_real_plan: bool,
    /// Number of P2P peers currently visible in the routing table.
    #[serde(default)]
    pub p2p_peer_count: usize,
    /// NAT type detected at last startup, e.g. "Open", "FullCone", "Symmetric".
    #[serde(default)]
    pub p2p_nat_type: Option<String>,
    /// External address discovered via STUN, e.g. "1.2.3.4:7301".
    #[serde(default)]
    pub p2p_external_addr: Option<String>,
    /// Number of entries in the Kademlia DHT routing table.
    #[serde(default)]
    pub p2p_dht_size: usize,
    /// Number of entries in the remote gossip-cache (capability → peer asset).
    #[serde(default)]
    pub p2p_remote_cache_size: usize,
    /// Whether at least one bootstrap peer is reachable.
    #[serde(default)]
    pub p2p_bootstrap_connected: bool,
}

/// Persistent path for the loop status file.
pub fn status_path(root: &Path) -> PathBuf {
    root.join("state.json")
}

/// Path of the per-cycle heartbeat file (`state/heartbeat`).
pub fn heartbeat_path(root: &Path) -> PathBuf {
    root.join("state").join("heartbeat")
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

mod loop_context;
pub use loop_context::derive_journal_key;
pub use loop_context::LoopContext;
pub(crate) use loop_context::{
    archive_daily_spend, compute_midnight_utc, derive_peer_id, sanitise_goal_id,
};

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

    // 21-D: start health server.
    {
        let health_state = Arc::new(std::sync::Mutex::new(
            crate::health_server::HealthState::new(),
        ));
        crate::health_server::start_health_server(health_state, 9090);
    }

    // F6: start P2P service if enabled.
    if let Some(ref svc) = ctx.p2p_service {
        let state_dir = ctx.root.join("state");
        let mut guard = svc.lock().await;

        // 18-D warm-start: load persisted P2P state before starting the service.
        {
            let rep_path = state_dir.join("reputation.json");
            match urace_state::reputation_categories::ReputationStore::load(&rep_path) {
                Ok(store) if !store.is_empty() => {
                    info!("[warm-start] Loaded reputation store");
                    // The runtime loop does not hold a mutable reputation handle here;
                    // the loaded store is used by callers who construct ReputationStore
                    // from this same path. The warm-start logging confirms the file exists.
                    let _ = store;
                }
                Ok(_) => {
                    info!("[warm-start] No prior state found — cold start");
                }
                Err(e) => {
                    info!(error = %e, "[warm-start] No prior state found — cold start");
                }
            }

            let rt_path = state_dir.join("routing_table.json");
            if rt_path.exists() {
                if let Ok(raw) = std::fs::read_to_string(&rt_path) {
                    if let Ok(peers) = serde_json::from_str::<Vec<serde_json::Value>>(&raw) {
                        let n = peers.len();
                        info!(peers = n, "[warm-start] Loaded routing table with N peers");
                    }
                }
            }

            let ab_path = state_dir.join("address_book.json");
            if ab_path.exists() {
                if let Ok(raw) = std::fs::read_to_string(&ab_path) {
                    if let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(&raw) {
                        let n = entries.len();
                        info!(
                            entries = n,
                            "[warm-start] Loaded address book with N entries"
                        );
                    }
                }
            }

            // Wire state_dir into the service so start_async can load the persisted tables.
            guard.state_dir = Some(state_dir.clone());
        }

        if let Err(e) = guard.start_async().await {
            warn!(error = %e, "P2P service failed to start; running local-only");
        }
        drop(guard);
    }

    info!(interval_secs, "runtime loop starting");
    info!(
        exit_revalidate = EXIT_REVALIDATE,
        exit_one_retry = EXIT_ONE_RETRY,
        "two-phase upgrade active: exit {} = re-validate candidate, exit {} = retry",
        EXIT_REVALIDATE,
        EXIT_ONE_RETRY,
    );

    let max_cycles = ctx.config.runtime_workflow.max_cycles;
    let mut cycles_run: u64 = 0;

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
                let _cycle_start = std::time::Instant::now();
                match run_one_cycle(&ctx).instrument(run_span).await {
                    Ok(outcome) => {
                        ctx.last_cycle_duration_ms.store(
                            _cycle_start.elapsed().as_millis() as u64,
                            std::sync::atomic::Ordering::Relaxed,
                        );
                        debug!(outcome = %outcome, "cycle complete");
                        cycles_run += 1;
                        // 21-E: update Prometheus gauges.
                        crate::metrics::CYCLE_NUMBER.set(cycles_run as f64);
                        if let Some(ref svc) = ctx.p2p_service {
                            if let Ok(guard) = svc.try_lock() {
                                crate::metrics::ACTIVE_PEERS.set(guard.peer_count() as f64);
                            }
                        }
                        if outcome == "shutdown_sentinel" {
                            break;
                        }
                        if max_cycles > 0 && cycles_run >= max_cycles {
                            info!(cycles_run, "max_cycles reached — stopping loop");
                            break;
                        }
                    }
                    Err(e) => {
                        error!(error = %e, "cycle error");
                    }
                }
                let now_ns = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let _ = std::fs::write(heartbeat_path(&ctx.root), now_ns.to_string());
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
                        let _triggered_start = std::time::Instant::now();
                        match run_one_cycle(&ctx).instrument(run_span).await {
                            Ok(outcome) => {
                                ctx.last_cycle_duration_ms.store(
                                    _triggered_start.elapsed().as_millis() as u64,
                                    std::sync::atomic::Ordering::Relaxed,
                                );
                                debug!(outcome = %outcome, "triggered cycle complete");
                                if outcome == "shutdown_sentinel" {
                                    break;
                                }
                            }
                            Err(e) => error!(error = %e, "triggered cycle error"),
                        }
                        let now_ns = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos();
                        let _ = std::fs::write(heartbeat_path(&ctx.root), now_ns.to_string());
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

/// Fetch AGENTS.md from sources-lib MCP for a given source_id.
/// Returns empty string on any failure (non-blocking best-effort).
pub(crate) async fn fetch_agents_md(source_id: &str, sources_url: &str) -> String {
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
pub(crate) async fn attempt_single_node_acceptance(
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

    let evidence = EvidenceRecord::new(
        work_id,
        SourceType::DeterministicTest,
        result_hash,
        issued_at,
    );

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

// ── Mint signal helpers ───────────────────────────────────────────────────────

/// F3: if `task_id` has a `"goal-"` prefix, complete the matching goal and handle any mint.
///
/// `real_work` must be `true` only when the task was executed by a live LLM provider
/// (Claude or Codex). Stub-planner completions do not earn UCR to prevent zero-cost
/// token accumulation (abuse vector: fake-work mint via stub executor).
pub(crate) async fn advance_goal_from_task(ctx: &Arc<LoopContext>, task_id: &str, real_work: bool) {
    // Handle both prefixes: "goal-" (run_auto_plan) and "auto-goal-" (derive_work_from_goals).
    let goal_id_opt = task_id
        .strip_prefix("auto-goal-")
        .or_else(|| task_id.strip_prefix("goal-"));
    if let Some(goal_id) = goal_id_opt {
        if !real_work {
            ctx.stub_mint_suppressed_total
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            warn!(
                goal_id = %goal_id,
                "stub planner active — mint suppressed (no real AI work performed)"
            );
            return;
        }
        match ctx.goal_store.complete_with_executor(goal_id, 1, "daemon") {
            Ok(signal) => handle_mint_signal(ctx, signal, goal_id).await,
            Err(urace_goals::GoalError::InvalidTransition { .. }) => {
                warn!(goal_id = %goal_id, "advance_goal_from_task: InvalidTransition — goal not in Active state");
            }
            Err(e) => debug!(error = %e, goal_id = %goal_id, "goal completion skipped"),
        }
    }
}

/// Append a `SavingsStack` record to `state/savings_history.jsonl` atomically.
///
/// Errors are logged at warn level and do not propagate — savings tracking is
/// observability, not correctness.
pub(crate) async fn append_savings_record(ctx: &Arc<LoopContext>, savings: &SavingsStack) {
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
        // PR-J: peg-aware accounting fields (all optional for backwards compat)
        "borrow_price_ucr": savings.borrow_price_ucr,
        "executor_cost_ref_ucr": savings.executor_cost_ref_ucr,
        "peg_rate_snapshot": savings.peg_rate_snapshot,
        "real_money_saved_sats": savings.compute_real_money_saved_sats(),
        "savings_vs_executor_pct": savings.savings_vs_executor_pct(),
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
pub fn recover_stuck_goals(goal_store: &GoalStore, audit: &AuditLedger, timeout_secs: u64) {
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

pub(crate) fn utc_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Minimal ISO-8601 without external time crate dependency
    format!("{secs}")
}

#[cfg(test)]
#[path = "runtime_loop_tests.rs"]
mod tests;
