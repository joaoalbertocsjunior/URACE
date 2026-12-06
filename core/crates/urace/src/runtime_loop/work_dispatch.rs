use std::collections::HashMap;
use std::str::FromStr as _;
use std::sync::Arc;
use anyhow::Result;
use tracing::{debug, error, warn, Instrument as _};
use urace_audit::{AuditEvent, AuditKind};
use urace_authority::authority::{Objective, resolve_with_config};
use urace_authority::GovernanceGuard;
use urace_cost::{DirectCallBaseline, SavingsStack};
use urace_executor::{ExecutionRequest, LifecycleFailureAction, LifecycleFailureError, LifecycleFailureMode, ResourceLimits};
use urace_goals::TelemetryEvent;
use urace_qualification::{QualityScorer, QualityScoringInput};
use urace_types::{BoundedWorkRequestBuilder, ExecutorAdapter, AuthorityOutcome};
use urace_work::{WorkBid, WorkTask};
use super::{LoopContext, attempt_single_node_acceptance, advance_goal_from_task, append_savings_record, utc_now, fetch_agents_md};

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
        let today_start = ctx.today_start_unix.load(std::sync::atomic::Ordering::Relaxed);
        let total_spent = ctx.cost_ledger.total_cost_usd_since(today_start);
        if total_spent >= global_ceiling {
            warn!(
                spent = total_spent,
                ceiling = global_ceiling,
                "global USD budget ceiling reached — skipping all work dispatch this cycle"
            );
            let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::BudgetExhausted {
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
            let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::AuthorityDenied {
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

        // Step 0: local asset cache lookup — serve from registry before hitting any executor.
        if let Some(ref registry) = ctx.asset_registry {
            let cached = registry.find_by_capability_fresh(&capability, 86400.0);
            if !cached.is_empty() {
                let savings = SavingsStack::cache_hit();
                append_savings_record(ctx, &savings).await;
                ctx.cost_ledger.record_call_with_baseline(
                    "asset_cache", "none", &task.task_id, "daemon",
                    0, 0, 0, 0, 0.0, direct_usd, Some(&capability),
                );
                let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::CacheHit {
                    task_id: task.task_id.clone(),
                    asset_id: cached[0].feature_id.clone(),
                });
                advance_goal_from_task(ctx, &task.task_id, true).await;
                ctx.work_market.complete_job();
                continue;
            }
        }

        // Step 0b: remote gossip-cache lookup — serve borrowed asset before P2P bid routing.
        // Checks the DashMap populated by inbound AssetAnnouncement gossip messages.
        // Uses try_lock to avoid blocking dispatch; skips gracefully if P2P service is busy.
        if let Some(ref svc_mutex) = ctx.p2p_service {
            if let Ok(svc) = svc_mutex.try_lock() {
                if let Some((feature_id, owner_peer_id)) = svc.remote_cache_snapshot(&capability) {
                    drop(svc);
                    let savings = SavingsStack::cache_hit();
                    append_savings_record(ctx, &savings).await;
                    ctx.cost_ledger.record_call_with_baseline(
                        "remote_asset_cache", "none", &task.task_id, "daemon",
                        0, 0, 0, 0, 0.0, direct_usd, Some(&capability),
                    );
                    let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::CacheHit {
                        task_id: task.task_id.clone(),
                        asset_id: feature_id.clone(),
                    });
                    debug!(
                        task_id = %task.task_id,
                        capability = %capability,
                        feature_id = %feature_id,
                        owner_peer_id = %owner_peer_id,
                        "remote gossip-cache hit — skipping executor"
                    );
                    advance_goal_from_task(ctx, &task.task_id, true).await;
                    ctx.work_market.complete_job();
                    continue;
                }
            }
        }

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
                        let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::BidReceived {
                            task_id: task.task_id.clone(),
                            bids: vec![(peer.peer_id.clone(), peer.bid_usd)],
                            winner_peer_id: Some(peer.peer_id.clone()),
                            direct_cost_usd: direct_usd,
                        });
                        Some(peer)
                    }
                    RoutingDecision::ExecuteLocally => {
                        ctx.cost_ledger.record_p2p_local_fallback();
                        let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::BidReceived {
                            task_id: task.task_id.clone(),
                            bids: vec![],
                            winner_peer_id: None,
                            direct_cost_usd: direct_usd,
                        });
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };

        if let Some(peer) = use_p2p {
            // Check per-peer circuit breaker before dispatching.
            if is_peer_circuit_open(ctx, &peer.peer_id).await {
                debug!(peer_id = %peer.peer_id, "peer circuit breaker open — routing locally");
                ctx.work_market.complete_job();
                continue;
            }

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
                            // G1 + G14: record with known bid_usd; also increments P2P routing counters.
                            let rec = ctx.cost_ledger.record_p2p_routing_decision(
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
                            // F9: notify peer of its earnings via LedgerCredit message.
                            if peer.bid_usd > 0.0 {
                                let bid_ucr = (peer.bid_usd / urace_cost::UCR_TO_USD_DEFAULT
                                    * urace_ledger::credit_ledger::UNIT as f64) as i64;
                                if bid_ucr > 0 {
                                    let credit_msg = urace_p2p::transport::KademliaMessage::LedgerCredit {
                                        from_peer_id: "daemon".to_owned(),
                                        amount_ucr: bid_ucr,
                                        work_ref: "p2p_earn".to_owned(),
                                        task_id: task.task_id.clone(),
                                        signature: String::new(),
                                    };
                                    let _ = transport.send(&peer.peer_addr, &credit_msg).await;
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
                            let p2p_quality_score = ctx.quality_scorer.score(&QualityScoringInput {
                                work_id: task.task_id.clone(),
                                diff: String::new(),
                                test_output: remote_result.output.clone().unwrap_or_default(),
                                tokens_used: remote_result.tokens_used.unwrap_or(input_tokens),
                                wall_seconds: (duration_ms / 1000.0) as u64,
                                baseline_score: 0.0,
                            }).unwrap_or(0.5);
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
                                    attempt_single_node_acceptance(ctx, &work_id, &cid, p2p_quality_score, &ev_id).await;
                                }
                            }
                            debug!(task_id = %task.task_id, duration_ms, "task executed remotely via P2P");
                            // Record borrow outcome in peer reputation loop.
                            {
                                use urace_p2p::PeerImprovementRecord;
                                let rec = PeerImprovementRecord {
                                    peer_id: peer.peer_id.clone(),
                                    task_id: task.task_id.clone(),
                                    quality_score: p2p_quality_score,
                                    at: utc_now(),
                                    evidence: remote_result.output.clone(),
                                };
                                if let Err(e) = ctx.peer_improvement.lock().record(rec) {
                                    warn!(error = %e, "peer improvement record failed");
                                }
                            }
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
                                    // Record into per-peer circuit breaker.
                                    let opened = {
                                        let mut breakers = ctx.p2p_circuit_breakers.lock().await;
                                        let entry = breakers.entry(peer.peer_id.clone())
                                            .or_insert((0, std::time::Instant::now()));
                                        entry.0 += 1;
                                        entry.1 = std::time::Instant::now();
                                        entry.0 >= 3
                                    };
                                    if opened {
                                        let _ = ctx.event_bcast.send(
                                            super::runtime_event::RuntimeEvent::PeerCircuitBreakerChanged {
                                                peer_id: peer.peer_id.clone(),
                                                open: true,
                                            }
                                        );
                                    }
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

            // Self-bid and select_winner to remove the task from pending_tasks (same as local path).
            let oh_bid = urace_work::WorkBid {
                bid_id: uuid::Uuid::new_v4().to_string(),
                executor_peer_id: "daemon".into(),
                task_id: task.task_id.clone(),
                bid_price_ucr: 0,
                capabilities: task.required_capabilities.clone(),
                submitted_at: utc_now(),
            };
            if ctx.work_market.submit_bid(oh_bid).is_err() {
                ctx.work_market.complete_job();
                continue;
            }
            if ctx.work_market.select_winner(&task.task_id).is_err() {
                ctx.work_market.complete_job();
                continue;
            }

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

                    // Regression detection (OpenHands path): same guard as local path.
                    let oh_baseline_score = ctx.accepted_state.snapshot()
                        .accepted_contributions
                        .iter()
                        .rev()
                        .find(|c| c.work_id == task.task_id)
                        .map(|c| c.quality_gate_score)
                        .unwrap_or(0.0);
                    if succeeded && quality_score < oh_baseline_score - 0.05 {
                        warn!(
                            task_id = %task.task_id,
                            quality_score,
                            baseline_score = oh_baseline_score,
                            "regression detected (OpenHands): quality below previous accepted score"
                        );
                        let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::RegressionDetected {
                            task_id: task.task_id.clone(),
                            previous_score: oh_baseline_score,
                            current_score: quality_score,
                        });
                        let evt = AuditEvent::new(
                            AuditKind::WorkFailed,
                            "daemon",
                            serde_json::json!({
                                "work_id": task.task_id,
                                "reason": "regression",
                                "previous_score": oh_baseline_score,
                                "current_score": quality_score,
                            }),
                        );
                        let _ = ctx.audit.record(evt);
                        ctx.work_market.complete_job();
                        continue;
                    }

                    let quality_threshold = ctx.config.auto_goals.quality_threshold;
                    let oh_result_hash = {
                        use sha2::{Digest, Sha256};
                        format!("{:x}", Sha256::digest(
                            result.output.as_deref().unwrap_or("").as_bytes()
                        ))
                    };
                    if succeeded && quality_score >= quality_threshold {
                        if let Ok(cid) = ctx.accepted_state.register_candidate(
                            task.task_id.clone(),
                            vec![format!("openhands-{}", task.task_id)],
                        ) {
                            attempt_single_node_acceptance(ctx, &task.task_id, &cid, quality_score, &oh_result_hash).await;
                        }
                    } else if succeeded && quality_score < quality_threshold {
                        // Result succeeded but quality is below threshold — re-queue the goal
                        // for another improvement pass rather than accepting a low-quality result.
                        requeue_goal_below_threshold(ctx, &task.task_id, quality_score, quality_threshold).await;
                    }

                    ctx.cost_ledger.record_call_with_baseline(
                        "openhands", "claude-sonnet-4-6", &task.task_id, "daemon",
                        result.tokens_used, 0, 0, 0, 0.0, direct_usd, Some(&capability),
                    );

                    if succeeded && quality_score >= quality_threshold {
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
                        if ctx.config.capability_flags.p2p_sell_enabled {
                            if let Some(ref registry) = ctx.asset_registry {
                                let tag = capability.clone();
                                let _ = registry.register(
                                    &task.task_id,
                                    "daemon",
                                    Some(&oh_result_hash),
                                    None,
                                    vec![tag.clone()],
                                );
                                {
                                    let now_unix = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_secs_f64())
                                        .unwrap_or(0.0);
                                    let entry = urace_state::feature_index::FeatureIndexEntry {
                                        feature_id: task.task_id.clone(),
                                        capability_tag: tag.clone(),
                                        owner_peer_id: "daemon".to_owned(),
                                        fingerprint: oh_result_hash.clone(),
                                        registered_at_unix: now_unix,
                                        borrow_count: 0,
                                    };
                                    let _ = ctx.feature_index.append(&entry);
                                }
                                let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::AssetRegistered {
                                    feature_id: task.task_id.clone(),
                                    capability_tag: tag.clone(),
                                    owner_peer_id: "daemon".to_owned(),
                                });
                                if let Some(ref tx) = ctx.asset_announce_tx {
                                    let _ = tx.try_send(urace_p2p::p2p_service::AssetAnnouncementMsg {
                                        feature_id: task.task_id.clone(),
                                        capability_tag: tag,
                                        owner_peer_id: "daemon".to_owned(),
                                    });
                                }
                            }
                        }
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

        let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::TaskQueued {
            task_id: task.task_id.clone(),
            capability: capability.clone(),
        });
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

                // Regression detection: if this task was previously accepted with a higher
                // score, skip acceptance and mint rather than regressing quality.
                let baseline_score = ctx.accepted_state.snapshot()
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
                    let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::RegressionDetected {
                        task_id: task.task_id.clone(),
                        previous_score: baseline_score,
                        current_score: quality_score,
                    });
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
                    format!("{:x}", Sha256::digest(
                        result.output.as_deref().unwrap_or("").as_bytes()
                    ))
                };
                let local_quality_threshold = ctx.config.auto_goals.quality_threshold;
                if result.success && quality_score >= local_quality_threshold {
                    if let Ok(cid) = ctx.accepted_state.register_candidate(
                        task.task_id.clone(),
                        vec![format!("local-{}", task.task_id)],
                    ) {
                        attempt_single_node_acceptance(ctx, &task.task_id, &cid, quality_score, &local_result_hash).await;
                    }
                } else if result.success && quality_score < local_quality_threshold {
                    requeue_goal_below_threshold(ctx, &task.task_id, quality_score, local_quality_threshold).await;
                }
                // F3: advance goal if task_id is goal-prefixed.
                // Only advance when quality meets threshold; stub planner and below-threshold
                // results do not qualify (fake-work mint gate — Phase 1.1 + Sprint 58).
                if result.success && quality_score >= local_quality_threshold {
                    let real_work = ctx.planner_kind != "stub";
                    // Guard: if the goal is still Pending, activate it before attempting complete.
                    // derive_work_from_goals posts tasks before activating goals; mark_active here
                    // prevents InvalidTransition in advance_goal_from_task.
                    if let Some(gid) = task.task_id.strip_prefix("auto-goal-")
                        .or_else(|| task.task_id.strip_prefix("goal-"))
                    {
                        let _ = ctx.goal_store.mark_active(gid);
                    }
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
                    if ctx.config.capability_flags.p2p_sell_enabled {
                        if let Some(ref registry) = ctx.asset_registry {
                            let tag = capability.clone();
                            let _ = registry.register(
                                &task.task_id,
                                "daemon",
                                Some(&local_result_hash),
                                None,
                                vec![tag.clone()],
                            );
                            {
                                let now_unix = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs_f64())
                                    .unwrap_or(0.0);
                                let entry = urace_state::feature_index::FeatureIndexEntry {
                                    feature_id: task.task_id.clone(),
                                    capability_tag: tag.clone(),
                                    owner_peer_id: "daemon".to_owned(),
                                    fingerprint: local_result_hash.clone(),
                                    registered_at_unix: now_unix,
                                    borrow_count: 0,
                                };
                                let _ = ctx.feature_index.append(&entry);
                            }
                            let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::AssetRegistered {
                                feature_id: task.task_id.clone(),
                                capability_tag: tag.clone(),
                                owner_peer_id: "daemon".to_owned(),
                            });
                            if let Some(ref tx) = ctx.asset_announce_tx {
                                let _ = tx.try_send(urace_p2p::p2p_service::AssetAnnouncementMsg {
                                    feature_id: task.task_id.clone(),
                                    capability_tag: tag,
                                    owner_peer_id: "daemon".to_owned(),
                                });
                            }
                        }
                    }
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
                let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::TaskCompleted {
                    task_id: task.task_id.clone(),
                    score_delta: quality_score,
                });
                debug!(task_id = %task.task_id, duration_ms, "task executed locally");
            }
            Err(ref e) => {
                let _ = ctx.event_bcast.send(super::runtime_event::RuntimeEvent::TaskFailed {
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

async fn is_peer_circuit_open(ctx: &LoopContext, peer_id: &str) -> bool {
    const FAILURE_THRESHOLD: u32 = 3;
    const RESET_SECS: u64 = 60;
    let mut breakers = ctx.p2p_circuit_breakers.lock().await;
    if let Some(entry) = breakers.get_mut(peer_id) {
        if entry.0 >= FAILURE_THRESHOLD {
            if entry.1.elapsed().as_secs() >= RESET_SECS {
                entry.0 = 0;
                return false;
            }
            return true;
        }
    }
    false
}

/// Re-queue a goal whose execution succeeded but quality score fell below threshold.
///
/// Resets the goal to Pending so the next cycle can dispatch it again. Emits a
/// WorkFailed audit event with reason "below_quality_threshold" for observability.
async fn requeue_goal_below_threshold(
    ctx: &Arc<LoopContext>,
    task_id: &str,
    quality_score: f64,
    threshold: f64,
) {
    let goal_id_opt = task_id.strip_prefix("auto-goal-")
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
