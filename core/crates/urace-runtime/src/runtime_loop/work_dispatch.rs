use super::openhands_dispatch;
use super::{
    advance_goal_from_task, append_savings_record, attempt_single_node_acceptance, fetch_agents_md,
    utc_now, LoopContext,
};
use anyhow::Result;
use std::collections::HashMap;
use std::str::FromStr as _;
use std::sync::Arc;
use tracing::{debug, error, warn, Instrument as _};
use urace_audit::{AuditEvent, AuditKind};
use urace_authority::authority::{resolve_with_config, Objective};
use urace_authority::GovernanceGuard;
use urace_cost::{DirectCallBaseline, SavingsStack};
use urace_executor::{
    validate_task_spec, ExecutionRequest, ExecutorClass, LifecycleFailureAction,
    LifecycleFailureError, LifecycleFailureMode, ResourceLimits,
};
use urace_goals::TelemetryEvent;
use urace_qualification::{QualityScorer, QualityScoringInput};
use urace_types::{AuthorityOutcome, BoundedWorkRequestBuilder, ExecutorAdapter};
use urace_work::{WorkBid, WorkTask};

pub(crate) async fn dispatch_work(ctx: &Arc<LoopContext>) -> Result<()> {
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

    // Global USD budget ceiling — checked before any per-task work.
    let global_ceiling = ctx.config.resources.max_total_usd;
    if global_ceiling > 0.0 {
        let today_start = ctx
            .today_start_unix
            .load(std::sync::atomic::Ordering::Relaxed);
        let total_spent = ctx.cost_ledger.total_cost_usd_since(today_start);
        if total_spent >= global_ceiling {
            warn!(
                spent = total_spent,
                ceiling = global_ceiling,
                "global USD budget ceiling reached — skipping all work dispatch this cycle"
            );
            let _ = ctx
                .event_bcast
                .send(super::runtime_event::RuntimeEvent::BudgetExhausted {
                    spent_usd: total_spent,
                    ceiling_usd: global_ceiling,
                });
            return Ok(());
        }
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
        let context_prefix = if agents_md.is_empty() {
            None
        } else {
            Some(agents_md)
        };

        let task = WorkTask {
            task_id: format!("sync-{source_id}"),
            required_capabilities: vec![kind.to_string()],
            budget_ucr: 0,
            posted_at: utc_now(),
            poster_peer_id: "daemon".into(),
            economy_scope: urace_types::EconomyScope::default(),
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
        std::fs::read_to_string(&token_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
    };

    // Load budget caps and dispatch counts for per-scope enforcement.
    let budget_caps: HashMap<String, u64> = {
        let caps_path = ctx.root.join("state").join("budget_caps.json");
        std::fs::read_to_string(&caps_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    };
    // USD-denominated caps: scope → maximum cumulative USD spend (f64).
    let budget_usd_caps: HashMap<String, f64> = {
        let caps_path = ctx.root.join("state").join("budget_usd_caps.json");
        std::fs::read_to_string(&caps_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    };
    let dispatch_counts_path = ctx.root.join("state").join("dispatch_counts.json");
    let mut dispatch_counts: HashMap<String, u64> = std::fs::read_to_string(&dispatch_counts_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    // Drain the work market and route each task — P2P when available, local otherwise.
    let pending = ctx.work_market.list_active();
    for task in pending {
        let capability = task
            .required_capabilities
            .first()
            .cloned()
            .unwrap_or_else(|| "general".into());
        let mut task_extra = serde_json::Map::new();
        task_extra.insert(
            "goal_id".into(),
            serde_json::Value::String(
                task.task_id
                    .strip_prefix("goal-")
                    .unwrap_or(&task.task_id)
                    .to_string(),
            ),
        );
        task_extra.insert(
            "task_id".into(),
            serde_json::Value::String(task.task_id.clone()),
        );
        task_extra.insert(
            "scope".into(),
            serde_json::Value::String(capability.clone()),
        );
        task_extra.insert(
            "title".into(),
            serde_json::Value::String(task.task_id.clone()),
        );
        task_extra.insert(
            "description".into(),
            serde_json::Value::String(task.task_id.clone()),
        );
        let task_spec = urace_executor::routing::TaskSpec {
            capability: capability.clone(),
            context_tokens: None,
            version_hint: None,
            sla_ms: None,
            extra: task_extra.into_iter().collect(),
        };
        if let Err(err) = validate_task_spec(&task_spec, ExecutorClass::AIAgent) {
            warn!(task_id = %task.task_id, error = %err, "executor input schema validation rejected task");
            continue;
        }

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
        let baseline = DirectCallBaseline::new();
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
            let _ = ctx
                .event_bcast
                .send(super::runtime_event::RuntimeEvent::AuthorityDenied {
                    scope: capability.clone(),
                    task_id: task.task_id.clone(),
                    gate: e.to_string(),
                });
            if let Ok(LifecycleFailureAction::BlockAndQuarantine { work_id, .. }) =
                ctx.failure_handler.prescribe(&mode)
            {
                warn!(task_id = %task.task_id, capability = %capability, error = %e,
                      "task targets protected governance path — quarantined; \
                       run `urace work clear-quarantine {}` to unblock", task.task_id);
                let entry = serde_json::json!({
                    "work_id": work_id,
                    "timestamp_secs": now_dispatch_secs,
                    "reason": "policy_scope_violation",
                    "detail": e.to_string(),
                });
                let quarantine_path = ctx.root.join("state").join("quarantine_log.jsonl");
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&quarantine_path)
                {
                    use std::io::Write;
                    let _ = writeln!(f, "{}", entry);
                }
                // Reject the associated goal if task is goal-prefixed.
                if let Some(goal_id) = task
                    .task_id
                    .strip_prefix("goal-")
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
            let spent = ctx
                .cost_ledger
                .total_cost_usd_for_scope(&capability)
                .unwrap_or(0.0);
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

        // Step 0: local asset cache lookup — serve from registry before hitting any executor.
        if let Some(ref registry) = ctx.asset_registry {
            let cached = registry.find_by_capability_fresh(&capability, 86400.0);
            if !cached.is_empty() {
                let savings = SavingsStack::cache_hit();
                append_savings_record(ctx, &savings).await;
                ctx.cost_ledger.record_call_with_baseline(
                    "asset_cache",
                    "none",
                    &task.task_id,
                    "daemon",
                    0,
                    0,
                    0,
                    0,
                    0.0,
                    direct_usd,
                    Some(&capability),
                );
                let _ = ctx
                    .event_bcast
                    .send(super::runtime_event::RuntimeEvent::CacheHit {
                        task_id: task.task_id.clone(),
                        asset_id: cached[0].feature_id.clone(),
                    });
                advance_goal_from_task(ctx, &task.task_id, true).await;
                ctx.work_market.complete_job();
                continue;
            }
        }

        // Step 0b + F7/F8: remote gossip-cache lookup and P2P bid routing.
        if super::p2p_dispatch::try_remote_cache_hit(ctx, &task, &capability, direct_usd)
            .await
            .is_some()
        {
            continue;
        }
        if super::p2p_dispatch::try_p2p_route(
            ctx,
            &task,
            &capability,
            input_tokens,
            direct_usd,
            &code,
        )
        .await
        .is_some()
        {
            continue;
        }
        // OpenHands path: when adapter is configured, dispatch via OpenHands instead of local pool.
        if ctx.openhands_adapter.is_some() {
            openhands_dispatch::dispatch_via_openhands(
                ctx,
                &task,
                &capability,
                &code,
                input_tokens,
                direct_usd,
            )
            .await;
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
            economy_scope: urace_types::EconomyScope::default(),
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

        let local_reservation_id = ctx
            .budget_store
            .reserve(
                task.task_id.clone(),
                input_tokens,
                rust_decimal::Decimal::from_str(&format!("{:.6}", direct_usd * 1.5))
                    .unwrap_or(rust_decimal::Decimal::new(1, 0)),
                120,
            )
            .unwrap_or_else(|_| "no-reservation".into());

        // G2: record local execution attempt in savings history (before submit — routing is local).
        {
            let savings = SavingsStack::local_only(0.0, 0.0);
            append_savings_record(ctx, &savings).await;
        }
        // F1+F2: record cost with real token counts and direct baseline.
        ctx.cost_ledger.record_call_with_baseline(
            "local",
            "claude-sonnet-4-6",
            &task.task_id,
            "daemon",
            input_tokens,
            0,
            0,
            0,
            0.0,
            direct_usd,
            Some(&capability),
        );

        let _ = ctx
            .event_bcast
            .send(super::runtime_event::RuntimeEvent::TaskQueued {
                task_id: task.task_id.clone(),
                capability: capability.clone(),
            });

        // Sprint 227: write in-flight checkpoint before execution so a crash is detectable on restart.
        let in_flight_path = ctx.root.join("state").join("cycle_in_flight.json");
        {
            let now_ckpt = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let ckpt = serde_json::json!({
                "work_id": task.task_id,
                "capability": capability,
                "started_secs": now_ckpt,
            });
            let _ = std::fs::write(&in_flight_path, ckpt.to_string().as_bytes());
        }

        let exec_start = std::time::Instant::now();
        let exec_result = {
            match ctx.executor_pool.lock() {
                Ok(pool) => pool.submit(request),
                Err(_) => {
                    let _ = std::fs::remove_file(&in_flight_path);
                    ctx.work_market.complete_job();
                    continue;
                }
            }
        };
        let duration_ms = exec_start.elapsed().as_millis() as f64;

        // Sprint 227: delete in-flight checkpoint — task completed (success or error).
        let _ = std::fs::remove_file(&in_flight_path);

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

                // Regression detection: if this task was previously accepted with a higher
                // score, skip acceptance and mint rather than regressing quality.
                let baseline_score = ctx
                    .accepted_state
                    .snapshot()
                    .accepted_contributions
                    .iter()
                    .rev()
                    .find(|c| c.work_id == task.task_id)
                    .map(|c| c.quality_gate_score)
                    .unwrap_or(0.0);
                if result.success && quality_score < baseline_score - 0.05 {
                    warn!(
                        task_id = %task.task_id,
                        quality_score,
                        baseline_score,
                        "regression detected: quality below previous accepted score — skipping acceptance"
                    );
                    let _ = ctx.event_bcast.send(
                        super::runtime_event::RuntimeEvent::RegressionDetected {
                            task_id: task.task_id.clone(),
                            previous_score: baseline_score,
                            current_score: quality_score,
                        },
                    );
                    let evt = AuditEvent::new(
                        AuditKind::WorkFailed,
                        "daemon",
                        serde_json::json!({
                            "work_id": task.task_id,
                            "reason": "regression",
                            "previous_score": baseline_score,
                            "current_score": quality_score,
                        }),
                    );
                    let _ = ctx.audit.record(evt);
                    ctx.work_market.complete_job();
                    continue;
                }

                let local_result_hash = {
                    use sha2::{Digest, Sha256};
                    format!(
                        "{:x}",
                        Sha256::digest(result.output.as_deref().unwrap_or("").as_bytes())
                    )
                };
                let local_quality_threshold = ctx.config.auto_goals.quality_threshold;
                if result.success && quality_score >= local_quality_threshold {
                    use urace_governance::{ReconciliationInput, ReconciliationVerdict};
                    use urace_qualification::evidence_admissibility::{
                        EvidenceRecord, SourceType as EvidSrc,
                    };
                    let now_secs_recon = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let accepted_snap = ctx.accepted_state.snapshot();
                    let recon_input = ReconciliationInput {
                        work_id: task.task_id.clone(),
                        baseline_commit_hash: accepted_snap.baseline_commit_hash.clone(),
                        authority_grant_id: "daemon-local".to_string(),
                        authority_grant_expires_secs: u64::MAX,
                        artifact_hash: local_result_hash.clone(),
                        evidence_records: vec![EvidenceRecord::new(
                            &task.task_id,
                            EvidSrc::DeterministicTest,
                            &local_result_hash,
                            now_secs_recon,
                        )],
                        active_intent_revision: accepted_snap.active_intent_revision.clone(),
                        claimed_intent_revision: accepted_snap.active_intent_revision.clone(),
                        reserved_budget_usd: rust_decimal::Decimal::new(999_999, 0),
                        actual_cost_usd: rust_decimal::Decimal::ZERO,
                        quality_score,
                    };
                    let recon_passed = match ctx.reconciliation_gateway.reconcile_local(
                        &recon_input,
                        &accepted_snap,
                        now_secs_recon,
                    ) {
                        Ok(ReconciliationVerdict::Accepted) => true,
                        Ok(ReconciliationVerdict::Rejected {
                            ref stage,
                            ref reason,
                        }) => {
                            warn!(task_id = %task.task_id, ?stage, %reason,
                                "local result rejected by reconciliation — skipping acceptance");
                            let _ = ctx.audit.record(AuditEvent::new(
                                AuditKind::WorkFailed,
                                "daemon",
                                serde_json::json!({"work_id": task.task_id, "reason": "reconciliation_rejected",
                                    "stage": format!("{stage:?}"), "detail": reason}),
                            ));
                            false
                        }
                        Err(e) => {
                            warn!(error = %e, task_id = %task.task_id, "local reconciliation error");
                            false
                        }
                    };
                    if recon_passed {
                        if let Ok(cid) = ctx.accepted_state.register_candidate(
                            task.task_id.clone(),
                            vec![format!("local-{}", task.task_id)],
                        ) {
                            attempt_single_node_acceptance(
                                ctx,
                                &task.task_id,
                                &cid,
                                quality_score,
                                &local_result_hash,
                            )
                            .await;
                            // Wave 9 (ECO-SPEC-1): issue entitlement for this accepted contribution.
                            {
                                let score_delta = ((quality_score - baseline_score)
                                    * urace_ledger::credit_ledger::UNIT as f64)
                                    as i64;
                                if let Some(ent) = ctx.acceptance_reward_engine.compute_entitlement(
                                    "daemon",
                                    score_delta,
                                    &task.task_id,
                                    0,
                                    "work_dispatch",
                                ) {
                                    tracing::info!(
                                        entitlement_id = %ent.entitlement_id,
                                        amount = ent.amount_units,
                                        "entitlement issued"
                                    );
                                }
                            }
                            // Sprint 229: attach evidence to goal; Sprint 231: emit provenance audit event.
                            let ev_ids = vec![format!("ev-local-{}", &local_result_hash[..8])];
                            if let Some(gid) = task
                                .task_id
                                .strip_prefix("auto-goal-")
                                .or_else(|| task.task_id.strip_prefix("goal-"))
                            {
                                let _ = ctx.goal_store.set_evidence_records(gid, ev_ids.clone());
                            }
                            let _ = ctx.audit.record(AuditEvent::new(
                                AuditKind::GoalAcceptedByEvidence,
                                "daemon",
                                serde_json::json!({
                                    "goal_id": task.task_id,
                                    "evidence_record_ids": ev_ids,
                                    "accepted_state_contribution_id": cid,
                                    "quality_score": quality_score,
                                }),
                            ));
                            // Sprint 235: record ROI entry per accepted contribution.
                            let roi_cost = ctx
                                .cost_ledger
                                .records()
                                .last()
                                .and_then(|r| r.cost_usd)
                                .unwrap_or(direct_usd);
                            let roi_entry = urace_ledger::RoiEntry::new(
                                &cid,
                                &task.task_id,
                                roi_cost,
                                quality_score,
                            );
                            let _ = ctx.roi_ledger.record_contribution(&roi_entry);
                        }
                    }
                } else if result.success && quality_score < local_quality_threshold {
                    requeue_goal_below_threshold(
                        ctx,
                        &task.task_id,
                        quality_score,
                        local_quality_threshold,
                    )
                    .await;
                }
                // Mine executor output for improvement hints → low-priority goals.
                // Also feed failure detector: success resets scope count, failure may escalate.
                {
                    let scope = task
                        .required_capabilities
                        .first()
                        .map(|s| s.as_str())
                        .unwrap_or("general");
                    if result.success {
                        ctx.failure_detector.record_success(scope);
                        if let Some(output) = &result.output {
                            let hints = urace_goals::OutcomeMiner::mine(output);
                            if !hints.is_empty() {
                                urace_goals::AutoGoalEngine::new()
                                    .suggest_from_outcomes(&hints, &ctx.goal_store);
                            }
                        }
                    } else {
                        if let Some(suggestion) = ctx.failure_detector.record_failure(scope) {
                            urace_goals::AutoGoalEngine::new()
                                .suggest_from_outcomes(&[suggestion], &ctx.goal_store);
                        }
                    }
                }

                // F3: advance goal if task_id is goal-prefixed.
                // Only advance when quality meets threshold; stub planner and below-threshold
                // results do not qualify (fake-work mint gate — Phase 1.1 + Sprint 58).
                if result.success && quality_score >= local_quality_threshold {
                    let real_work = ctx.planner_kind != "stub";
                    // Guard: if the goal is still Pending, activate it before attempting complete.
                    // derive_work_from_goals posts tasks before activating goals; mark_active here
                    // prevents InvalidTransition in advance_goal_from_task.
                    if let Some(gid) = task
                        .task_id
                        .strip_prefix("auto-goal-")
                        .or_else(|| task.task_id.strip_prefix("goal-"))
                    {
                        let _ = ctx.goal_store.mark_active(gid);
                    }
                    let collect_span = tracing::info_span!(
                        "urace.lifecycle.collect",
                        "urace.lifecycle_id" = tracing::field::Empty,
                        "urace.intent_id" = tracing::field::Empty,
                        "urace.operation_id" = tracing::field::Empty,
                        "urace.executor_id" = tracing::field::Empty,
                        "urace.state_id" = tracing::field::Empty,
                    );
                    advance_goal_from_task(ctx, &task.task_id, real_work)
                        .instrument(collect_span)
                        .await;
                    openhands_dispatch::register_accepted_asset(
                        ctx,
                        &task.task_id,
                        &capability,
                        &local_result_hash,
                    )
                    .await;
                }
                let local_actual_usd = ctx
                    .cost_ledger
                    .records()
                    .last()
                    .and_then(|r| r.cost_usd)
                    .unwrap_or(direct_usd);
                let local_actual_decimal =
                    rust_decimal::Decimal::from_str(&format!("{:.6}", local_actual_usd))
                        .unwrap_or_default();
                if let Err(urace_cost::BudgetReservationError::Overrun { reserved, actual }) = ctx
                    .budget_store
                    .reconcile(&local_reservation_id, local_actual_decimal)
                {
                    warn!(task_id = %task.task_id, %reserved, %actual, "local budget overrun — blocking acceptance");
                    continue;
                }
                let _ = ctx
                    .event_bcast
                    .send(super::runtime_event::RuntimeEvent::TaskCompleted {
                        task_id: task.task_id.clone(),
                        score_delta: quality_score,
                    });
                debug!(task_id = %task.task_id, duration_ms, "task executed locally");
            }
            Err(ref e) => {
                let _ = ctx
                    .event_bcast
                    .send(super::runtime_event::RuntimeEvent::TaskFailed {
                        task_id: task.task_id.clone(),
                        reason: e.to_string(),
                    });
                let mode = LifecycleFailureMode::ExecutorCrash {
                    executor_id: "local".into(),
                    checkpoint_id: None,
                };
                if let Ok(action) = ctx.failure_handler.prescribe(&mode) {
                    warn!(task_id = %task.task_id, ?action, error = %e, "local executor failed");
                }
                let scope = task
                    .required_capabilities
                    .first()
                    .map(|s| s.as_str())
                    .unwrap_or("general");
                if let Some(suggestion) = ctx.failure_detector.record_failure(scope) {
                    urace_goals::AutoGoalEngine::new()
                        .suggest_from_outcomes(&[suggestion], &ctx.goal_store);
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

/// Re-queue a goal whose execution succeeded but quality score fell below threshold.
///
/// Resets the goal to Pending so the next cycle can dispatch it again. Emits a
/// WorkFailed audit event with reason "below_quality_threshold" for observability.
pub(crate) async fn requeue_goal_below_threshold(
    ctx: &Arc<LoopContext>,
    task_id: &str,
    quality_score: f64,
    threshold: f64,
) {
    let goal_id_opt = task_id
        .strip_prefix("auto-goal-")
        .or_else(|| task_id.strip_prefix("goal-"));
    if let Some(goal_id) = goal_id_opt {
        // Increment pass count; cancel goal if max_passes is configured and reached.
        let pass_count = match ctx.goal_store.increment_pass_count(goal_id) {
            Ok(n) => n,
            Err(e) => {
                debug!(error = %e, goal_id = %goal_id, "increment_pass_count failed — skipping requeue");
                return;
            }
        };
        let max_passes = ctx.config.auto_goals.max_passes;
        if max_passes > 0 && pass_count >= max_passes {
            warn!(
                goal_id = %goal_id,
                pass_count,
                max_passes,
                "max passes reached — cancelling goal"
            );
            if let Err(e) = ctx.goal_store.cancel_max_passes(goal_id) {
                debug!(error = %e, goal_id = %goal_id, "cancel_max_passes failed");
            }
            let evt = AuditEvent::new(
                AuditKind::WorkFailed,
                "daemon",
                serde_json::json!({
                    "goal_id": goal_id,
                    "task_id": task_id,
                    "reason": "max_passes_reached",
                    "pass_count": pass_count,
                }),
            );
            let _ = ctx.audit.record(evt);
            return;
        }

        warn!(
            goal_id = %goal_id,
            quality_score,
            threshold,
            pass_count,
            "quality below threshold — re-queuing goal for another improvement pass"
        );
        if let Err(e) = ctx.goal_store.reset_to_dormant(goal_id) {
            debug!(error = %e, goal_id = %goal_id, "reset_to_dormant skipped (goal may already be pending)");
        }
        let evt = AuditEvent::new(
            AuditKind::WorkFailed,
            "daemon",
            serde_json::json!({
                "goal_id": goal_id,
                "task_id": task_id,
                "reason": "below_quality_threshold",
                "quality_score": quality_score,
                "threshold": threshold,
                "pass_count": pass_count,
            }),
        );
        if let Err(e) = ctx.audit.record(evt) {
            debug!(error = %e, "audit record failed for quality requeue");
        }
    }
}
