use super::p2p_routing::process_task_inbox;
use super::settlement_trigger::handle_mint_signal;
use super::work_dispatch::dispatch_work;
use super::{
    append_savings_record, recover_stuck_goals, save_status, utc_now, CycleMetrics, LoopContext,
};
use crate::circuit_breaker::BreakerState;
use anyhow::Result;
use std::sync::Arc;
use tracing::{debug, info, warn, Instrument as _};
use urace_audit::{AuditEvent, AuditKind};
use urace_authority::authority::{resolve_with_config, Objective};
use urace_cost::SavingsStack;
use urace_executor::result_cache::ResultCache;
use urace_goals::{AutoGoalEngine, TelemetryEvent};
use urace_upgrade::launcher::{Launcher, EXIT_ONE_RETRY};
use urace_work::implementation_sequence::{Task as PlanTask, TaskStatus};
use urace_work::{PlannerKind, PlanningContext, WorkTask};

pub(super) async fn run_one_cycle(ctx: &Arc<LoopContext>) -> Result<String> {
    // Shutdown sentinel: if `state/shutdown` exists, signal the loop to exit cleanly.
    let sentinel = ctx.root.join("state").join("shutdown");
    if sentinel.exists() {
        info!("shutdown sentinel file found — stopping loop");
        let _ = ctx.event_bcast.send(super::RuntimeEvent::Shutdown);
        let _ = ctx.event_tx.send(super::LoopEvent::Shutdown).await;
        return Ok("shutdown_sentinel".to_string());
    }

    // Daily budget window rollover: archive yesterday's spend and reset the window.
    {
        use std::sync::atomic::Ordering;
        let midnight = super::compute_midnight_utc();
        let current = ctx.today_start_unix.load(Ordering::Relaxed);
        if midnight > current {
            let yesterday_spend = ctx.cost_ledger.total_cost_usd_since(current);
            super::archive_daily_spend(&ctx.root, current, yesterday_spend);
            ctx.today_start_unix.store(midnight, Ordering::Relaxed);
        }
    }

    // Process standalone task inbox before anything else so injected tasks
    // are picked up on this cycle rather than the next.
    process_task_inbox(ctx).await;

    let raw_outcome = poll_sources(ctx).await;
    // Refine outcome: distinguish real-AI cycle from stub-only cycle.
    let outcome = if raw_outcome == "sources_polled" {
        if ctx.planner_kind != "stub" {
            "planned".to_string()
        } else {
            "sources_polled_no_plan".to_string()
        }
    } else {
        raw_outcome
    };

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
    // Skip in stub mode — no AI planning occurred, so no work should be derived.
    if ctx.planner_kind != "stub" {
        derive_work_from_goals(ctx).await;
    }

    // Dispatch work in a separate task (non-blocking invariant)
    let ctx_clone = Arc::clone(ctx);
    let dispatch_span = tracing::info_span!(
        "urace.lifecycle.dispatch",
        "urace.lifecycle_id" = tracing::field::Empty,
        "urace.intent_id" = tracing::field::Empty,
        "urace.operation_id" = tracing::field::Empty,
        "urace.executor_id" = tracing::field::Empty,
        "urace.state_id" = tracing::field::Empty,
    );
    tokio::spawn(
        async move {
            if let Err(e) = dispatch_work(&ctx_clone).await {
                warn!(error = %e, "work dispatch error");
            }
        }
        .instrument(dispatch_span),
    );

    // Improvement step: evaluate metric deltas, close improved goals, suggest new ones.
    run_improvement_step(ctx).await;

    // Stuck-goal recovery: reset any Active goals that haven't progressed in 30 minutes.
    recover_stuck_goals(&ctx.goal_store, &ctx.audit, 1800);

    // Cross-cycle learning: update scope weights from mint outcomes, then persist.
    {
        let weights_path = ctx.root.join("state").join("goal_weights.jsonl");
        let mut learner = ctx.goal_learner.lock();
        learner.learn_from_store(&ctx.goal_store, 20);
        let _ = learner.persist(&weights_path);
    }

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
        status.last_cycle_had_real_plan = ctx.planner_kind != "stub";
        status.total_ucr_issued = ctx.credit_ledger.balance("daemon").unwrap_or(0);
        status.stub_mint_suppressed_total = ctx
            .stub_mint_suppressed_total
            .load(std::sync::atomic::Ordering::Relaxed);
        let snap = ctx.accepted_state.snapshot();
        if let Some(last) = snap.accepted_contributions.last() {
            status.aps_score = last.quality_gate_score;
            status.last_accepted_contribution_id = Some(last.contribution_id.clone());
        }

        // Write live P2P state to status for the CLI (--network flag).
        if let Some(ref svc) = ctx.p2p_service {
            let guard = svc.lock().await;
            let svc_status = guard.status();
            status.p2p_peer_count = svc_status.peer_count;
            status.p2p_bootstrap_connected = svc_status.bootstrap_connected;
            status.p2p_nat_type = svc_status.nat_type.as_ref().map(|n| format!("{n:?}"));
            status.p2p_external_addr = guard.external_addr.map(|a| a.to_string());
            status.p2p_dht_size = guard.dht_size();
            status.p2p_remote_cache_size = guard.remote_asset_cache.len();
            let peers_path = ctx.root.join("state").join("p2p_peers.json");
            let peers_json = serde_json::json!({ "peer_count": svc_status.peer_count, "port": ctx.config.network.port });
            if let Ok(s) = serde_json::to_string_pretty(&peers_json) {
                let _ = std::fs::write(&peers_path, s);
            }
        }

        if let Err(e) = save_status(&status, &ctx.root) {
            warn!(error = %e, "failed to persist loop status");
        }

        let _ = ctx
            .event_bcast
            .send(super::runtime_event::RuntimeEvent::CycleCompleted {
                cycle: status.cycle_count,
                work_queue_len: ctx.work_market.pending_task_count(),
                credit_balance_ucr: status.total_ucr_issued,
                last_cycle_at: status.last_cycle_at.clone().unwrap_or_default(),
            });
    }

    // PR-L1: treasury-level circuit breaker — run once per epoch at the cycle tail.
    run_treasury_breaker(ctx).await;

    // Emit AllGoalsMet when every active goal has a non-negative score_delta.
    // Does not stop the loop — operators control shutdown.
    {
        let active = ctx.goal_store.active_goals();
        if !active.is_empty()
            && active
                .iter()
                .all(|g| g.score_delta.map(|d| d >= 0).unwrap_or(false))
        {
            info!(
                goal_count = active.len(),
                "all active goals have met quality threshold"
            );
            let _ = ctx
                .event_bcast
                .send(super::runtime_event::RuntimeEvent::AllGoalsMet {
                    goal_count: active.len(),
                });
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
/// Emits an `IntentMismatch` audit event and stores `true` into `ctx.intent_mismatch` on divergence.
/// Clears the flag when hashes match (i.e. operator has acknowledged the change).
pub(super) async fn check_intent_mismatch(ctx: &Arc<LoopContext>) {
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

    ctx.intent_mismatch
        .store(mismatch, std::sync::atomic::Ordering::SeqCst);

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
    if ctx
        .intent_mismatch
        .load(std::sync::atomic::Ordering::Acquire)
    {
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
    let goals_json: Vec<serde_json::Value> = tasks
        .iter()
        .map(|t| serde_json::json!({"id": t.id, "title": t.title}))
        .collect();
    let metrics_json = serde_json::json!({});

    // --- Result cache: skip LLM call if identical goals were planned recently ---
    let prompt_key =
        ResultCache::hash_prompt(&serde_json::to_string(&goals_json).unwrap_or_default());
    let cache_hit = ctx
        .result_cache
        .lock()
        .get(&prompt_key)
        .map(|r| r.output.clone());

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
        match ctx.planner.compound_plan_with_intent(
            &goals_json,
            &metrics_json,
            "auto_plan",
            intent_constraint.as_deref(),
        ) {
            Ok(opt) => opt,
            Err(e) => {
                warn!(error = %e, "compound_plan error; skipping cycle");
                None
            }
        }
    } else {
        match ctx.planner.maybe_plan_with_intent(
            &goals_json,
            &metrics_json,
            "auto_plan",
            "planning",
            intent_constraint.as_deref(),
        ) {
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
    let tuner_model = if active_providers
        .iter()
        .any(|p| matches!(p, PlannerKind::Codex))
        && !active_providers
            .iter()
            .any(|p| matches!(p, PlannerKind::Claude))
    {
        "gpt-4o"
    } else {
        "claude-sonnet-4-6"
    };
    // score_delta placeholder 0.5 (neutral) — will be updated when improvement step runs.
    // We record 0.0 cost here; actual cost tracking requires token counts from the API response.
    ctx.auto_tuner
        .record(tuner_model, "planning", 0.5, 0.0, plan_latency_ms);

    // Build SavingsStack for this planning cycle.
    let model_discount = if tuner_model == "gpt-4o-mini" {
        0.80
    } else if tuner_model == "claude-haiku-4-5" {
        0.73
    } else {
        0.0
    };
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
        match ctx
            .auto_planner
            .maybe_plan(tasks.clone(), &PlanningContext::default())
        {
            Some(r) => r.ok(),
            None => {
                // Stub interval not elapsed; use last plan or skip.
                ctx.auto_planner.last_plan()
            }
        }
    } else {
        match ctx
            .auto_planner
            .maybe_plan(tasks, &PlanningContext::default())
        {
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
                let scope = t
                    .required_capabilities
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "general".into());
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
                economy_scope: urace_types::EconomyScope::default(),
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
                        .create(true)
                        .append(true)
                        .open(&quarantine_path)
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

    let stale: Vec<String> = ctx
        .work_market
        .list_active()
        .into_iter()
        .filter(|t| {
            t.posted_at
                .parse::<u64>()
                .map(|ts| ts < cutoff_secs)
                .unwrap_or(false)
        })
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
pub(super) fn check_stuck_goals(ctx: &Arc<LoopContext>) {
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
    let mut goals: Vec<_> = ctx
        .goal_store
        .active_goals()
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
    let already_derived: usize = goals
        .iter()
        .filter(|g| {
            ctx.work_market
                .has_pending_task(&format!("auto-goal-{}", g.goal_id))
        })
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
            economy_scope: urace_types::EconomyScope::default(),
        };
        if ctx.work_market.post_task(task, true).is_ok() {
            let _ = ctx.goal_store.mark_active(&goal.goal_id);
            debug!(goal_id = %goal.goal_id, "derived work item from goal (fallback path)");
        }
    }
}

/// PR-L1: build an `EpochFlowSample` from daemon balance deltas and drive the treasury breaker.
///
/// Called once per cycle at the cycle tail. On trip, hands the signal to
/// `EmergencyDispatcher::on_breaker_trip`, which creates an auto `FreezeMinting` proposal
/// and flips `ctx.mint_frozen` once the proposal's pause hook fires.
async fn run_treasury_breaker(ctx: &Arc<LoopContext>) {
    use std::sync::atomic::Ordering;
    use urace_economics::treasury_breaker::EpochFlowSample;

    // TODO(PR-L4): replace `cycle_count` with the Bitcoin-anchored epoch counter.
    let epoch = ctx.status.lock().await.cycle_count;
    let current_balance = ctx.credit_ledger.balance("daemon").unwrap_or(0);
    let prev_balance = ctx
        .prev_balance_for_breaker
        .swap(current_balance, Ordering::AcqRel);
    let net_flow = current_balance.saturating_sub(prev_balance);

    // Encode `net_flow` into the sample's unsigned fields (positive → deposits, negative → redemptions).
    let (deposits, redemptions) = if net_flow >= 0 {
        (net_flow as u64, 0_u64)
    } else {
        (0_u64, net_flow.unsigned_abs())
    };
    let sample = EpochFlowSample {
        epoch,
        deposits_units: deposits,
        borrow_fees_units: 0,
        settlement_fees_units: 0,
        redemptions_units: redemptions,
        subsidies_units: 0,
        payouts_units: 0,
    };

    // TODO(PR-L2): replace with the on-chain reserve oracle once wired. 1.1 keeps the breaker
    // out of the ratio-floor trip path so flow-based trips drive the signal.
    let reserve_ratio = 1.1_f64;

    let tripped = ctx
        .treasury_breaker
        .lock()
        .record_epoch(sample, reserve_ratio);
    if tripped {
        let proposal_id = ctx
            .emergency_dispatcher
            .lock()
            .on_breaker_trip("treasury-ratio", epoch);
        warn!(
            epoch,
            proposal_id = %proposal_id,
            "treasury breaker tripped — auto FreezeMinting proposal emitted"
        );
        let evt = AuditEvent::new(
            AuditKind::Custom("treasury_breaker_tripped".into()),
            "daemon",
            serde_json::json!({
                "epoch": epoch,
                "proposal_id": proposal_id,
                "net_flow_ucr_units": net_flow,
                "reserve_ratio": reserve_ratio,
            }),
        );
        if let Err(e) = ctx.audit.record(evt) {
            warn!(error = %e, "audit record error for treasury breaker trip");
        }
    }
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

// ── Improvement cycle ─────────────────────────────────────────────────────────

/// Qualified Product Improvement Cycle (QPIC): the feedback closure that makes
/// URACE's loop governance-gated rather than a plain autonomous loop.
///
/// Each call:
/// 1. Snapshots observable metrics (sources, failed syncs, pending work).
/// 2. Compares with the previous cycle's metrics to compute score deltas.
/// 3. Completes active goals whose metrics improved (score_delta > 0 → EconomicEntitlement).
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
                        if signal.mint_entitlement.is_some() {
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
                        // TODO: wire AutoApprover::evaluate here — pass policy from ctx.config,
                        // signal.score_delta, evidence_grade, attesting_peer_ids.len(), and
                        // signal.amount as entitlement_amount_ucr; block mint on RequiresManualReview.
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
            debug!(
                "auto-goal creation not authorized: {:?}",
                resolution.outcome
            );
            return;
        }
    }

    // Two-phase upgrade: when "runtime" or "rebootstrap" goals are authorized,
    // validate the current binary via the Launcher before accepting the upgrade.
    // This is the §62z-gated self-evolution path (NECESSARY_ONLY policy).
    {
        let runtime_goal = suggestions
            .iter()
            .any(|g| matches!(g.scope.as_str(), "runtime" | "rebootstrap"));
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
    let completed_goals = ctx
        .goal_store
        .goals_by_status(urace_goals::GoalStatus::Completed)
        .len();
    let active_goals = ctx.goal_store.active_goals().len();
    CycleMetrics {
        sources_count,
        failed_syncs,
        pending_work,
        completed_goals,
        active_goals,
    }
}

/// Compute the score delta for a goal given consecutive metric snapshots.
///
/// Returns `Some(delta)` only when the relevant metric strictly improved.
pub(super) fn goal_score_delta(
    scope: &str,
    title: &str,
    prev: &CycleMetrics,
    cur: &CycleMetrics,
) -> Option<i64> {
    match scope {
        "sources" if title.contains("failed") => {
            let d = prev.failed_syncs as i64 - cur.failed_syncs as i64;
            if d > 0 {
                Some(d)
            } else {
                None
            }
        }
        "sources" => {
            // "Configure at least one data source" goal
            let d = cur.sources_count as i64 - prev.sources_count as i64;
            if d > 0 {
                Some(d)
            } else {
                None
            }
        }
        "work_market" => {
            let d = prev.pending_work as i64 - cur.pending_work as i64;
            if d > 0 {
                Some(d)
            } else {
                None
            }
        }
        "testing" => {
            let d = prev.active_goals as i64 - cur.active_goals as i64;
            if d > 0 {
                Some(d)
            } else {
                None
            }
        }
        "runtime" | "rebootstrap" => {
            let d = cur.completed_goals as i64 - prev.completed_goals as i64;
            if d > 0 {
                Some(d)
            } else {
                None
            }
        }
        // Custom operator-defined target_metric scopes: any decrease in pending_work
        // is treated as progress. Latency and other custom metrics map to this path.
        _ => {
            let d = prev.pending_work as i64 - cur.pending_work as i64;
            if d > 0 {
                Some(d)
            } else {
                None
            }
        }
    }
}
